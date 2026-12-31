import Foundation

/// One question the wearer asked on the glasses' Ask page, and its answer.
struct AskTurn: Codable, Sendable, Equatable {
    var question: String
    var answer: String
}

/// The conversation on the glasses' Ask page: what goes along with the next question, so that "and
/// tomorrow?" is understood. It is only in the phone's memory, never on its disk, and is gone five
/// minutes after the last answer, when the wearer begins a new topic, and when Lens is closed.
final class AskTalk: @unchecked Sendable {
    static let shared = AskTalk()

    /// The most that goes along. `talkSaid` in shared/prompts/rules.mjs holds to the same.
    static let most = (turns: 8, characters: 6000)
    static let kept: TimeInterval = 300

    /// How a `listen` from the Ask page came about: its index. Glasses with an older build send 0,
    /// and know nothing of `starting`, `asking` and `answered` (`talk.rs` in the firmware).
    enum How: Int, Sendable { case once = 0, spoken, follow, afresh }

    private let lock = NSLock()
    private var held: [AskTurn] = []
    private var last = Date.distantPast

    /// What was said so far, oldest first.
    func turns(at now: Date) -> [AskTurn] {
        lock.withLock {
            if now.timeIntervalSince(last) > Self.kept { held = [] }
            return held
        }
    }

    func add(_ turn: AskTurn, at now: Date) {
        lock.withLock {
            if now.timeIntervalSince(last) > Self.kept { held = [] }
            last = now
            held = Self.fitting(held + [turn])
        }
    }

    func forget() { lock.withLock { held = [] } }

    static func fitting(_ turns: [AskTurn]) -> [AskTurn] {
        var room = most.characters
        let kept = turns.suffix(most.turns).reversed().prefix { turn in
            room -= turn.question.count + turn.answer.count
            return room >= 0
        }
        return kept.reversed()
    }
}
