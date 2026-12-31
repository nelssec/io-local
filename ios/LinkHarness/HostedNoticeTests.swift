import Foundation

private final class Clock: @unchecked Sendable {
    private let lock = NSLock()
    private var time = Date(timeIntervalSince1970: 1_800_000_000)
    var now: Date { lock.withLock { time } }
    func pass(_ seconds: Double) { lock.withLock { time += seconds } }
}

@MainActor private final class Shown { var all: [String] = [] }

/// Notices that hosted apps leave with Lens, shown when the app is closed.
@MainActor func hostedNoticeTests() async {
    let clock = Clock(), shown = Shown(), store = UserDefaults(suiteName: "lens-notices-\(UUID().uuidString)")!
    @MainActor func open() -> HostedNotices { HostedNotices(defaults: store, now: { clock.now }) { shown.all.append("\($0.name): \($0.text)") } }
    var notices = open()
    func at(_ seconds: Double, _ text: String) -> String { "{\"at\":\((clock.now.timeIntervalSince1970 + seconds) * 1000),\"text\":\"\(text)\"}" }

    await test("hosted notices: one is shown at its time, once, with the app's own name, also after Lens was started again") {
        notices.connected()
        try expect(notices.ask("a", name: "Egg timer", at(600, "Done")).isEmpty && shown.all.isEmpty, "too early")
        // The next takes its place: an app has one.
        try expect(notices.ask("a", name: "Egg timer", at(300, "Your eggs\\nare ready \\u001f")).isEmpty && notices.waiting("a")?.text == "Your eggs are ready", "\(String(describing: notices.waiting("a")))")
        clock.pass(299)
        notices.turn()
        try expect(shown.all.isEmpty, "a second early")
        notices = open()
        notices.connected()
        clock.pass(1)
        notices.turn()
        notices.turn()
        try expect(shown.all == ["Egg timer: Your eggs are ready"] && notices.waiting("a") == nil, "\(shown.all)")
        shown.all = []
        // By its own clock, with nobody calling.
        _ = notices.ask("a", name: "A", at(0, "now"))
        try expect(shown.all == ["A: now"], "\(shown.all)")
    }

    await test("hosted notices: with the glasses away one waits an hour at most, and one for their return needs them to have been away") {
        clock.pass(4000)
        shown.all = []
        _ = notices.ask("a", name: "A", at(60, "late"))
        _ = notices.ask("b", name: "B", at(60, "too late"))
        _ = notices.ask("c", name: "C", "{\"text\":\"welcome\"}")
        notices.disconnected()
        clock.pass(120)
        // A short drop: the timed ones are shown, and the return does not count.
        notices.connected()
        try expect(shown.all == ["A: late", "B: too late"] && notices.waiting("c") != nil, "\(shown.all)")
        _ = notices.ask("b", name: "B", at(60, "too late"))
        notices.disconnected()
        clock.pass(60 + 3601)
        notices.turn()
        try expect(shown.all.count == 2, "shown with the glasses away")
        notices.connected()
        try expect(shown.all.dropFirst(2) == ["C: welcome"] && notices.waiting("b") == nil, "\(shown.all)")
    }

    await test("hosted notices: six an hour for all apps together, whatever they ask for, and none for one that lost its leave") {
        clock.pass(4000)
        shown.all = []
        for turn in 0..<40 {
            _ = notices.ask(turn % 2 == 0 ? "a" : "b", name: "A", at(0, "\(turn)"))
            clock.pass(10)
        }
        try expect(shown.all.count == HostedNotices.anHour && notices.waiting("a") == nil, "\(shown.all.count) were shown")
        clock.pass(3600)
        _ = notices.ask("a", name: "A", at(0, "again"))
        try expect(shown.all.count == HostedNotices.anHour + 1, "none an hour later")
        for (json, why) in [("x", "read"), (#"{"text":"  "}"#, "words"), (at(8 * 86_400, "far"), "seven days"), (at(-120, "past"), "seven days"), (#"{"at":"soon","text":"a"}"#, "read")] {
            let said = notices.ask("a", name: "A", json)
            try expect(said.hasPrefix("!") && said.contains(why), "\(json): \(said)")
        }
        _ = notices.ask("a", name: "A", at(60, String(repeating: "w", count: 300)))
        _ = notices.ask("b", name: "B", at(60, "b"))
        try expect(notices.waiting("a")!.text.utf8.count <= HostedNotices.textBytes, "too long")
        _ = notices.ask("a", name: "A", "")
        try expect(notices.waiting("a") == nil && notices.waiting("b") != nil, "not taken back")
        notices.keepOnly(["a"])
        clock.pass(60)
        notices.turn()
        try expect(shown.all.count == HostedNotices.anHour + 1, "shown for an app that is gone")
        notices.disconnected()
    }

    await test("hosted notices: an app has the call only with leave, and its words come as it gave them") {
        final class Asked: @unchecked Sendable { @MainActor var all: [String] = [] }
        let asked = Asked()
        func run(_ grants: HostedSandbox.Grants) async throws -> [String] {
            let script = """
            console.log(typeof iolocal.notice);
            if (iolocal.notice) {
              iolocal.notice.at(new Date(5000), 'one'); iolocal.notice.onConnect('two'); iolocal.notice.cancel();
              try { iolocal.notice.at('soon', 'x'); } catch (e) { console.log(e.message); }
              try { iolocal.notice.at(6000, 'refused'); } catch (e) { console.log(e.message); }
            }
            console.log('done');
            """
            let package = try ZipMaker.app(script, ",\"permissions\":[\"iolocal.notice\"]")
            try expect(package.wantsNotice && package.notOffered.isEmpty, "\(package.permissions)")
            let said = Said()
            let sandbox = HostedSandbox(package, grants: grants) { said.note($0) }
            sandbox.start()
            for _ in 0..<500 where !said.logs.contains(where: { $0.hasSuffix("done") }) { try await Task.sleep(for: .milliseconds(20)) }
            sandbox.stop()
            return said.logs
        }
        let without = try await run(.init())
        try expect(without.contains { $0.hasSuffix(": undefined") } && without.contains { $0.hasSuffix("done") }, "\(without)")
        let with = try await run(.init(notice: { json in
            asked.all.append(json)
            return json.contains("refused") ? "!Not that one." : ""
        }))
        try expect(asked.all == [#"{"at":5000,"text":"one"}"#, #"{"text":"two"}"#, "", #"{"at":6000,"text":"refused"}"#], "\(asked.all)")
        try expect(with.contains { $0.hasSuffix("That is not a time.") } && with.contains { $0.hasSuffix("Not that one.") }, "\(with)")
    }
}
