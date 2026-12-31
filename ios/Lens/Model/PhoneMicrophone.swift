import UIKit

/// What is done with what the glasses' microphone hears: one spoken prompt at a time, a
/// stream to translate as people talk, or every sentence for the cards that come up by
/// themselves. Audio goes only to the relay on the desktop.
///
/// The sound is always the glasses' own (`GlassesEars`); the phone's microphone is never taken
/// up here. (The name is from when it was.) There is one sentence being gathered at a time. A
/// prompt or a translation takes the microphone from the cards, which start again when it is
/// done.
@MainActor
final class PhoneMicrophone: GlassesVoice {
    static let shared = PhoneMicrophone()

    private enum Ending { case stopped, cancelled }

    /// The language being translated from, as its two letters, or "auto" to let the desktop guess.
    static var spokenLanguage: String {
        get { UserDefaults.standard.string(forKey: "translateFrom") ?? "auto" }
        set { UserDefaults.standard.set(newValue, forKey: "translateFrom") }
    }

    private var ending: Ending?
    private var listening = false
    private var translation: Task<Void, Never>?
    /// A translation is taking the microphone up and has not started yet.
    private var preparing = false
    /// Which words are on the glasses while sentences overlap.
    private var page = LivePage()
    /// Drafts sent and not yet answered, and how many have been sent.
    private var draftsOut = 0
    private var draftsSent = 0
    /// How far into the sentence being said the last draft was taken.
    private var draftAt = 0.0
    /// The first draft goes once this much is held, about half a second of speech after the quiet
    /// kept in front of it, and another follows every `draftEvery` seconds.
    private static let firstDraft = 0.9
    private static let draftEvery = 0.5
    /// Without a relay: what listens to the sentence being said, and whether one is being asked for.
    private var hearing: LiveHearing?
    private var hearingAsked = false
    private var hearingAt = 0.0
    /// How long the stages of the last translations took, and how long the last one took to reach the glasses.
    private var timing = LiveTiming()
    private var lastShown: Int?
    /// How to say the wearer's own sentence is on the lens until then: a sentence still being
    /// said does not take its place before it can be read aloud. And which showing of it this
    /// is, so that its later screens are not shown once something else has been.
    private var sayUntil = ContinuousClock.now
    private var saying = 0
    private var failures = 0
    private var cards: Task<Void, Never>?
    /// The microphone a voice sample is being recorded from, while one is.
    private var sampling: LiveMicrophone?
    private var samplePreparing = false
    private var wantsCards: Bool { ProactiveCards.shared.on }
    private var busy: Bool { listening || preparing || translation != nil || sampling != nil }
    /// Something asked for is using a microphone, or about to: a question, a translation, a voice sample.
    var asked: Bool { busy || samplePreparing }

    private init() {}

    /// Start or stop what should be running, to match the settings. Safe to call at any time.
    func hold() async {
        if !wantsCards, !busy { release() }
        matchCards()
    }

    /// The microphone listened to: always the glasses' own.
    private var microphone: LiveMicrophone { GlassesEars.shared.ears }

    /// Done with it: what it has gathered is not kept.
    private func release() {
        microphone.capture(false)
    }

    /// Nothing is listened to, asked for or not, before that was agreed to once.
    private func agreed() throws {
        guard !ListeningConsent.agreed() else { return }
        ListeningAsk.shared.ask()
        throw RNLink.Failure(ListeningConsent.needed)
    }

    // MARK: One thing said

    func listen(_ told: @escaping @Sendable (Hearing) -> Void) async throws -> String {
        try agreed()
        // Known before anything is said, not after.
        guard let brain = Brain.current else { throw RelayError.badURL }
        // The one before was called off a moment ago, or is now: it lets go within a tenth of a second.
        if listening {
            ending = .cancelled
            for _ in 0..<20 where listening { try? await Task.sleep(for: .milliseconds(50)) }
        }
        guard !busy, !samplePreparing else {
            throw RNLink.Failure(sampling != nil || samplePreparing ? "Lens is recording a voice sample. Try again after that."
                : "Translate is using the microphone. Stop it, then try again.")
        }
        return try await AskAwake.during {
            let audio = try await self.gather(told)
            told(.over)
            do { return try await brain.transcribe(audio, type: "audio/wav") } catch { throw LensWords.short(error) }
        }
    }

