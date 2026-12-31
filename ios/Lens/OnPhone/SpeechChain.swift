import Foundation

/// Listening for hours with a recogniser made for a minute.
///
/// Each stretch of speech the gate lets through is a session of its own. One that runs too long is
/// cut, and the next session is given the last two seconds again: a word cut in half by the one is
/// heard whole by the other, and `Stitch` sees to it that none is given out twice. A session that
/// fails is started again from the last word that was settled. Only one runs at a time; sound that
/// comes meanwhile waits.
///
/// A session can also say nothing at all and break off nowhere. That is as it should be when a machine or music let the
/// gate open, and not when somebody spoke. So the same sound is given once more to a fresh session, a second look: words
/// from it mean the first had gone deaf, and none from either that there most likely were none.
final class SpeechChain: SpeechEngine, @unchecked Sendable {
    struct Limits: Sendable {
        /// Heard again by the next session at a cut.
        var overlap = 2.0
        /// The most sound heard again after a failure.
        var replay = 15.0
        /// How long a session may take to finish once its sound has ended.
        var patience = 8.0
        /// Tries at one stretch of speech before it is given up.
        var tries = 3
        /// Sound waiting, in seconds, before more is let go.
        var waiting = 120.0
        /// Sound with no word made of it, in seconds, before a second look in the middle of a stretch. Twice as long each time after.
        var deaf = 12.0
        /// A stretch this long that ends without a word gets a second look too.
        var worth = 3.0
    }

    /// How it has gone so far. Numbers only.
    struct Counts: Sendable, Equatable {
        /// Stretches of speech the gate let through, and those of them no word was made of.
        var stretches = 0, wordless = 0
        var sessions = 0
        /// Sessions begun again because one broke off.
        var restarts = 0
        /// Second looks at sound no word came of, and those that found words the first had missed.
        var looks = 0, revived = 0
        /// Seconds of sound let through.
        var speech = 0.0
    }

    private struct Stretch: Sendable {
        let at: Int
        let sound: AsyncStream<[Int16]>
    }

    private static let rate = Double(SilenceGate.rate)
    private let recogniser: any Recogniser
    private let limits: Limits
    private let lock = NSLock()

    // All of these with the lock held.
    private var gate: SilenceGate
    /// Less than a step of sound, waiting for the rest.
    private var left: [Int16] = []
    private var open: AsyncStream<[Int16]>.Continuation?
    private var stretches: AsyncStream<Stretch>.Continuation?
    private var events: AsyncStream<SpeechEvent>.Continuation?
    private var worker: Task<Void, Never>?
    private var stitch = Stitch()
    private var backlog = 0
    private var overrun = false
    private var counted = Counts()
    /// Words given out in the stretch being heard.
    private var words = 0

    var counts: Counts { lock.withLock { counted } }

    init(_ recogniser: any Recogniser, limits: Limits = Limits(), gate: SilenceGate = SilenceGate()) {
        self.gate = gate
        self.recogniser = recogniser
        self.limits = limits
    }

    deinit { worker?.cancel() }

    // MARK: SpeechEngine

    func start(language: String, vocabulary: [String]) async throws -> AsyncStream<SpeechEvent> {
        // Made and thrown away: what is wrong with the language or the permission is said now, not at the first word.
        try await recogniser.session(language: language, vocabulary: vocabulary).cancel()
        let (stream, events) = AsyncStream<SpeechEvent>.makeStream()
        let (queue, stretches) = AsyncStream<Stretch>.makeStream()
        let limits = limits, recogniser = recogniser
        lock.withLock {
            self.events = events
            self.stretches = stretches
            worker = Task { [weak self] in
                for await stretch in queue {
                    await self?.hear(stretch, with: { try await recogniser.session(language: language, vocabulary: vocabulary) }, limits)
                }
                events.finish()
            }
        }
        return stream
    }

    func feed(_ pcm: [Int16]) {
        lock.withLock {
            left += pcm
            var at = 0
            while left.count - at >= SilenceGate.step {
                take(Array(left[at..<(at + SilenceGate.step)]))
                at += SilenceGate.step
            }
            left.removeFirst(at)
        }
    }

