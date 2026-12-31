import Foundation

/// How long each stage of one translated sentence took, in milliseconds, for telling where a delay
/// comes from. Numbers only: what was said is never in it.
struct LiveStages: Sendable, Equatable {
    /// From the end of speech until the sentence was taken for finished.
    var waited: Int?
    /// Turning it into words, any wait for the recogniser included.
    var heard: Int?
    /// Translating the words.
    var translated: Int?
    /// On the way to the relay and back. Nothing without one.
    var network: Int?
    /// From the translation's arrival until the glasses had it.
    var shown: Int?

    /// Each stage by name, in order.
    var all: [(name: String, ms: Int?)] {
        [("waited", waited), ("heard", heard), ("translated", translated), ("network", network), ("shown", shown)]
    }

    var words: String { all.compactMap { one in one.ms.map { "\(one.name) \($0)" } }.joined(separator: ", ") + " ms" }

    /// How long ago speech ended, by the glasses' own clock where it is known and believable. Otherwise the
    /// quiet that was counted, which leaves out how long the sound was on its way.
    static func waited(since said: Int64?, now: Int64, quiet: Double) -> Int {
        let counted = Int(quiet * 1000)
        guard let said, (0...20_000).contains(now - said) else { return counted }
        return Int(now - said)
    }
}

/// The last fifty sentences.
struct LiveTiming: Sendable {
    static let most = 50
    private var kept: [LiveStages] = []
    private(set) var count = 0

    mutating func add(_ stages: LiveStages) {
        kept = (kept + [stages]).suffix(Self.most)
        count += 1
    }

    /// The middle of the values and what nine in ten are at or under, or nil without any.
    static func spread(_ values: [Int]) -> (median: Int, slow: Int)? {
        guard !values.isEmpty else { return nil }
        let sorted = values.sorted()
        let at = { (share: Double) in sorted[max(0, Int((Double(sorted.count) * share).rounded(.up)) - 1)] }
        return (at(0.5), at(0.9))
    }

    /// "the last 50 translations, median/90th percentile: waited 640/900, heard ..."
    var words: String? {
        let stages = LiveStages().all.indices.compactMap { at in
            Self.spread(kept.compactMap { $0.all[at].ms }).map { "\(LiveStages().all[at].name) \($0.median)/\($0.slow)" }
        }
        guard !stages.isEmpty else { return nil }
        return "the last \(kept.count) translations, median/90th percentile: \(stages.joined(separator: ", ")) ms"
    }
}