    /// The sound of one prompt. The microphone is given back before it is turned into text, so that the
    /// cards go on and another prompt can begin.
    private func gather(_ told: @escaping @Sendable (Hearing) -> Void) async throws -> Data {
        (listening, ending) = (true, nil)
        return try await sound(SpokenPrompt(), told)
    }

    /// The same for whoever has set `listening` and `ending` already. `during` is called ten times a second, and may break it off by throwing.
    private func sound(_ prompt: SpokenPrompt, _ told: (Hearing) -> Void, during: (LiveMicrophone) throws -> Void = { _ in }) async throws -> Data {
        defer {
            listening = false
            matchCards()
        }
        pauseCards()
        let microphone = microphone
        microphone.capture(true)
        defer { release() }
        let began = ContinuousClock.now
        var prompt = prompt
        var state = SpokenPrompt.State.opening
        while ending == nil {
            try? await Task.sleep(for: .milliseconds(100))
            guard GlassesLink.shared.connected else { throw CancellationError() }
            try during(microphone)
            let now = microphone.moment
            let passed = ContinuousClock.now - began
            let status = GlassesEars.shared.status
            let before = state
            state = prompt.look(at: Double(passed.components.seconds) + Double(passed.components.attoseconds) / 1e18,
                                capturing: status?.want == true && status?.capturing == true, spoke: now.spoke, seconds: now.seconds, quiet: now.quiet)
            if before == .opening, state != .opening, state != .closed { told(.open) }
            if state != .opening, state != .listening { break }
        }
        let how = ending
        ending = nil
        if how == .cancelled { throw CancellationError() }
        if state == .closed {
            let why = GlassesEars.shared.status?.why
            LinkJournal.note("a question: the glasses' microphone did not open (\(why ?? "no reason given"))")
            throw SpokenPrompt.closed(why)
        }
        guard microphone.moment.spoke else {
            LinkJournal.note("heard nobody speak: nothing stood out from the room")
            throw SpokenPrompt.Nobody()
        }
        return microphone.wav(clear: true)
    }

    // MARK: For an app on the glasses

    /// The session an app has the microphone for, by number.
    private var appSession: Int?
    private var appSessions = 0

    /// The words made out while an app's sentence is being said.
    @MainActor private final class SoFar {
        var hearing: LiveHearing?
        var asking = false
        var at = 0.0
        var closed = false
    }

    /// One thing said, as for Ask, for an app (`HostedSenser`): the app is told the words and never gets the sound, and nothing
    /// of either is kept or logged. Not while listening is paused.
    func hear(told: @escaping @MainActor @Sendable (HostedHeard) -> Void) throws -> HostedSources.Ear {
        try agreed()
        guard !ListeningPause.shared.isPaused else { throw HostedRefusal.paused }
        guard GlassesLink.shared.connected else { throw HostedRefusal(words: "The glasses are not connected.") }
        guard let brain = Brain.current else { throw HostedRefusal(words: RelayAddress.missing) }
        guard !busy, !samplePreparing else { throw HostedRefusal(words: "The microphone is in use.") }
        // Here, not when the work begins: it may be called off before that.
        (listening, ending) = (true, nil)
        appSessions += 1
        let mine = appSessions, sofar = SoFar()
        appSession = mine
        var prompt = SpokenPrompt()
        prompt.most = HostedSenser.longest
        Task {
            await AskAwake.during {
                defer { sofar.hearing?.cancel() }
                let audio: Data
                do {
                    defer {
                        (appSession, sofar.closed) = (nil, true)
                        told(.closed)
                    }
                    audio = try await sound(prompt, { _ in }) { microphone in
                        if ListeningPause.shared.isPaused { throw HostedRefusal.paused }
                        makeOut(microphone, sofar, told)
                    }
                } catch is SpokenPrompt.Nobody {
                    return told(.done(""))
                } catch {
                    return told(.failed(RelayCall.problem(error) ?? "Listening was stopped."))
                }
                if let hearing = sofar.hearing, let line = await hearing.finish(Self.samples(audio)) { return told(.done(line.text)) }
                do {
                    told(.done(try await brain.transcribe(audio, type: "audio/wav")))
                } catch { told(.failed(LensWords.short(error).localizedDescription)) }
            }
        }
        let end = { @MainActor @Sendable [weak self] (how: Ending) in
            // Not one that has the microphone after it.
            if let self, appSession == mine { ending = how }
        }
        return .init(finish: { end(.stopped) }, cancel: { end(.cancelled) })
    }

