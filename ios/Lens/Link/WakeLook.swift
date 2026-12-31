import Foundation

/// When to ask the relay whether a sentence that is still being said begins with the wake phrase, so that the box on the glasses
/// need not wait for the end of it. Only of sentences that seem to be the wearer's own, near their start, and a few times at
/// most: the sound is on the phone already, so the glasses do nothing for it.
struct WakeLook: Sendable {
    /// Seconds held (about 0.35 of them from before the first word) when "Hey Claude" and the start of the next word are in it.
    static let first = 1.5
    /// Or a pause this long after at least so much: the phrase said by itself. The end of a sentence takes 0.6.
    static let paused = 0.25
    static let least = 0.8
    /// Once more this much later, when the relay could not tell yet; and no later in the sentence, nor more often, than this.
    static let again = 0.5
    static let latest = 3.2
    static let most = 3
    /// How much of it the glasses must have marked loud enough to be the wearer's.
    static let share = 0.3

    private var sentence = -1
    private var looks = 0
    private var at = 0.0
    private var restedAt = false
    private var over = false
    private var asking = false

    /// Whether to look now, at a sentence known by its number. `own` is only asked for when the time has come.
    mutating func due(sentence now: Int, seconds: Double, quiet: Double, own: () -> String?) -> Bool {
        if now != sentence { self = WakeLook(sentence: now) }
        guard !over, !asking else { return false }
        guard looks < Self.most, seconds <= Self.latest else {
            over = true
            return false
        }
        let rested = Self.rested(quiet) && seconds >= Self.least && !restedAt
        guard rested || seconds >= (looks == 0 ? Self.first : at + Self.again) else { return false }
        guard Self.mine(own()) >= Self.share else { return false }
        (looks, at, asking) = (looks + 1, seconds, true)
        if rested { restedAt = true }
        return true
    }

    /// The relay has said of `sentence` whether it is worth another look.
    mutating func answered(sentence done: Int, more: Bool) {
        guard done == sentence else { return }
        asking = false
        if !more { over = true }
    }

    static func rested(_ quiet: Double) -> Bool { quiet >= paused }

    /// The part of the frames that are marked, from what goes to the relay (`GlassesAudio.ownQuery`); 0 without marks.
    static func mine(_ own: String?) -> Double {
        guard let halves = own?.split(separator: "~").first?.split(separator: "."), halves.count == 2, let frames = Int(halves[0]), frames > 0 else { return 0 }
        return Double(halves[1].reduce(0) { $0 + ($1.hexDigitValue ?? 0).nonzeroBitCount }) / Double(frames)
    }

    init() {}
    private init(sentence: Int) { self.sentence = sentence }
}

/// How long the box for the wake phrase took, for the journal: milliseconds, and never a word.
struct WakeTiming: Sendable, Equatable {
    /// From the first sound of the sentence, by the glasses' clock, until it was sent to the relay.
    var spoken: Int?
    /// Of that, from the last sound until then.
    var waited: Int?
    var relay: Int
    var shown: Int

    /// From the first sound to the box.
    var whole: Int? { spoken.map { $0 + relay + shown } }

    var words: String {
        let parts = [("first sound to sending", spoken), ("of it after the last sound", waited), ("the relay", relay), ("onto the glasses", shown), ("in all", whole)]
        return parts.compactMap { name, ms in ms.map { "\(name) \($0)" } }.joined(separator: ", ") + " ms"
    }

    /// How long ago `then` was, both in milliseconds since 1970, or nil where that cannot be right.
    static func since(_ then: Int64?, _ now: Int64) -> Int? {
        then.flatMap { (0...60_000).contains(now - $0) ? Int(now - $0) : nil }
    }
}