    func quiet(_ samples: Int) {
        lock.withLock {
            flush()
            pass(gate.quiet(samples))
        }
    }

    func finish() async {
        let worker = lock.withLock {
            flush()
            pass(gate.end())
            stretches?.finish()
            stretches = nil
            return self.worker
        }
        await worker?.value
    }

    // MARK: The gate, with the lock held

    private func flush() {
        let rest = left
        left = []
        if !rest.isEmpty { take(rest) }
    }

    private func take(_ chunk: [Int16]) {
        if Double(backlog) / Self.rate > limits.waiting {
            if !overrun { events?.yield(.failed(.behind)) }
            overrun = true
            pass(gate.quiet(chunk.count))
        } else {
            overrun = false
            pass(gate.take(chunk))
        }
    }

    private func pass(_ passed: SilenceGate.Passed) {
        switch passed {
        case .nothing: break
        case .open(let sound, let at):
            guard let stretches else { return }
            let (stream, open) = AsyncStream<[Int16]>.makeStream()
            self.open = open
            counted.stretches += 1
            stretches.yield(Stretch(at: at, sound: stream))
            give(sound)
        case .sound(let sound): give(sound)
        case .close(let sound):
            give(sound)
            open?.finish()
            open = nil
        }
    }

    private func give(_ sound: [Int16]) {
        guard let open, !sound.isEmpty else { return }
        backlog += sound.count
        counted.speech += Double(sound.count) / Self.rate
        open.yield(sound)
    }

    // MARK: One stretch of speech

    /// A session at work, and what is known of how it is doing.
    private final class Run: @unchecked Sendable {
        let session: any RecogniserSession
        /// Where in the whole its first sample lies.
        let at: Int
        var reader: Task<Void, Never>?
        /// This is a second look at the sound up to here, in seconds of the whole.
        let looksTo: Double?
        private let lock = NSLock()
        private var _given = 0
        private var wordAt = 0
        private var found = false
        private var _failure: SpeechFailure?
        private var _cutAt: Double?

        init(_ session: any RecogniserSession, at: Int, looksTo: Double?) {
            (self.session, self.at, self.looksTo) = (session, at, looksTo)
        }

        var given: Int { lock.withLock { _given } }
        /// Samples given since a word last came of any.
        var wordless: Int { lock.withLock { _given - wordAt } }
        func gave(_ count: Int) { lock.withLock { _given += count } }
        /// Words came, the first at `start`. True, once, if a second look found what the first had missed.
        func spoke(from start: Double) -> Bool {
            lock.withLock {
                wordAt = _given
                guard !found, let looksTo, start < looksTo else { return false }
                found = true
                return true
            }
        }

        var failure: SpeechFailure? {
            get { lock.withLock { _failure } }
            set { lock.withLock { _failure = newValue } }
        }
        /// Where it was cut in the middle of speech, in seconds.
        var cutAt: Double? {
            get { lock.withLock { _cutAt } }
            set { lock.withLock { _cutAt = newValue } }
        }
    }

