import Foundation
import NaturalLanguage
import Observation
import Speech

/// The teleprompter goes along with the wearer's voice.
///
/// The sound is what the glasses' microphone sends while Lens listens (`GlassesEars`), never the phone's own. Apple's
/// recogniser on this phone turns it into words, with a relay too: a relay answers only when a sentence is over.
/// `ScriptAligner` finds the place in the script and the glasses are told of it (`FollowPace`). The words are kept
/// nowhere and sent nowhere, and while the script is being read what is heard makes no cards and is not kept as the day's
/// text either (`holdsBack`): reading a speech aloud is not conversation.
///
/// The recogniser runs only while the page follows. Whether it does is decided on the glasses: a press starts it, the crown ends it.
@MainActor
@Observable
final class VoiceFollow {
    static let shared = VoiceFollow()

    /// What is being followed: a script open on the glasses, or one that is practised here.
    struct Reading: Equatable {
        let script: UUID
        /// Nil: practised, and the glasses show nothing of it.
        var slot: Int?
        let words: [String]
        /// The word that is said next.
        var place = 0
        var hears = false
    }

    private(set) var reading: Reading?
    private(set) var problem: String?
    /// What this phone can turn into text by itself, once it has been looked at.
    private(set) var languages: [OnPhoneSpeech.Language]?
    /// The glasses did not take the offer: their firmware is from before this.
    private(set) var tooOld = false

    /// Without a word of the script for so long it waits, and for so long it stops.
    private static let waits = 3.0, stops = 300.0
    /// The last word was said this long ago: it is over.
    private static let over = 5.0
    /// What is heard is held back this long after a word of the script. A sentence is at most 10 seconds, and its text can come late.
    private static let hold = 30.0, holdAfter = 12.0

    /// The script open on the glasses, what they were last told of following it, and whether Lens is to start it.
    @ObservationIgnored private var open: (slot: Int, script: UUID, told: PrompterWire.Follow?)?
    @ObservationIgnored private var beginning: (slot: Int, by: Date)?
    @ObservationIgnored private var aligner: ScriptAligner?
    @ObservationIgnored private var pace: FollowPace?
    @ObservationIgnored private var last = LastWord()
    @ObservationIgnored private var engine: SpeechChain?
    @ObservationIgnored private var listening: Task<Void, Never>?
    /// Sound that came while the recogniser was being made ready, in pieces.
    @ObservationIgnored private var early: [[Int16]] = []
    @ObservationIgnored private var lastFit = Date.distantPast
    @ObservationIgnored private var heldUntil = Date.distantPast
    @ObservationIgnored private var clock: Task<Void, Never>?
    /// What takes a look at the whole text to know, for the script as it was then.
    @ObservationIgnored private var known: [UUID: (script: ScriptFiles.Script, languages: Int, countable: Bool, language: String)] = [:]

    /// What is heard now is a script being read aloud: no card is made of it and it is not kept.
    var holdsBack: Bool { Date() < heldUntil }

    // MARK: Whether it can

    /// Why this script cannot be followed now, in words for the page; nil when it can.
    func why(_ script: ScriptFiles.Script) -> String? { whyNot(script)?.words }

    private func whyNot(_ script: ScriptFiles.Script) -> (words: String, paused: Bool)? {
        if let here = whyNotHere(script) { return (here, false) }
        guard ListeningConsent.agreed() else { return ("Lens does not listen yet. Switch on listening in the Record tab first.", false) }
        if ListeningPause.shared.isPaused { return ("Listening is paused, so your voice cannot be followed. Resume it in the Record tab.", true) }
        guard ProactiveCards.shared.on, Brain.current != nil else { return ("Listening is off, so your voice cannot be followed. Switch it on in the Record tab.", false) }
        return nil
    }