    /// The words so far: heard as they are said on the phone itself, or asked of the relay about once a second.
    private func makeOut(_ microphone: LiveMicrophone, _ sofar: SoFar, _ told: @escaping @MainActor @Sendable (HostedHeard) -> Void) {
        let now = microphone.moment
        guard now.spoke, now.seconds >= Self.firstDraft else { return }
        if let hearing = sofar.hearing { return hearing.feed(microphone.held(after: hearing.taken)) }
        guard !sofar.asking, now.seconds - sofar.at >= 1 || sofar.at == 0 else { return }
        (sofar.asking, sofar.at) = (true, now.seconds)
        if BrainMode.isPhone {
            Task {
                let made = await PhoneBrain.shared.mind.listen { words in Task { @MainActor in told(.words(words)) } }
                if sofar.closed { made.cancel() } else { sofar.hearing = made }
            }
        } else {
            let audio = microphone.wav(clear: false)
            Task {
                let words = try? await Brain.current?.transcribe(audio, type: "audio/wav")
                sofar.asking = false
                if let words, !sofar.closed { told(.words(words)) }
            }
        }
    }

    /// The samples of a file `LiveMicrophone.wav` made.
    private static func samples(_ wav: Data) -> [Int16] {
        let bytes = [UInt8](wav.dropFirst(44))
        return stride(from: 0, to: bytes.count - 1, by: 2).map { Int16(bitPattern: UInt16(bytes[$0]) | UInt16(bytes[$0 + 1]) << 8) }
    }

    /// By what the glasses say of their microphone, not by the switch alone.
    func listens() async -> Bool {
        ProactiveCards.shared.on && !ListeningPause.shared.isPaused && GlassesEars.shared.status?.capturing == true
    }

    func stop() async { ending = .stopped }

    /// Asked for from the glasses' menu: keep nothing heard for a while, or with 0 listen again.
    func pauseListening(minutes: Int) async { ListeningPause.shared.pause(minutes: minutes) }

    func cancel() async { ending = .cancelled }

    // MARK: A voice sample

    /// How a voice sample is coming along.
    struct Sample: Sendable {
        /// Seconds recorded so far.
        let seconds: Double
        /// How loud it is now, from 0 (silence) to 1.
        let level: Double
        /// False once the glasses are not connected any more: no sound comes then.
        let running: Bool
    }

    /// Start recording a sample of someone's voice, for the desktop to learn it by. It takes the
    /// microphone from the cards the way a prompt does, and keeps the quiet between words too.
    /// End it with `endSample`, which gives the microphone back.
    func beginSample() async throws {
        try agreed()
        guard !busy, !samplePreparing else {
            throw RNLink.Failure("The microphone is busy with the glasses. Try again when that is done.")
        }
        guard GlassesLink.shared.connected else {
            throw RNLink.Failure("Connect the glasses first. Lens records only through the glasses' microphone.")
        }
        samplePreparing = true
        defer { samplePreparing = false }
        pauseCards()
        let microphone = microphone
        microphone.capture(true, whole: true)
        sampling = microphone
        UIApplication.shared.isIdleTimerDisabled = true
        LinkJournal.note("voice sample started")
    }

    /// The sample being recorded, or nil when none is.
    var sample: Sample? {
        guard let sampling else { return nil }
        let now = sampling.moment
        return Sample(seconds: now.seconds, level: Double(min(max((now.level + 60) / 45, 0), 1)), running: GlassesLink.shared.connected)
    }

    /// Stop recording the sample and hand it over as a WAV file, or nil if none was being
    /// recorded. Cards start again. Safe to call when nothing is being recorded.
    @discardableResult
    func endSample() -> Data? {
        guard let microphone = sampling else { return nil }
        sampling = nil
        UIApplication.shared.isIdleTimerDisabled = false
        let audio = microphone.wav(clear: true)
        LinkJournal.note("voice sample ended")
        release()
        matchCards()
        return audio
    }

    // MARK: Translation