    private func hear(_ stretch: Stretch, with make: @Sendable () async throws -> any RecogniserSession, _ limits: Limits) async {
        /// What may have to be heard again, and where it starts.
        var again: [Int16] = []
        var from = stretch.at
        var run: Run?
        var tries = 0
        var looksTo: Double?
        var looked = false
        var patience = limits.deaf
        lock.withLock {
            stitch.begin(at: Double(stretch.at) / Self.rate, again: false)
            words = 0
        }

        func start() async {
            do {
                let begun = Run(try await make(), at: from, looksTo: looksTo)
                lock.withLock { counted.sessions += 1 }
                begun.reader = Task { [weak self] in
                    do {
                        for try await piece in begun.session.results { self?.heard(piece, in: begun) }
                    } catch {
                        begun.failure = error as? SpeechFailure ?? .recogniser("unknown")
                    }
                }
                begun.session.feed(again)
                begun.gave(again.count)
                run = begun
            } catch {
                miss(error as? SpeechFailure ?? .recogniser("start"))
            }
        }

        /// One try gone. The last one says so, and what cannot get better is not tried again.
        func miss(_ failure: SpeechFailure) {
            tries = failure.mayPass ? tries + 1 : limits.tries
            if tries >= limits.tries { emit(.failed(failure)) }
        }

        /// After a failure: what has been settled need not be heard again, but for a moment to join on by.
        func rewind(to moment: Double) {
            let wanted = min(max(Int(moment * Self.rate), from), from + again.count)
            again.removeFirst(wanted - from)
            from = wanted
        }

        func close(_ ending: Run) async {
            ending.session.end()
            await wait(for: ending, limits.patience)
        }

        func recover(_ failure: SpeechFailure) {
            miss(failure)
            lock.withLock { counted.restarts += 1 }
            run?.session.cancel()
            run = nil
            let settled = lock.withLock { stitch.settledTo }
            rewind(to: settled - 1)
            lock.withLock { stitch.begin(at: Double(from) / Self.rate, again: true) }
        }

        /// The sound nothing came of goes to a fresh session.
        func lookAgain() {
            looked = true
            looksTo = Double(from + again.count) / Self.rate
            run?.session.cancel()
            run = nil
            let settled = lock.withLock {
                counted.looks += 1
                return stitch.settledTo
            }
            rewind(to: settled - 1)
            lock.withLock { stitch.begin(at: Double(from) / Self.rate, again: true) }
        }

        for await sound in stretch.sound {
            lock.withLock { backlog -= sound.count }
            guard tries < limits.tries else { continue }
            again += sound
            let most = Int((max(limits.replay, recogniser.longest) + limits.overlap) * Self.rate)
            if again.count > most { rewind(to: Double(from + again.count - most) / Self.rate) }
            if let failure = run?.failure { recover(failure) }
            guard let now = run else {
                if tries < limits.tries { await start() }
                continue
            }
            now.session.feed(sound)
            now.gave(sound.count)
            if now.wordless == 0 { patience = limits.deaf }
            if Double(now.wordless) / Self.rate >= patience {
                patience *= 2
                lookAgain()
                await start()
                continue
            }
            guard Double(now.given) / Self.rate >= recogniser.longest else { continue }
            // Too long: this one ends here, in the middle of speech, and the next hears the last of it again.
            let cut = Double(now.at + now.given) / Self.rate
            now.cutAt = cut
            await close(now)
            if let failure = now.failure {
                recover(failure)
            } else {
                run = nil
                tries = 0
                rewind(to: cut - limits.overlap)
                lock.withLock { stitch.begin(at: Double(from) / Self.rate, again: true) }
            }
        }
        // The end of the speech, or of trying: a session that breaks off here gets its tries as well.
        while tries < limits.tries, !Task.isCancelled {
            if run == nil { await start() }
            guard let now = run else { continue }
            await close(now)
            if let failure = now.failure {
                recover(failure)
                continue
            }
            guard !looked, lock.withLock({ words }) == 0, Double(again.count) / Self.rate >= limits.worth else { break }
            lookAgain()
        }
        let rest = lock.withLock { stitch.end() }
        if !rest.isEmpty { emit(.final(HeardLine(words: rest))) }
        lock.withLock { counted.wordless += words == 0 ? 1 : 0 }
    }

    /// Until everything has been read from it, or it has had long enough.
    private func wait(for run: Run, _ seconds: Double) async {
        guard let reader = run.reader else { return }
        let alarm = Task {
            try await Task.sleep(for: .seconds(seconds))
            run.failure = .recogniser("no answer")
            run.session.cancel()
            reader.cancel()
        }
        await reader.value
        alarm.cancel()
    }

    private func heard(_ piece: Recognised, in run: Run) {
        let offset = Double(run.at) / Self.rate
        func moved(_ words: [HeardWord]) -> [HeardWord] {
            words.map { HeardWord(text: $0.text, start: $0.start + offset, end: $0.end + offset) }
        }
        let all = switch piece { case .volatile(let words), .settled(let words): words }
        if let first = all.first, run.spoke(from: first.start + offset) { lock.withLock { counted.revived += 1 } }
        switch piece {
        case .volatile(let words):
            var trial = lock.withLock { stitch }
            let fresh = trial.settle(moved(words), cutAt: nil)
            if !fresh.isEmpty { emit(.partial(HeardLine(words: fresh))) }
        case .settled(let words):
            let fresh = lock.withLock { stitch.settle(moved(words), cutAt: run.cutAt) }
            if !fresh.isEmpty { emit(.final(HeardLine(words: fresh))) }
        }
    }