    /// The part that has to do with this phone and the script alone.
    func whyNotHere(_ script: ScriptFiles.Script) -> String? {
        guard PhoneBrain.possible else { return "Following your voice needs iOS 26 or later." }
        switch PhoneBrain.speechAllowed {
        case .authorized: break
        case .notDetermined: return "Lens may not turn speech into text yet. Switch \u{201C}Follow my voice\u{201D} off and on in the script to allow it."
        default: return "Speech recognition is off for Lens. Allow it in the phone's Settings > Privacy & Security > Speech Recognition."
        }
        guard facts(script).countable else { return "The words of this script cannot be counted: following needs a language with spaces between words." }
        guard let languages else { return nil }
        let id = language(of: script)
        switch languages.first(where: { $0.id == id })?.state {
        case .ready: return nil
        case .needsDownload: return "\(Self.name(id)) is not on this iPhone yet. Get it under Maintenance, Speech trial."
        case nil: return "This iPhone cannot turn \(Self.name(id)) into text by itself."
        }
    }

    static func name(_ id: String) -> String { Locale.current.localizedString(forIdentifier: id) ?? id }

    func look() async { languages = await OnPhoneSpeech.languages() }

    private func facts(_ script: ScriptFiles.Script) -> (countable: Bool, language: String) {
        if let one = known[script.id], one.script == script, one.languages == languages?.count ?? -1 { return (one.countable, one.language) }
        let made = (countable: ScriptAligner.canFollow(Self.words(script)), language: spoken(script))
        known[script.id] = (script, languages?.count ?? -1, made.countable, made.language)
        return made
    }

    /// The language it is read in: the one chosen, or the one it is written in, as it is spoken where the phone is from.
    func language(of script: ScriptFiles.Script) -> String { facts(script).language }

    private func spoken(_ script: ScriptFiles.Script) -> String {
        if let chosen = script.language { return chosen }
        let here = Locale.current.identifier(.bcp47)
        let guess = NLLanguageRecognizer()
        guess.processString(String(script.text.prefix(2000)))
        let code = guess.dominantLanguage?.rawValue ?? String(here.prefix(2))
        let fitting = (languages ?? []).filter { $0.id.split(separator: "-").first.map(String.init) == code }
        if here.hasPrefix(code), languages == nil || fitting.contains(where: { $0.id == here && $0.state == .ready }) { return here }
        let usual = ["en": "en-US", "es": "es-ES", "pt": "pt-BR", "fr": "fr-FR", "de": "de-DE"][code]
        let ready = fitting.filter { $0.state == .ready }
        return (ready.first { $0.id == usual } ?? ready.first ?? fitting.first { $0.id == here } ?? fitting.first { $0.id == usual } ?? fitting.first)?.id ?? code
    }

    /// The script's words as the glasses count them.
    static func words(_ script: ScriptFiles.Script) -> [String] {
        ScriptAligner.words(of: (try? PrompterWire.Ready(name: script.name, text: script.text))?.text ?? [])
    }

    // MARK: The glasses

    /// Lens opened this script on the glasses, to be followed at once.
    func begin(_ slot: Int) {
        endPractice()
        beginning = (slot, Date().addingTimeInterval(10))
        tooOld = false
        // It may be open there already.
        if open?.slot == slot { open?.told = nil }
        ticking()
    }

    /// The glasses say where their page is.
    func told(_ place: PrompterWire.Place) {
        guard place.slot > 0, let script = Teleprompter.shared.script(in: place.slot) else { return closed() }
        if open?.slot != place.slot {
            if reading?.slot != nil { stop() }
            open = (place.slot, script.id, nil)
        }
        if place.following {
            if beginning?.slot == place.slot { beginning = nil }
            if reading?.slot == place.slot, engine != nil || listening != nil {
                aligner?.move(to: place.word)
                pace?.moved(to: place.word)
                pace?.lines = script.lines == true
                last.told()
                reading?.place = aligner?.position ?? 0
                reading?.hears = false
                hold(Self.hold)
            } else if whyNot(script) == nil {
                start(script, slot: place.slot, at: place.word)
            }
        } else if reading?.slot == place.slot {
            stop()
        }
        ticking()
    }

    /// The page was closed, or the link has gone.
    func closed() {
        open = nil
        if reading?.slot != nil { stop() }
    }

