import Foundation
import Speech

/// Lens without a relay: `PhoneMind` joined to the rest of the app. It takes what the relay is sent and gives what the relay gives.
/// What was heard goes to no one but the provider in `PhoneSetup`, and nowhere without one.
final class PhoneBrain: LensBrain {
    static let shared = PhoneBrain()

    let setup: PhoneSetup
    let mind: PhoneMind
    /// When live sound is being turned into text, which kept sound waits for.
    let live: LiveTurn
    /// Looks back over the text kept on this phone.
    let memory: PhoneMemory

    private init() {
        OnPhoneLog.write { LinkJournal.note($0) }
        let meter = UsageMeter(prices: .bundled)
        let keys = KeychainKeyStore()
        let setup = PhoneSetup(keys: keys, meter: meter, phone: AppleModel(meter: meter))
        // The keychain outlives a deleted app, the settings do not: without any, this is a fresh install, and keys of an earlier one
        // go. This is only ever made with Lens on the screen or set to this phone, so the settings can be read: before the
        // phone is first unlocked they look empty, and neither is so then.
        if UserDefaults.standard.object(forKey: PhoneSetup.key) == nil {
            keys.forgetAll()
            setup.kept = setup.kept
        }
        self.setup = setup
        let live = LiveTurn()
        self.live = live
        let memory = PhoneMemory(text: { try await KeptRunner.shared.text() }, ai: { setup.ai() }, keeps: { setup.kept.keepsText == true },
                                 phrase: { setup.mind(phrase: AssistantName.typedPhrase()).phrase }, told: { await MemoryDesk.shared.add($0) })
        self.memory = memory
        mind = PhoneMind(.init(
            recogniser: { try await Self.recogniser($0) },
            ai: { setup.ai() }, translation: PhoneTranslation(),
            settings: { setup.mind(phrase: AssistantName.typedPhrase()) },
            day: { await DashboardFeed.shared.phoneDay() }, languages: { await OnPhoneSpeech.languages() }, live: live, media: { await MediaHere.isMedia($0, $1) },
            past: { try await memory.reply($0, $1) }
        ))
    }

    // MARK: Leave to turn speech into text

    /// Needs iOS 26: Apple's recogniser that runs on the phone alone.
    static var possible: Bool {
        if #available(iOS 26, *) { true } else { false }
    }

    static var speechAllowed: SFSpeechRecognizerAuthorizationStatus { SFSpeechRecognizer.authorizationStatus() }

    /// Asks iOS for it, the first time. Called only after a page has said what it is for.
    @MainActor
    static func askForSpeech() async {
        guard speechAllowed == .notDetermined else { return }
        await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
            // iOS answers on a thread of its own.
            SFSpeechRecognizer.requestAuthorization { @Sendable _ in done.resume() }
        }
    }

    static func recogniser(_ language: String, quick: Bool = false) async throws -> any Recogniser {
        try allowed()
        return try await OnPhoneSpeech.recogniser(for: language, quick: quick)
    }

    private static func allowed() throws {
        switch speechAllowed {
        case .authorized: return
        case .notDetermined: throw AIError(kind: .settings, message: "Lens may not turn speech into text yet. Open Lens, Settings, This phone.")
        default: throw AIError(kind: .settings, message: "Speech recognition is off for Lens. Allow it in the phone's Settings > Privacy & Security > Speech Recognition.")
        }
    }

    /// Why Translate cannot find out by itself which language is spoken, or nil when it can.
    static func noTongue() async -> String? { AnyTongue.heard(await OnPhoneSpeech.languages()).isEmpty ? PhoneMind.pickLanguage : nil }

    // MARK: What the relay does otherwise

    private static func sentence(_ audio: Data) -> HeardSentence {
        // As `GlassesAudio.wav` writes them: 44 bytes, then the samples.
        let sound = [UInt8](audio.dropFirst(44))
        let samples = stride(from: 0, to: sound.count - 1, by: 2).map { Int16(bitPattern: UInt16(sound[$0]) | UInt16(sound[$0 + 1]) << 8) }
        return HeardSentence(number: 0, samples: samples, began: Date())
    }

    private static func read<T: Decodable>(_ made: JSONValue) throws -> T {
        do { return try JSONDecoder().decode(T.self, from: made.data) } catch { throw AIError(kind: .garbled, message: "Lens could not read its own answer.") }
    }

    func transcribe(_ audio: Data, type: String) async throws -> String { try await mind.transcribe(Self.sentence(audio)) }

    func ask(_ question: String, talk: [AskTurn]?) async throws -> String {
        let turns = talk.map { JSONValue.array($0.map { ["question": .string($0.question), "answer": .string($0.answer)] }) }
        let made = try await mind.answer(question, talk: turns)
        if let item = made["captured"] {
            guard await add([item]) else { return Self.notAdded }
        }
        if let mark = made["mark"], !(await keep(mark)) { return Self.notMarked }
        if let timer = made["timer"], let instead = await Timers.shared.take(try Self.read(timer)) { return instead }
        return made["answer"]?.string ?? ""
    }

    func proactive(_ audio: Data, meeting: String?, known: Bool, own: String?) async throws -> Relay.Proactive {
        do {
            var sentence = Self.sentence(audio)
            // It has just ended.
            sentence.began -= Double(sentence.samples.count) / Double(SilenceGate.rate)
            sentence.own = MediaLine.marks(own)
            let made = try await mind.heard(sentence)
            if let line = setup.kept.line(made, at: sentence.began, sound: MediaHere.ear.line(at: sentence.began), own: PhoneMind.isOwn(own)) {
                await KeptRunner.shared.add(line)
            }
            return try Self.read(made)
        } catch let error where !RelayCall.calledOff(error) {
            throw RelayError.server(400, error.localizedDescription)
        }
    }

    /// Reminders are written here, not by the caller: only then is it known whether "Added" is true.
    func proactiveLater(_ id: String) async throws -> Relay.Proactive {
        var made = (await mind.rest(id)).object ?? [:]
        if let items = made.removeValue(forKey: "reminders")?.array, !(await add(items)), made["pushes"] != nil { made["pushes"] = [.string(Self.notAdded)] }
        if let mark = made.removeValue(forKey: "mark"), !(await keep(mark)) { made["pushes"] = [.string(Self.notMarked)] }
        return try Self.read(.object(made))
    }

    private static let notMarked = "Not marked: this phone could not keep it."

    /// A moment marked by voice, onto this phone's own list.
    private func keep(_ mark: JSONValue) async -> Bool {
        let at = mark["at"]?.string.flatMap(PhoneDay.date) ?? Date(), note = mark["note"]?.string ?? ""
        return await MainActor.run { (try? MomentsRunner.shared.said(at: at, note: note)) != nil }
    }

    func translate(_ audio: Data, _ how: Translating, heard: @escaping @Sendable (String) -> Void) async throws -> Relay.Translation {
        try Self.read(try await mind.translate(Self.sentence(audio), .init(from: how.from, partial: how.partial, say: how.say, session: how.session ?? "", timed: true),
                                               own: how.own, hearing: how.hearing, heard: heard))
    }

    func vocabulary() async throws -> [String] { setup.kept.terms ?? [] }

    func saveVocabulary(_ terms: [String]) async throws -> [String] {
        setup.kept.terms = Array(terms.prefix(200))
        return setup.kept.terms ?? []
    }

    func glance() async throws -> GlanceFeed {
        let day = await mind.glance().object ?? [:]
        return try Self.read(.object(day.merging(await PhoneMeetings.shared.glance()) { $1 }))
    }
    func agents() async throws -> [AgentInfo] { [] }
    func recent() async throws -> [RecentMeeting] { await PhoneMeetings.shared.recent() }

    // MARK: Reminders

    private static let notAdded = "Not added: allow Reminders for Lens in the phone's Settings."

    private func add(_ items: [JSONValue]) async -> Bool {
        var all = true
        for item in items {
            guard let one: ReminderItem = try? Self.read(item) else { continue }
            if !(await RemindersBridge.shared.add(one)) { all = false }
        }
        return all
    }

    func todoDone(_ title: String) async throws {
        try await DayKeeper.shared.done(title: title)
    }
}

