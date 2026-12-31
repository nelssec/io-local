import Foundation

/// What shows of a translation as sentences overlap, how often, and how long its stages took.
@MainActor func livePageTests() async {
    func seen(_ line: TranslatedLine?) -> String {
        guard let line else { return "nothing" }
        let half = { (words: String?, along: TranslatedLine.Along) in words.map { "\($0)(\(along.rawValue))" } ?? "-" }
        return half(line.english, line.englishIs) + " / " + half(line.heard, line.heardIs)
    }
    func same(_ got: String, _ wanted: String) throws { try expect(got == wanted, "got \(got), wanted \(wanted)") }

    await test("a sentence's words show at once, its translation comes above them, and what is late does not undo that") {
        var page = LivePage()
        try same(seen(page.words("Wo ist", of: 1, whole: false)), "- / Wo ist(1)")
        try same(seen(page.draft("Where is", of: 1, order: 1)), "Where is(1) / -")
        try same(seen(page.words("Wo ist der Bahnhof?", of: 1, whole: true)), "- / Wo ist der Bahnhof?(2)")
        // Drafts overtake each other.
        try same(seen(page.draft("Where is the st", of: 1, order: 3)), "Where is the st(1) / -")
        try same(seen(page.draft("Where is the", of: 1, order: 2)), "nothing")
        try same(seen(page.finish(heard: "Wo ist der Bahnhof?", english: "Where is the station?", of: 1)), "Where is the station?(0) / Wo ist der Bahnhof?(0)")
        try same(seen(page.words("Wo", of: 1, whole: false)), "nothing")
        try same(seen(page.draft("Where is the", of: 1, order: 4)), "nothing")
    }

    await test("a translation that comes while the next sentence is being said is not lost, nor are that one's words") {
        var page = LivePage()
        _ = page.words("Guten Tag.", of: 1, whole: true)
        try same(seen(page.words("Wie", of: 2, whole: false)), "- / Wie(1)")
        try same(seen(page.finish(heard: "Guten Tag.", english: "Hello.", of: 1)), "Hello.(0) / -")
        // With a draft of the next already above, the two share the line.
        try same(seen(page.draft("How", of: 2, order: 1)), "How(1) / -")
        _ = page.finish(heard: "Wie geht es?", english: "How are you?", of: 2)
        try same(seen(page.draft("And", of: 4, order: 2)), "And(1) / (1)")
        try same(seen(page.finish(heard: "Gut.", english: "Good.", of: 3)), "Good. And(1) / Gut.(0)")
        try same(seen(page.draft("And you", of: 4, order: 3)), "Good. And you(1) / -")
        try same(seen(page.finish(heard: "Und dir?", english: "And you?", of: 4)), "And you?(0) / Und dir?(0)")
    }

    await test("noise clears only the words it put there, and letters the glasses lack are not sent as gaps") {
        var page = LivePage()
        try same(seen(page.finish(heard: "", english: "", of: 1)), "nothing")
        _ = page.words("Hm", of: 2, whole: false)
        try same(seen(page.finish(heard: "", english: "", of: 2)), "- / (0)")
        try same(seen(page.words("\u{939}\u{92E} \u{915}\u{932} \u{91D}\u{940}\u{932}", of: 3, whole: true)), "nothing")
        page.taken(by: 5)
        try same(seen(page.words("Ja", of: 4, whole: true)), "nothing")
    }

    await test("words on their way go at most three times a second, the newest of them; finished ones at once") {
        var pace = LinePace()
        let start = ContinuousClock.now
        func at(_ ms: Int) -> ContinuousClock.Instant { start + .milliseconds(ms) }
        let saying = { (words: String) in TranslatedLine(heard: words, heardIs: .saying) }
        var sent = 0
        // A word every 50 ms for three seconds.
        var due: Int?
        for ms in stride(from: 0, to: 3000, by: 50) {
            if let time = due, ms >= time {
                due = nil
                if pace.due(at: at(ms)) != nil {
                    pace.shown(at: at(ms))
                    sent += 1
                }
            }
            let next = pace.take(saying("word \(ms)"), at: at(ms))
            if next.show != nil {
                pace.shown(at: at(ms))
                sent += 1
            }
            if let wait = next.wait { due = ms + Int(wait / .milliseconds(1)) + 1 }
        }
        try expect((7...10).contains(sent), "\(sent) in three seconds")
        // Held back: the halves are put together, and a finished one takes what waits along.
        pace = LinePace()
        pace.shown(at: start)
        try expect(pace.take(saying("Wo ist"), at: at(10)).wait == .milliseconds(323), "when")
        let second = pace.take(TranslatedLine(english: "Where", englishIs: .saying), at: at(20))
        try expect(second.show == nil && second.wait == nil, "asked for twice")
        try expect(pace.due(at: at(100)) == nil, "too soon")
        try same(seen(pace.take(TranslatedLine(english: "Hello."), at: at(120)).show), "Hello.(0) / Wo ist(1)")
        try expect(pace.due(at: at(400)) == nil, "shown twice")
    }

    await test("the stages of a translation are told in numbers, with their middle and slow end") {
        try expect(LiveStages.waited(since: 10_000, now: 11_150, quiet: 0.6) == 1150, "by the glasses' clock")
        try expect(LiveStages.waited(since: nil, now: 11_150, quiet: 0.6) == 600 && LiveStages.waited(since: 12_000, now: 11_150, quiet: 0.61) == 610
            && LiveStages.waited(since: 10, now: 1_000_000, quiet: 0.6) == 600, "a clock that cannot be right")
        try same(LiveStages(waited: 1150, heard: 410, translated: 1320, shown: 95).words, "waited 1150, heard 410, translated 1320, shown 95 ms")
        var timing = LiveTiming()
        try expect(timing.words == nil, "of nothing")
        for one in 1...60 { timing.add(LiveStages(waited: 600, heard: one * 10)) }
        try same(timing.words ?? "", "the last 50 translations, median/90th percentile: waited 600/600, heard 350/550 ms")
        try expect(timing.count == 60, "counted")
    }
}