    /// What there is to tell them of the open script, if that is news.
    private func offer() {
        guard let now = open, let desk = Teleprompter.shared.desk else { return }
        // Deleted here meanwhile, or changed: what the glasses show is not what is here.
        guard let script = Teleprompter.shared.scripts.first(where: { $0.id == now.script }) else { return closed() }
        let why = whyNot(script)
        if reading?.slot == now.slot {
            guard let why else { return }
            tell(why.paused ? .paused : .off, desk, now.slot)
            return stop()
        }
        if let one = beginning, one.slot == now.slot {
            guard why == nil else {
                beginning = nil
                return tell(why!.paused ? .paused : .off, desk, now.slot)
            }
            if now.told != .begin {
                beginning?.by = Date().addingTimeInterval(2.5)
                return tell(.begin, desk, now.slot)
            }
            guard Date() > one.by else { return }
            // Not taken up: they do not know it, so the text scrolls as it always did.
            (beginning, tooOld) = (nil, true)
            LinkJournal.note("teleprompter: the glasses do not follow the voice; it scrolls instead")
            Task { try? await desk.run(true) }
            return
        }
        // Never asked for: nothing is said, and the page is as it always was.
        let how: PrompterWire.Follow? = script.follow != true ? (now.told == nil ? nil : .off) : why == nil ? .waits : why!.paused ? .paused : .off
        guard let how, how != now.told, !(how == .waits && (now.told == .begin || now.told == .done)) else { return }
        tell(how, desk, now.slot)
    }

    private func tell(_ how: PrompterWire.Follow, _ desk: PrompterDesk, _ slot: Int) {
        open?.told = how
        let lines = Teleprompter.shared.scripts.first { $0.id == open?.script }?.lines == true
        Task { try? await desk.tell(PrompterWire.follow(slot, how, lines: lines)) }
    }

    // MARK: Practice

    /// Follow a script on this phone alone. With `listen` through the glasses, without it by what is typed.
    func practise(_ script: ScriptFiles.Script, listen: Bool) {
        guard reading?.slot == nil else { return }
        stop()
        problem = nil
        if listen, let why = why(script) ?? (GlassesLink.shared.connected ? nil : "The glasses are not connected. Lens hears only through their microphone.") {
            problem = why
        }
        if listen, problem == nil { return start(script, slot: nil, at: 0) }
        let words = Self.words(script)
        aligner = ScriptAligner(words: words, language: language(of: script))
        reading = Reading(script: script.id, words: words)
    }

    func typed(_ text: String, done: Bool) {
        guard reading != nil, reading?.slot == nil, engine == nil, listening == nil else { return }
        heard(text, settled: done)
    }

    func move(to word: Int) {
        guard reading?.slot == nil else { return }
        aligner?.move(to: word)
        reading?.place = aligner?.position ?? 0
    }

    func endPractice() { if reading?.slot == nil { stop() } }

    // MARK: Listening

    private func start(_ script: ScriptFiles.Script, slot: Int?, at word: Int) {
        stop()
        let words = Self.words(script), language = language(of: script)
        var aligner = ScriptAligner(words: words, language: language)
        aligner.move(to: word)
        self.aligner = aligner
        pace = slot.map { FollowPace(slot: $0, count: words.count, lines: script.lines == true) }
        pace?.moved(to: word)
        reading = Reading(script: script.id, slot: slot, words: words, place: aligner.position)
        problem = nil
        last = LastWord()
        lastFit = Date()
        hold(Self.hold)
        listening = Task { [weak self] in
            do {
                var gate = SilenceGate()
                // Speakers pause. One stretch over a pause costs less than starting the recogniser again.
                gate.after = Int(2.5 * Double(SilenceGate.rate))
                let engine = SpeechChain(try await PhoneBrain.recogniser(language, quick: true), gate: gate)
                let events = try await engine.start(language: language, vocabulary: ScriptAligner.names(in: words))
                guard !Task.isCancelled, let self else { return await engine.finish() }
                self.ready(engine)
                for await event in events {
                    if Task.isCancelled { break }
                    switch event {
                    case .partial(let line): self.heard(line.text, settled: false)
                    case .final(let line): self.heard(line.text, settled: true)
                    case .failed(let why): LinkJournal.note("teleprompter: \(why.localizedDescription)")
                    }
                }
            } catch {
                guard !Task.isCancelled, let self else { return }
                LinkJournal.note("teleprompter: the voice cannot be followed: \(error.localizedDescription)")
                self.gaveUp(error.localizedDescription)
            }
        }
        LinkJournal.note("teleprompter: following the voice, \(words.count) words, \(language)")
        ticking()
    }