    /// Translate as people talk: the sentence so far is sent twice a second while it is being
    /// said, and once more, whole, when the speaker pauses. A draft does not wait for the one
    /// before it to be answered; an answer that comes back after a later one is dropped.
    ///
    /// What was said is shown before its translation: with a relay as soon as the sentence is over, and
    /// without one as it is being said.
    func startTranslating(line show: @escaping @Sendable (TranslatedLine) -> Void) async throws {
        let line: @Sendable (String, String) -> Void = { show(TranslatedLine(heard: $0, english: $1)) }
        try agreed()
        guard translation == nil else { return }
        guard !listening, sampling == nil, !samplePreparing else { throw RNLink.Failure("The glasses are listening to something else. Try again in a moment.") }
        preparing = true
        defer { preparing = false }
        pauseCards()
        let microphone = microphone
        microphone.capture(true)
        page = LivePage()
        draftsOut = 0
        draftsSent = 0
        draftAt = 0
        dropHearing()
        timing = LiveTiming()
        lastShown = nil
        failures = 0
        sayUntil = .now
        saying += 1
        TranslateSaid.shared.clear()
        let from = Self.spokenLanguage
        if BrainMode.isPhone, from == "auto", let why = await PhoneBrain.noTongue() { throw RNLink.Failure(why) }
        let say = TranslateSaid.asked(for: from)
        // Left to the desktop, the pair is worked out and kept for this run of Translate.
        let auto = from == "auto"
        let session = auto ? UUID().uuidString : nil
        TranslateSaid.shared.pair(auto ? "" : nil)
        if auto { line(TranslateSaid.nameIt, TranslateSaid.lens("")) }
        // With Lens in front the phone stays awake for as long as it is translating.
        UIApplication.shared.isIdleTimerDisabled = true
        LinkJournal.note("translation started (\(UIApplication.shared.applicationState == .active ? "Lens in front" : "Lens in the background"))")
        translation = Task { [weak self] in
            await self?.sentences(from: microphone, growing: { microphone, number, seconds in
                self?.listen(to: microphone, number, seconds, from: from, session: session, show: show)
                // Two out at once at most: with the desktop out of reach they would only pile up.
                guard let self, self.draftsOut < 2, seconds >= Self.firstDraft, seconds - self.draftAt >= Self.draftEvery else { return }
                // Still talking: show what there is so far.
                self.draftAt = seconds
                self.draftsOut += 1
                self.draftsSent += 1
                let order = self.draftsSent
                // What is listening already has the sound.
                let audio = self.hearing == nil ? microphone.wav(clear: false) : Data()
                let how = Translating(from: from, partial: true, hearing: self.hearing)
                Task {
                    let result = try? await Brain.current?.translate(audio, how) { _ in }
                    self.draftsOut -= 1
                    guard let result, ContinuousClock.now >= self.sayUntil,
                          let next = self.page.draft(heard: result.heard, result.english, of: number, order: order) else { return }
                    show(next)
                }
            }, ended: { audio, number, moment in
                guard let self else { return }
                self.draftAt = 0
                let hearing = self.hearing
                self.hearing = nil
                self.hearingAt = 0
                let own = auto || BrainMode.isPhone ? microphone.own(of: audio) : nil
                let waited = LiveStages.waited(since: moment.saidUntil, now: Int64(Date().timeIntervalSince1970 * 1000), quiet: moment.quiet)
                let how = Translating(from: from, say: say, session: session, own: own, waited: waited, shown: self.lastShown, hearing: hearing)
                let ended = ContinuousClock.now
                Task {
                    defer { hearing?.cancel() }
                    LinkJournal.note("sentence \(number) ended (\(String(format: "%.1f", moment.seconds)) s)")
                    let result: Relay.Translation
                    do {
                        guard let brain = Brain.current else { throw RelayError.badURL }
                        result = try await brain.translate(audio, how) { words in
                            Task { @MainActor in
                                guard ContinuousClock.now >= self.sayUntil, let next = self.page.words(words, of: number, whole: true) else { return }
                                show(next)
                            }
                        }
                    } catch {
                        LinkJournal.note("sentence \(number): the desktop did not answer")
                        // Said on the glasses, so silence is never mistaken for nothing being said.
                        self.failures += 1
                        // Its words do not go on waiting for a translation.
                        if let next = self.page.finish(heard: "", english: "", of: number), ContinuousClock.now >= self.sayUntil { show(next) }
                        // By itself the phone knows at once what is the matter.
                        if BrainMode.isPhone, !RelayCall.calledOff(error) {
                            line("", (error as? AIError)?.lens ?? error.localizedDescription)
                        } else if self.failures == 2 {
                            LinkJournal.note("translation could not reach the desktop")
                            line("", Relay.current == nil ? RelayAddress.missing : "Can't reach your relay.")
                        }
                        return
                    }
                    self.failures = 0
                    // Only of a sentence that was translated: the others would make it look quicker than it is.
                    let came = ContinuousClock.now
                    var stages = LiveStages(waited: waited, heard: result.ms?.heard, translated: result.ms?.translated)
                    if !BrainMode.isPhone, let ms = result.ms, let heard = ms.heard, let translated = ms.translated {
                        stages.network = max(0, Int((came - ended) / .milliseconds(1)) - heard - translated)
                    }
                    let known = stages
                    let onGlasses: @Sendable () -> Void = {
                        let shown = Int((ContinuousClock.now - came) / .milliseconds(1))
                        Task { @MainActor in self.timed(known, shown: shown, sentence: number) }
                    }
                    // The pair the desktop has worked out goes in the dim line, in front of what
                    // was heard, and on the phone.
                    var heard = result.heard
                    if auto {
                        if let pair = result.pair { TranslateSaid.shared.pair(pair) }
                        let pair = TranslateSaid.shared.pair ?? ""
                        heard = result.hint.map { "\($0). \(TranslateSaid.nameIt)" }
                            ?? (pair.isEmpty ? result.heard : "[\(TranslateSaid.lens(pair))] \(result.heard)")
                        if result.command == true, !pair.isEmpty {
                            // The wearer named the language: said back, and nothing translated.
                            self.saying += 1
                            self.page.taken(by: number)
                            self.sayUntil = .now + .seconds(3)
                            line("Say it in English to hear it in \(pair)", TranslateSaid.lens(pair))
                            return
                        }
                    }
                    guard !result.english.isEmpty else {
                        if let next = self.page.finish(heard: result.heard, english: "", of: number), ContinuousClock.now >= self.sayUntil { show(next) }
                        return
                    }
                    if result.spoken == "en", result.native != nil, say || auto {
                        // The wearer's own sentence, to say in the other language. It takes the
                        // lens whatever is there, a screen at a time when it is long, and the
                        // phone shows it whole, in its own script.
                        self.saying += 1
                        let turn = self.saying
                        self.page.taken(by: number)
                        TranslateSaid.shared.show(native: result.native ?? result.english, say: result.say ?? "",
                                                  gloss: result.gloss ?? result.heard)
                        guard let cards = result.cards, !cards.isEmpty else {
                            // No respelling came. German and Spanish are still shown as written;
                            // Hindi and Marathi are in a script the glasses cannot draw.
                            let drawn = !(from.hasPrefix("hi") || from.hasPrefix("mr"))
                            let shown = auto ? GlassesWire.text(result.english, bytes: 240).count * 2 > result.english.count : drawn
                            show(TranslatedLine(heard: heard, english: shown ? result.english : "How to say that did not come. Say it again.", onGlasses: onGlasses))
                            return
                        }
                        self.sayUntil = .now + .seconds(cards.reduce(0) { $0 + TranslateSaid.hold($1) })
                        for (index, card) in cards.enumerated() {
                            show(TranslatedLine(heard: card.under, english: card.top, onGlasses: index == 0 ? onGlasses : nil))
                            guard index < cards.count - 1 else { break }
                            try? await Task.sleep(for: .seconds(TranslateSaid.hold(card)))
                            guard turn == self.saying, self.translation != nil else { return }
                        }
                        return
                    }
                    self.saying += 1
                    guard var next = self.page.finish(heard: heard, english: result.english, of: number) else { return }
                    next.onGlasses = onGlasses
                    show(next)
                }
            })
        }
    }

