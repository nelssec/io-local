import Foundation

/// What a sentence leaves to be finished: asked for once a turn, waited for no longer than is said, and taken once.
@MainActor func laterAskTests() async {
    /// A relay and a phone whose waits end when the test says so.
    @MainActor final class Stand {
        var asked: [String] = [], shown: [String] = [], awake: [Double?] = [], waits: [Double] = []
        var sleeping: [CheckedContinuation<Void, Never>] = []
        var held: [String: CheckedContinuation<String, any Error>] = [:]
        var came: [String] = []
        lazy var asks = LaterAsks<String>(
            ask: { id in
                self.asked.append(id)
                return try await withTaskCancellationHandler {
                    try await withCheckedThrowingContinuation { self.held[id] = $0 }
                } onCancel: { Task { @MainActor in self.held.removeValue(forKey: id)?.resume(throwing: CancellationError()) } }
            },
            show: { self.shown.append($0) }, came: { self.came.append("\($0) \($1 ?? "-")") }, awake: { self.awake.append($0) }, again: { ($0 as? RelayError)?.isTemporary == true },
            pause: { seconds in
                self.waits.append(seconds)
                await withCheckedContinuation { self.sleeping.append($0) }
            })

        func settle() async { for _ in 0..<50 { await Task.yield() }; try? await Task.sleep(for: .milliseconds(20)) }
        /// Every wait so far is over, those called off as well.
        func pass() async { await settle(); sleeping.forEach { $0.resume() }; sleeping = []; await settle() }
        func answer(_ id: String, _ text: String) async { held.removeValue(forKey: id)?.resume(returning: text); await settle() }
        func fail(_ id: String, _ error: any Error) async { held.removeValue(forKey: id)?.resume(throwing: error); await settle() }
    }

    await test("the relay is asked once for a turn, after the newest sentence of it") {
        let stand = Stand()
        for askIn in [6000, 5900, 2500] { stand.asks.left("a", askIn: askIn, said: true) }
        await stand.settle()
        try expect(stand.asked.isEmpty, "asked early: \(stand.asked)")
        await stand.pass()
        try expect(stand.asked == ["a"] && stand.waits.last == 2.5, "asked \(stand.asked) after \(stand.waits)")
        // One more sentence joins while that is held: the relay answers the same request when the turn is over.
        stand.asks.left("a", askIn: 6000, said: true)
        await stand.pass()
        try expect(stand.asked == ["a"], "asked twice: \(stand.asked)")
        await stand.answer("a", "card")
        try expect(stand.shown == ["card"] && stand.awake.last! == nil, "shown \(stand.shown), awake \(stand.awake)")
        try expect(stand.awake.compactMap { $0 }.allSatisfy { $0 == LaterAsk.longest }, "awake \(stand.awake)")
    }
    await test("a turn that another follows is asked for at once, and so is what is no turn; a wait is never longer than ten seconds") {
        let stand = Stand()
        stand.asks.left("a", askIn: 6000, said: true)
        stand.asks.left("b", askIn: 90_000, said: true)
        await stand.settle()
        try expect(stand.asked == ["a"], "\(stand.asked)")
        await stand.pass()
        try expect(stand.asked == ["a", "b"] && stand.waits.last == LaterAsk.furthest, "\(stand.asked) \(stand.waits)")
        await stand.answer("a", "one")
        try expect(stand.awake.last! != nil, "let go with one still out")
        let awake = stand.awake.count
        // What an answer leads to keeps nobody awake longer.
        stand.asks.left("c", askIn: nil, said: false)
        await stand.settle()
        try expect(stand.asked == ["a", "b", "c"] && stand.awake.count == awake, "\(stand.asked) \(stand.awake)")
        await stand.answer("b", "two")
        await stand.answer("c", "three")
        try expect(stand.shown == ["one", "two", "three"] && stand.awake.last! == nil, "\(stand.shown) \(stand.awake)")
    }
    await test("a pause ends the wait and a request that is held, and nothing is asked or shown after it") {
        let stand = Stand()
        try expect(stand.asks.end() == nil && stand.awake.isEmpty, "something ended with nothing there")
        stand.asks.left("a", askIn: 6000, said: true)
        try expect(stand.asks.end() == "a" && stand.awake.last! == nil, "\(stand.awake)")
        await stand.pass()
        try expect(stand.asked.isEmpty, "asked while paused")
        stand.asks.left("b", askIn: nil, said: true)
        await stand.settle()
        try expect(stand.asks.end() == "b" && stand.awake.last! == nil, "\(stand.awake)")
        await stand.settle()
        try expect(stand.held.isEmpty && stand.asked == ["b"] && stand.shown.isEmpty, "held \(stand.held.count) asked \(stand.asked) shown \(stand.shown)")
    }
    await test("a request that the phone slept through is made once more, a refused one is not") {
        let stand = Stand()
        stand.asks.left("a", askIn: nil, said: true)
        await stand.settle()
        await stand.fail("a", RelayError.unreachable)
        try expect(stand.asked == ["a", "a"], "\(stand.asked)")
        await stand.answer("a", "card")
        stand.asks.left("b", askIn: nil, said: true)
        await stand.settle()
        await stand.fail("b", RelayError.server(404, "Nothing is waiting under that number."))
        stand.asks.left("c", askIn: nil, said: true)
        await stand.settle()
        for _ in 0..<2 { await stand.fail("c", RelayError.unreachable) }
        try expect(stand.asked == ["a", "a", "b", "c", "c"] && stand.shown == ["card"] && stand.awake.last! == nil, "\(stand.asked) \(stand.shown)")
    }
    await test("the answer to a question is waited for longer, and it is said when none can be had, but not after a pause") {
        let stand = Stand()
        stand.asks.left("a", askIn: nil, said: true, asked: true)
        await stand.settle()
        try expect(stand.awake == [LaterAsk.question], "\(stand.awake)")
        await stand.answer("a", "Paris.")
        stand.asks.left("b", askIn: nil, said: true, asked: true)
        await stand.settle()
        for _ in 0..<2 { await stand.fail("b", RelayError.unreachable) }
        try expect(stand.came == ["a Paris.", "b -"] && stand.shown == ["Paris."], "\(stand.came)")
        stand.asks.left("c", askIn: nil, said: true, asked: true)
        await stand.settle()
        stand.asks.end()
        await stand.settle()
        try expect(stand.came.count == 2, "told of one that was called off: \(stand.came)")
        var rule = AwakeRule()
        let start = Date(timeIntervalSince1970: 1_000_000)
        rule.waits(LaterAsk.question, at: start)
        rule.waits(LaterAsk.longest, at: start + 2)
        try expect(abs(rule.left(at: start + 2) - 26) < 0.001, "the next sentence cut it short: \(rule.left(at: start + 2))")
    }
    await test("Lens is awake eight seconds after a sound, and twenty at most for an answer") {
        var rule = AwakeRule()
        let start = Date(timeIntervalSince1970: 1_000_000)
        try expect(rule.left(at: start) == 0, "awake for nothing")
        rule.heard(at: start)
        rule.waits(LaterAsk.longest, at: start + 1.4)
        try expect(abs(rule.left(at: start + 9) - 12.4) < 0.001 && rule.left(at: start + 21.5) == 0, "\(rule.left(at: start + 9))")
        rule.waits(nil, at: start + 3)
        try expect(abs(rule.left(at: start + 3) - 5) < 0.001 && rule.left(at: start + 9) == 0, "the answer came: \(rule.left(at: start + 3))")
    }
    await test("what the relay hands over is named in the next request until that is answered, and taken once") {
        let had = HandedOver()
        var card: String? = "Ask: who books the crane?", pushes: [String]? = ["Paris."], reminders: [Int]? = [1, 2], timers: [Int]? = []
        had.fresh(["a", "b", "c", "d"], card: &card, pushes: &pushes, reminders: &reminders, timers: &timers)
        try expect(card?.isEmpty == false && pushes == ["Paris."] && reminders == [1, 2] && had.toSay == ["a", "b", "c", "d"], "\(had.toSay)")
        try expect(HandedOver.query(had.toSay).value == "a,b,c,d" && HandedOver.query([]).value == "", "the query")
        // It did not hear of them, and sends two again with something new.
        (card, pushes, reminders, timers) = ("Ask: who books the crane?", [], [2, 3], [60])
        had.fresh(["a", "d", "e", "f"], card: &card, pushes: &pushes, reminders: &reminders, timers: &timers)
        try expect(card == "" && reminders == [3] && timers == [60], "\(String(describing: card)) \(String(describing: reminders)) \(String(describing: timers))")
        had.said(["a", "b", "c", "d"])
        try expect(had.toSay == ["e", "f"], "\(had.toSay)")
        // Ids that do not fit what came: shown, rather than lost.
        (card, pushes, reminders, timers) = ("", ["Paris."], nil, nil)
        had.fresh(["b", "x"], card: &card, pushes: &pushes, reminders: &reminders, timers: &timers)
        try expect(pushes == ["Paris."], "left out")
    }
}