    private func ready(_ engine: SpeechChain) {
        self.engine = engine
        for piece in early { engine.feed(piece) }
        early = []
    }

    private func gaveUp(_ why: String) {
        problem = why
        if let slot = reading?.slot, let desk = Teleprompter.shared.desk { tell(.off, desk, slot) }
        stop()
    }

    private func stop() {
        guard reading != nil else { return }
        listening?.cancel()
        if let engine { Task { await engine.finish() } }
        if listening != nil { heldUntil = min(heldUntil, Date().addingTimeInterval(Self.holdAfter)) }
        (reading, aligner, pace, engine, listening, early) = (nil, nil, nil, nil, nil, [])
    }

    private func hold(_ seconds: Double) { heldUntil = max(heldUntil, Date().addingTimeInterval(seconds)) }

    private func heard(_ text: String, settled: Bool) {
        guard aligner != nil else { return }
        let now = Date().timeIntervalSinceReferenceDate
        let fits = aligner?.hear(text, settled: settled, at: now) == .reading
        last.heard(text, fits: fits, settled: settled, at: now)
        guard fits, let place = aligner?.position else { return }
        lastFit = Date()
        if listening != nil { hold(Self.hold) }
        if reading?.place != place { reading?.place = place }
        // Words come several at once: the glasses are told by the clock, of the last of them.
        if reading?.hears != true { reading?.hears = true }
    }

    /// The glasses' sound, from `GlassesEars`.
    func feed(_ chunk: [Int16]) {
        guard listening != nil else { return }
        if let engine { return engine.feed(chunk) }
        early.append(chunk)
        // Forty milliseconds each: no more than five seconds.
        if early.count > 125 { early.removeFirst() }
    }

    func quiet(_ samples: Int) { engine?.quiet(samples) }

    // MARK: Time

    /// Runs while a script is open on the glasses that Lens knows, or one is practised.
    private func ticking() {
        guard clock == nil else { return }
        if languages == nil { Task { await look() } }
        clock = Task { [weak self] in
            while !Task.isCancelled, let self, self.tick() {
                try? await Task.sleep(for: .milliseconds(self.reading == nil && self.beginning == nil ? 1000 : 150))
            }
            self?.clock = nil
        }
    }

    private func tick() -> Bool {
        if let one = beginning, one.slot != open?.slot, Date() > one.by { beginning = nil }
        offer()
        if let now = reading {
            let since = Date().timeIntervalSince(lastFit)
            if now.hears, since > Self.waits { reading?.hears = false }
            send()
            if let slot = now.slot, let desk = Teleprompter.shared.desk, since > (now.place >= now.words.count ? Self.over : Self.stops) {
                LinkJournal.note("teleprompter: following ended at word \(now.place) of \(now.words.count)")
                tell(.done, desk, slot)
                stop()
            }
        }
        return open != nil || beginning != nil || reading != nil
    }

    private func send() {
        guard let now = reading, now.slot != nil, let desk = Teleprompter.shared.desk else { return }
        let clock = Date().timeIntervalSinceReferenceDate
        var message = pace?.next(hears: now.hears, place: now.place, pace: aligner?.pace, at: clock)
        if message == nil, last.due(at: clock) {
            message = pace?.rests(at: clock)
            if message != nil { last.told() }
        }
        guard let message else { return }
        Task { try? await desk.tell(message) }
    }
}