    func stopTranslating() async {
        guard let running = translation else { return }
        UIApplication.shared.isIdleTimerDisabled = false
        LinkJournal.note("translation stopped")
        running.cancel()
        await running.value
        translation = nil
        dropHearing()
        if let words = timing.words { LinkJournal.note(words) }
        release()
        matchCards()
    }

    /// Without a relay the words are made out while they are being said, and shown as they come.
    private func listen(to microphone: LiveMicrophone, _ number: Int, _ seconds: Double, from: String, session: String?,
                        show: @escaping @Sendable (TranslatedLine) -> Void) {
        guard BrainMode.isPhone else { return }
        if let hearing {
            hearing.feed(microphone.held(after: hearing.taken))
            return
        }
        // In a conversation it has to be known first whose voice it is, and so in which language to
        // listen. That can be told from a second of it.
        guard !hearingAsked, seconds >= (from == "auto" || from.contains("-") ? 1 : 0.5), seconds - hearingAt >= Self.draftEvery else { return }
        hearingAsked = true
        hearingAt = seconds
        let how = TranslateOptions(from: from, session: session ?? ""), own = microphone.ownSoFar
        let sentence = GlassesEars.shared.sentencesCut
        Task {
            let made = await PhoneBrain.shared.mind.listen(how, own: own) { words in
                Task { @MainActor in
                    guard self.translation != nil, ContinuousClock.now >= self.sayUntil,
                          let next = self.page.words(words, of: number, whole: false) else { return }
                    show(next)
                }
            }
            hearingAsked = false
            // The sentence may have ended meanwhile, or Translate.
            guard translation != nil, sentence == GlassesEars.shared.sentencesCut, hearing == nil else {
                made?.cancel()
                return
            }
            hearing = made
        }
    }