    private func emit(_ event: SpeechEvent) {
        let events = lock.withLock {
            if case .final(let line) = event { words += line.words.count }
            return self.events
        }
        events?.yield(event)
    }
}

extension SpeechFailure {
    /// Trying again could help.
    var mayPass: Bool {
        if case .recogniser = self { true } else { false }
    }
}

/// Joins what one session heard to what the next heard of the same moment, so that every word is
/// given out once.
struct Stitch {
    /// The last words given out.
    private(set) var said: [HeardWord] = []
    /// Words at a cut, perhaps cut in half: the next session is asked for them first.
    private var held: [HeardWord] = []
    /// The session begun last hears again what the one before heard.
    private var joining = false
    private var began = 0.0

    /// How far everything has been settled, in seconds.
    var settledTo: Double { max(said.last?.end ?? 0, began) }

    /// A session starts. `again`: it is given sound the last one had too.
    mutating func begin(at start: Double, again: Bool) {
        joining = again
        if !again { began = start }
    }

    /// Words that will not change, less those given out already. `cutAt` is where the session was cut
    /// in the middle of speech.
    mutating func settle(_ words: [HeardWord], cutAt: Double?) -> [HeardWord] {
        var fresh = words
        if joining, let last = said.last, let first = fresh.first {
            fresh.removeFirst(repeated(in: fresh))
            // Past what both heard: from here on nothing is a repeat.
            if !fresh.isEmpty || first.start > last.end { joining = false }
        }
        // Not before the next session has got as far as the words held back.
        if !held.isEmpty, let reached = words.last?.end, reached > held[0].start + 0.05 {
            let near = held[0].start - 0.3
            let theirs = fresh.contains { $0.end > near && $0.start < held[held.count - 1].end + 0.3 }
            if !theirs { fresh = held + fresh }
            if !fresh.isEmpty { held = [] }
        }
        if let cutAt {
            let whole = fresh.prefix { $0.end <= cutAt - 0.2 }.count
            held = Array(fresh[whole...])
            fresh.removeSubrange(whole...)
        }
        said = Array((said + fresh).suffix(40))
        return fresh
    }

    /// The stretch of speech is over: what nobody heard better.
    mutating func end() -> [HeardWord] {
        defer { held = [] }
        said = Array((said + held).suffix(40))
        return held
    }

    /// How many of the first words are ones already given out.
    private func repeated(in words: [HeardWord]) -> Int {
        guard let last = said.last else { return 0 }
        // Heard differently or not, a word whose middle lies before the end of the last one is not new.
        let byTime = words.prefix { ($0.start + $0.end) / 2 < last.end }.count
        // The latest word both heard, at about the same moment: whatever the clock says, it ends there.
        for (back, one) in said.reversed().prefix(12).enumerated() {
            let same = words.indices.filter { abs(words[$0].start - one.start) <= 0.8 && Self.alike(words[$0].text, one.text) }
            guard let match = same.min(by: { abs(words[$0].start - one.start) < abs(words[$1].start - one.start) }) else { continue }
            return back == 0 ? match + 1 : max(match + 1, byTime)
        }
        return byTime
    }

    /// How many letters have to be changed, put in or left out to make one of the other.
    private static func apart(_ a: String, _ b: String) -> Int {
        let (a, b) = (Array(a.utf16), Array(b.utf16))
        var row = Array(0...b.count)
        for i in a.indices {
            var next = [i + 1]
            for j in b.indices { next.append(min(next[j] + 1, row[j + 1] + 1, row[j] + (a[i] == b[j] ? 0 : 1))) }
            row = next
        }
        return row[b.count]
    }

    static func alike(_ a: String, _ b: String) -> Bool {
        let bare = { (text: String) in String(text.lowercased().filter { $0.isLetter || $0.isNumber }) }
        let (x, y) = (bare(a), bare(b))
        return x == y || (min(x.count, y.count) >= 5 && apart(x, y) <= 1)
    }
}
