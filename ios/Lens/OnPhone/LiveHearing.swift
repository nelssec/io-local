import Foundation

/// One sentence turned into words while it is still being said, for Translate without a relay.
///
/// The recogniser is given the sound as it comes and says what it makes of it so far, so nothing is recognised twice
/// and little is left to do when the sentence ends. It is for one sentence in one language.
final class LiveHearing: @unchecked Sendable {
    let language: String

    private let lock = NSLock()
    // All of these with the lock held.
    private var session: (any RecogniserSession)?
    /// Sound that came before the recogniser was ready.
    private var early: [Int16] = []
    private var count = 0
    private var over = false, calledOff = false
    private var settled: [HeardWord] = []
    private var likely: [HeardWord] = []
    private var last = ""
    private var work: Task<Bool, Never>?

    private let tell: @Sendable (String) -> Void
    private let patience: Duration

    init(_ language: String, _ parts: PhoneMind.Parts, patience: Duration = .seconds(5), words: @escaping @Sendable (String) -> Void) {
        (self.language, self.patience, tell) = (language, patience, words)
        // Kept sound makes way for it, as for any live sentence.
        parts.live.begin()
        let task = Task { [weak self] in
            defer { parts.live.end() }
            do {
                let settings = parts.settings()
                let session = try await parts.recogniser(language).session(language: language, vocabulary: [settings.phrase] + settings.terms)
                guard let self else {
                    session.cancel()
                    return false
                }
                self.open(session)
                for try await piece in session.results { self.take(piece) }
                return true
            } catch {
                return false
            }
        }
        lock.withLock { work = task }
    }

    deinit { session?.cancel() }

    /// How many samples of the sentence it has been given.
    var taken: Int { lock.withLock { count } }

    /// What has been made out so far.
    var words: String { lock.withLock { HeardLine(words: settled + likely).text } }

    /// More of the sentence.
    func feed(_ sound: [Int16]) {
        lock.withLock {
            guard !over, !sound.isEmpty else { return }
            count += sound.count
            if let session { session.feed(sound) } else { early += sound }
        }
    }

    /// The sentence is over: `whole` is all of it. Its words, or nil when there are none or it broke off.
    func finish(_ whole: [Int16]) async -> HeardLine? {
        let taken = taken
        if taken < whole.count { feed(Array(whole[taken...])) }
        let work = lock.withLock {
            if !over { session?.end() }
            over = true
            return self.work
        }
        let alarm = Task { [weak self, patience] in
            try await Task.sleep(for: patience)
            self?.cancel()
        }
        defer { alarm.cancel() }
        guard await work?.value == true else { return nil }
        return lock.withLock { calledOff || settled.isEmpty ? nil : HeardLine(words: settled) }
    }

    /// Not wanted any more.
    func cancel() {
        let session = lock.withLock {
            (over, calledOff) = (true, true)
            return self.session
        }
        session?.cancel()
    }

    private func open(_ session: any RecogniserSession) {
        let stopped = lock.withLock {
            self.session = session
            if calledOff { return true }
            if !early.isEmpty { session.feed(early) }
            early = []
            if over { session.end() }
            return false
        }
        if stopped { session.cancel() }
    }

    private func take(_ piece: Recognised) {
        let words: String? = lock.withLock {
            switch piece {
            case .volatile(let more): likely = more
            case .settled(let more):
                settled += more
                likely = []
            }
            let now = HeardLine(words: settled + likely).text
            // Once the sentence is over its words come with `finish`.
            guard !over, !now.isEmpty, now != last else { return nil }
            last = now
            return now
        }
        if let words { tell(words) }
    }
}