    private func dropHearing() {
        hearing?.cancel()
        hearing = nil
        hearingAsked = false
        hearingAt = 0
    }

    /// One translation is on the glasses: how long each stage of it took, for the journal. Numbers only.
    private func timed(_ stages: LiveStages, shown: Int, sentence: Int) {
        var stages = stages
        stages.shown = shown
        lastShown = shown
        timing.add(stages)
        LinkJournal.note("sentence \(sentence) translated: \(stages.words)")
        if timing.count % 25 == 0, let words = timing.words { LinkJournal.note(words) }
    }

    // MARK: Sentences

    /// Watches the microphone until cancelled and hands over each sentence as it ends: its audio,
    /// its number and how it ended. `growing` is called while one is still being said. Both
    /// translation and cards are cut this way.
    private func sentences(
        from microphone: LiveMicrophone,
        growing: (LiveMicrophone, Int, Double) -> Void,
        ended: (Data, Int, LiveMicrophone.Moment) -> Void
    ) async {
        var sentence = 1
        while !Task.isCancelled {
            try? await Task.sleep(for: .milliseconds(100))
            if Task.isCancelled { return }
            let now = microphone.moment
            guard now.spoke else { continue }
            if now.endsSentence {
                GlassesEars.shared.sentenceCut()
                ended(microphone.wav(clear: true), sentence, now)
                sentence += 1
            } else {
                growing(microphone, sentence, now.seconds)
            }
        }
    }

    // MARK: Cards

    /// The switch for cards changed.
    func cardsSwitched() {
        matchCards()
        if !ProactiveCards.shared.on, !busy { release() }
    }

    /// Start or stop sending sentences for cards, to match the switch and what else is going on.
    /// Safe to call at any time.
    private func matchCards() {
        guard wantsCards, !busy else {
            pauseCards()
            return
        }
        guard cards == nil else { return }
        cards = Task { [weak self] in await self?.runCards() }
    }

    /// Stop gathering sentences for cards. Whatever takes the microphone next starts it afresh.
    private func pauseCards() {
        cards?.cancel()
        cards = nil
        ProactiveCards.shared.microphone(listening: false, problem: nil)
    }

    private func runCards() async {
        guard !Task.isCancelled else { return }
        let microphone = microphone
        microphone.capture(true)
        ProactiveCards.shared.microphone(listening: true, problem: nil)
        LinkJournal.note("cards started (\(UIApplication.shared.applicationState == .active ? "Lens in front" : "Lens in the background"))")
        await sentences(from: microphone, growing: { microphone, _, _ in
            ProactiveCards.shared.growing(microphone, sentence: GlassesEars.shared.sentencesCut + 1)
        }, ended: { audio, _, moment in
            // From the glasses: which of it was loud enough there to be the wearer's own speech.
            ProactiveCards.shared.sentence(audio, own: GlassesEars.shared.ears.own(of: audio), said: moment, cut: GlassesEars.shared.sentencesCut)
        })
    }
}