extension DashboardFeed {
    /// The day as the brain on the phone needs it: from what was last put together, and Reminders.
    func phoneDay() async -> PhoneDay {
        let date = { (text: String?) in text.flatMap(PhoneDay.date) }
        var day = PhoneDay()
        if let now = shown?.weather, let at = date(now.at) {
            day.weather = .init(temperature: now.temperature, unit: now.unit, condition: now.condition, high: now.high, low: now.low, at: at,
                                rainStart: date(now.rainStart), rainEnd: date(now.rainEnd), rainBars: now.rainBars, sunset: date(now.sunset), place: now.place ?? "")
        }
        day.events = (shown?.events ?? []).compactMap { event in
            guard let start = date(event.start), let end = date(event.end) else { return nil }
            return .init(title: event.title, start: start, end: end, allDay: event.allDay, travelMinutes: event.travelMinutes)
        }
        // Nobody is asked for leave here: a page being drawn is no moment for that.
        day.reminders = await (DayKeeper.shared.remindersOn ? DayKeeper.shared.upcoming() : []).map { ["title": .string($0.title), "due": $0.due.map(JSONValue.string) ?? .null] }
        return day
    }
}

/// Changing from one to the other. Nothing is lost by it: the relay keeps what it has and its address stays, and so do the key, the
/// settings and the count of what was used on the phone.
@MainActor
enum BrainSwitch {
    /// Returns why not, or nil when it is done.
    static func to(_ mode: BrainMode) async -> String? {
        guard mode != BrainMode.saved() else { return nil }
        let recorder = MeetingRecorder.shared
        if recorder.phase != .idle, !recorder.ambient { return "A meeting is being recorded or written up. Change this when it is done." }
        guard mode == .relay || PhoneBrain.possible else { return "Lens can only work without a relay on iOS 26 or later." }
        if PhoneMicrophone.shared.asked { return "The glasses are listening to a question or translating. Change this when they are done." }
        // The day's session at the relay is closed while there still is one to close it at.
        if recorder.phase == .recording {
            Task { await recorder.stop() }
            for _ in 0..<20 where recorder.phase == .recording { try? await Task.sleep(for: .milliseconds(50)) }
        }
        ListeningConsent.addressComing()
        if mode == .phone { GlassesEars.shared.setAside(true) }
        mode.save()
        if mode == .relay { GlassesEars.shared.setAside(false) }
        LinkJournal.note("Lens now works \(mode == .phone ? "on this phone alone" : "with the relay")")
        await PhoneBrain.shared.mind.forget()
        AskTalk.shared.forget()
        WakePhrase.shared.modeChanged()
        // Who agreed to listening long ago has not been asked for these by iOS. Everybody else is after agreeing.
        if mode == .phone, ListeningConsent.agreed() {
            await PhoneBrain.askForSpeech()
            _ = await RemindersBridge.shared.allowed()
        }
        // What waited for the other one starts now.
        MeetingRecorder.shared.keepListening()
        await DashboardFeed.shared.send(force: true)
        return nil
    }
}
