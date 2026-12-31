import Foundation

/// When the start of a sentence is looked at for the wake phrase, and what the journal says of how long the box took.
@MainActor func wakeLookTests() async {
    let mine = "75." + String(repeating: "f", count: 18) + "e", theirs = "75." + String(repeating: "0", count: 19)
    /// The tenths of a second at which a sentence is looked at that is said until `until`, if the relay answers at once.
    func looks(until: Double = 9, own: String? = mine, more: Bool) -> [Int] {
        var look = WakeLook(), at: [Int] = []
        for tenth in 4...40 {
            let now = Double(tenth) / 10
            guard look.due(sentence: 1, seconds: now, quiet: max(0, now - until), own: { own }) else { continue }
            at.append(tenth)
            look.answered(sentence: 1, more: more)
        }
        return at
    }

    await test("the start of the wearer's sentence is looked at once, and three times at most") {
        try expect(looks(more: false) == [15], "once: \(looks(more: false))")
        try expect(looks(more: true) == [15, 20, 25], "again: \(looks(more: true))")
    }

    await test("the phrase by itself is looked at in the pause after it, before the sentence has ended") {
        let at = looks(until: 1.05, more: false)
        try expect(at == [13] || at == [14], "in the pause: \(at)")
        // A cough is nothing to ask about.
        try expect(looks(until: 0.4, own: "20.00000", more: false).isEmpty, "a cough")
    }

    await test("nobody else's sentence is looked at, nor one the glasses said nothing of") {
        try expect(looks(own: theirs, more: true).isEmpty && looks(own: nil, more: true).isEmpty, "somebody else's")
        try expect(abs(WakeLook.mine("8.f0~8.00") - 0.5) < 0.001 && WakeLook.mine("nonsense") == 0, "the share")
    }

    await test("one look at a time, and each sentence begins afresh") {
        var look = WakeLook()
        try expect(look.due(sentence: 1, seconds: 1.5, quiet: 0, own: { mine }), "the first")
        try expect(!look.due(sentence: 1, seconds: 2.2, quiet: 0, own: { mine }), "while the relay is asked")
        try expect(look.due(sentence: 2, seconds: 1.5, quiet: 0, own: { mine }), "the next sentence")
        // An answer about the one before says nothing of this one.
        look.answered(sentence: 1, more: true)
        try expect(!look.due(sentence: 2, seconds: 2.2, quiet: 0, own: { mine }), "an answer of before")
    }

    await test("what the box took is said in milliseconds, and nothing that cannot be right") {
        let timing = WakeTiming(spoken: WakeTiming.since(1000, 2500), waited: WakeTiming.since(2400, 2500), relay: 400, shown: 90)
        try expect(timing.words == "first sound to sending 1500, of it after the last sound 100, the relay 400, onto the glasses 90, in all 1990 ms", timing.words)
        try expect(WakeTiming(spoken: WakeTiming.since(5000, 2500), waited: nil, relay: 400, shown: 90).words == "the relay 400, onto the glasses 90 ms", "a clock that is off")
        let live = LiveMicrophone()
        live.capture(true)
        let loud = (0..<640).map { Int16(3000 * sin(Double($0) * 0.17)) }, still = [Int16](repeating: 3, count: 640)
        for at in 0..<10 { live.add(still, until: Int64(1000 + at * 40)) }
        for at in 10..<20 { live.add(loud, until: Int64(1000 + at * 40)) }
        try expect(live.moment.saidFrom == 1360 && live.moment.saidUntil == 1760, "\(live.moment)")
        _ = live.wav(clear: true)
        try expect(live.moment.saidFrom == nil, "the next sentence")
    }
}
