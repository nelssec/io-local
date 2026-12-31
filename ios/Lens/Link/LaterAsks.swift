import Foundation

enum LaterAsk {
    /// Seconds Lens stays awake at most, after the reply to a sentence, for what that sentence left to be finished: iOS gives
    /// about 30 in the background. A turn ends within 6, and the model is given 8. What comes later still is not lost: the
    /// relay keeps it for the next request.
    static let longest = 20.0
    /// The same for the answer to a question the wearer asked, for which the relay waits 25.
    static let question = 28.0
    /// The longest wait before asking, whatever the relay says.
    static let furthest = 10.0
}

/// Fetches what a sentence left to be finished on the relay: the card for the talk it was part of, something looked up, an
/// answer, a reminder. Sentences said close together are one turn with one number, and the relay says in how long the turn
/// ends if nobody speaks. So only the newest of them is waited for, and the relay is asked once for a turn. Nothing runs
/// here while there is nothing to fetch.
@MainActor
final class LaterAsks<Reply: Sendable> {
    private let ask: @MainActor (String) async throws -> Reply
    private let show: @MainActor (Reply) -> Void
    /// What was asked for has come, or nil: it could not be had. Not told after `end`.
    private let came: @MainActor (String, Reply?) -> Void
    /// Stay awake for so many seconds from now; nil: no longer, on account of this.
    private let awake: @MainActor (Double?) -> Void
    /// Whether to ask once more after this failure.
    private let again: @MainActor (any Error) -> Bool
    private let pause: @MainActor (Double) async -> Void
    private var turn: (id: String, wait: Task<Void, Never>)?
    private var asking: [String: (number: Int, task: Task<Void, Never>)] = [:]
    private var count = 0

    init(ask: @escaping @MainActor (String) async throws -> Reply, show: @escaping @MainActor (Reply) -> Void,
         came: @escaping @MainActor (String, Reply?) -> Void = { _, _ in }, awake: @escaping @MainActor (Double?) -> Void,
         again: @escaping @MainActor (any Error) -> Bool, pause: @escaping @MainActor (Double) async -> Void) {
        (self.ask, self.show, self.came, self.awake, self.again, self.pause) = (ask, show, came, awake, again, pause)
    }

    /// A reply came with a number, and with `askIn` ms when that is a turn still going on. `said`: it was the reply to a
    /// sentence; `asked`: to a question. What an earlier answer led to does not keep Lens awake any longer than that sentence does.
    func left(_ id: String, askIn: Int?, said: Bool, asked: Bool = false) {
        if said { awake(asked ? LaterAsk.question : LaterAsk.longest) }
        if let before = turn {
            before.wait.cancel()
            turn = nil
            // Another turn has begun, so that one is over.
            if before.id != id { fetch(before.id) }
        }
        // Asked already: the relay answers that one when the turn ends, however long it has become.
        guard asking[id] == nil else { return }
        guard let askIn, askIn > 0 else { return fetch(id) }
        turn = (id, Task { [weak self, pause] in
            await pause(min(Double(askIn) / 1000, LaterAsk.furthest))
            guard !Task.isCancelled, let self else { return }
            self.turn = nil
            self.fetch(id)
        })
    }

    /// Listening was paused, or the glasses were folded or have gone: nothing is waited for any more. Gives the number of
    /// something that was, if there was any.
    @discardableResult
    func end() -> String? {
        let id = turn?.id ?? asking.keys.first
        guard let id else { return nil }
        turn?.wait.cancel()
        turn = nil
        for (_, one) in asking { one.task.cancel() }
        asking = [:]
        awake(nil)
        return id
    }

    private func fetch(_ id: String) {
        guard asking[id] == nil else { return }
        count += 1
        let number = count
        asking[id] = (number, Task {
            var reply: Reply?
            for attempt in 1...2 {
                do {
                    reply = try await ask(id)
                    break
                } catch {
                    // The phone slept and the connection is gone. The relay has kept what there was.
                    if Task.isCancelled || attempt == 2 || !again(error) { break }
                }
            }
            if asking[id]?.number == number { asking[id] = nil }
            if !Task.isCancelled { came(id, reply) }
            // Whatever has come is shown, for the relay has let go of it.
            if let reply { show(reply) }
            if !Task.isCancelled, turn == nil, asking.isEmpty { awake(nil) }
        })
    }
}

/// How long Lens asks iOS to let it go on in the background: a little after each sound from the glasses, so that what was
/// said can be sent, and until an answer that is waited for has come.
struct AwakeRule {
    static let afterSound = 8.0
    private var sound = Date.distantPast
    private var answer = Date.distantPast

    mutating func heard(at now: Date) { sound = now.addingTimeInterval(Self.afterSound) }
    /// For an answer, so many seconds from now; nil when it has come, or is not waited for any more.
    /// The next sentence does not shorten the wait for the answer to a question.
    mutating func waits(_ seconds: Double?, at now: Date) { answer = seconds.map { max(answer, now.addingTimeInterval($0)) } ?? .distantPast }
    /// The seconds left to stay awake, 0 when there is no need.
    func left(at now: Date) -> Double { max(0, max(sound, answer).timeIntervalSince(now)) }
}
