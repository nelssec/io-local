import Foundation

/// Answering a message from the glasses: the whole way over the link, and the shortcut's steps. The shortcut and
/// the phone's notifications are stand-ins: nothing here can send a message.
private actor ReplyPhone: GlassesBackend {
    var ready = ["Yes", "On my way \u{1F697}", "Call you later"]
    var asked: [WaitingReply] = []
    var says = ""
    func set(ready: [String]? = nil, says: String = "") {
        if let ready { self.ready = ready }
        self.says = says
        asked = []
    }
    func replies() async -> [String] { ready }
    func reply(_ reply: WaitingReply) async -> String {
        asked.append(reply)
        return says
    }
    func glance() async throws -> GlanceFeed { GlanceFeed() }
    func agents() async throws -> [AgentInfo] { [] }
    func recent() async throws -> [RecentMeeting] { [] }
    func todoDone(title: String) async throws {}
    func agentSummary(pane: String) async throws -> AgentSummary { throw RNLink.Failure("none") }
    func agentAnswer(pane: String, choice: String, mark: String) async throws {}
    func agentOutput(pane: String) async throws -> String { "" }
    func agentPrompt(pane: String, text: String) async throws {}
    func ask(_ question: String, after: [AskTurn]) async throws -> String { "" }
    func mark(id: String, at: Date) async throws {}
}

private actor Rings {
    var rung = 0, handed = 0
    func ring() { rung += 1 }
    func hand() { handed += 1 }
}

@MainActor private func refused(_ step: () async throws -> Void) async -> Bool {
    do { try await step() } catch { return true }
    return false
}

@MainActor func replyTests() async {
    let backend = ReplyPhone(), line = Responder()
    let link = GlassesSession(transport: line, phone: phone, timeout: .seconds(5))
    let bridge = GlassesBridge(session: link, backend: backend, voice: microphone, phone: { nil })
    func wearer(_ inputs: String...) async { for input in inputs { await line.command("I " + input) } }
    func shows(_ what: String, _ wanted: ([String]) -> Bool) async throws {
        var last: [String] = []
        for _ in 0..<200 {
            // The page follows what Lens sent as its time goes by.
            await line.command("T 20")
            last = await line.screen()
            if wanted(last) { return }
            try await Task.sleep(for: .milliseconds(20))
        }
        throw Failed(message: "\(what): the lens shows \(last)")
    }
    /// A message comes, and the wearer turns the crown on its banner.
    func arrives(_ uid: Int, _ what: String) async {
        await line.command("T 12000")
        await line.command("A new \(uid) 4 \(what)")
        await line.command("T 500")
        await wearer("turn")
        await line.command("T 500")
    }
    for command in ["C 1", "I wake", "T 12000", "I open"] { await line.command(command) }
    let running = Task { try await bridge.run() }
    bridge.post(.notify(["com.apple.MobileSMS" + GlassesWire.separator + "Messages", "*"]))

    await test("a message is answered from its banner, and Lens is told only its app, its title and the reply") {
        try await shows("signed in") { $0[0].contains("notify=2") }
        await backend.set(says: "Given to Messages for Zo\u{eb}: Yes")
        await arrives(41, "com.apple.MobileSMS|Zo\u{eb} \u{2764}|Are you coming? The secret is 1234|Reply|Clear")
        try await shows("opened, on Reply") { $0[0].hasPrefix("Dashboard Notice") && !$0[0].contains("banner=") && $0.contains { $0.contains("[Reply]") } }
        await wearer("press")
        try await shows("the ready replies") { $0.count > 1 && $0[1].hasPrefix("REPLY - ") && Array($0.dropFirst(3).prefix(4)) == ["> Back", "  Yes", "  On my way", "  Call you later"] }
        let before = await line.written.count
        await wearer("down", "down", "press")
        try await shows("what became of it") { $0[0].contains("banner=Reply|Given to Messages for Zo") }
        let asked = await backend.asked
        // The name as the phone wrote it, not as the glasses can draw it; the reply with its emoji.
        try expect(asked == [WaitingReply(to: ReplySender(app: "com.apple.MobileSMS", title: "Zo\u{eb} \u{2764}"), text: "On my way \u{1F697}")], "\(asked)")
        try expect(asked.first?.canGoAlone == true, "one person")
        try expect(await line.written.count > before, "nothing was said")
    }

    await test("a message to a group is told as one, and is never sent to one person") {
        await backend.set(says: "Not sent.")
        await arrives(42, "com.apple.MobileSMS|Sam|Dinner at 7?||Clear|To you & Jo")
        await wearer("press")
        try await shows("the menu") { $0.count > 1 && $0[1] == "REPLY - Sam" && $0.contains("  Yes") }
        await wearer("down", "press")
        try await shows("told") { $0[0].contains("banner=Reply|Not sent.") }
        let asked = await backend.asked
        try expect(asked.count == 1 && asked[0].to.group && !asked[0].canGoAlone, "\(asked)")
    }

    await test("with no ready replies the glasses say so, and a press on the banner still only puts it away") {
        await backend.set(ready: [])
        await arrives(43, "com.apple.MobileSMS|Jo|Hello||Clear")
        await wearer("press")
        try await shows("why not") { $0[0].contains("banner=Reply|There are no ready replies.") }
        await wearer("press")
        try await shows("put away") { !$0[0].contains("banner=") && $0[0].hasPrefix("Dashboard Notice") }
        try expect(await backend.asked.isEmpty, "something was sent")
    }
    running.cancel()
    _ = await running.result
    await link.close()

    await test("the ready replies are what the glasses can show whole, at most three") {
        try expect(ReadyReplies.clean([" Yes ", "", "\u{1F44D}", "No", "On my way", "Fourth"]) == ["Yes", "No", "On my way"], "cleaned")
        let long = ReadyReplies.fitted(String(repeating: "\u{e9}", count: 60))
        try expect(ReadyReplies.label(long).utf8.count <= ReadyReplies.bytes && long.count == 20, "\(long.count)")
        let wire = GlassesWire.replies(tag: 255, Array(repeating: String(repeating: "a", count: 40), count: 3))
        try expect(wire.utf8.count <= GlassesWire.Field.replies.capacity, "\(wire.utf8.count)")
        try expect(GlassesWire.replied(tag: 255, String(repeating: "a", count: 500)).utf8.count <= GlassesWire.Field.replied.capacity, "outcome")
    }

    await test("only a message from one person in Messages goes out by itself; the others open filled in") {
        func reply(_ app: String, _ title: String = "Sam", group: Bool = false) -> WaitingReply {
            WaitingReply(to: ReplySender(app: app, title: title, group: group), text: "On my way & back?")
        }
        try expect(reply("com.apple.mobilesms").canGoAlone, "Messages")
        try expect(!reply("com.apple.MobileSMS", group: true).canGoAlone && !reply("com.apple.MobileSMS", "").canGoAlone, "not certain who")
        try expect(!reply("net.whatsapp.WhatsApp").canGoAlone, "WhatsApp")
        try expect(ReplyApp.of("NET.WHATSAPP.WhatsApp")?.link("On my way & back?")?.absoluteString == "whatsapp://send?text=On%20my%20way%20%26%20back%3F", "the link")
        try expect(ReplyApp.messages.link("x") == nil && ReplyApp.of("com.example.game") == nil, "no link")
    }

    await test("without a tap goes only what is from one person for certain, once it is switched on after a test") {
        let sure = HandsFree(on: true, tested: true, starts: true, mayNotify: true, marksGroups: true)
        func reply(_ title: String = "Sam", app: String = ReplyApp.messages.id, group: Bool = false) -> WaitingReply {
            WaitingReply(to: ReplySender(app: app, title: title, group: group), text: "Yes")
        }
        func with(_ change: (inout HandsFree) -> Void) -> HandsFree { var made = sure; change(&made); return made }
        try expect(sure.waits(reply()) == nil, "one person")
        try expect(HandsFree().waits(reply()) == "" && !HandsFree().offered, "it is on from the start")
        // Each thing that is missing has it wait.
        try expect(with { $0.on = false }.waits(reply()) == "", "switched off")
        try expect(with { $0.tested = false }.waits(reply()) == "" && !with { $0.tested = false }.offered, "not tested")
        try expect(with { $0.starts = false }.waits(reply()) == "" && !with { $0.starts = false }.offered, "before iOS 27")
        try expect(with { $0.mayNotify = false }.waits(reply()) == "", "no notifications")
        // A second line, no name, and no word yet that this iPhone marks groups.
        try expect(sure.waits(reply(group: true)) == "It was said to a group.", "a group")
        try expect(HandsFree().waits(reply(group: true)) == "It was said to a group.", "a group, switched off")
        try expect(sure.waits(reply("")) == "The name is too long to be sure of.", "no name")
        try expect(with { $0.marksGroups = false }.waits(reply()) == "It may be from a group.", "groups not told apart")
        try expect(sure.waits(reply(app: "net.whatsapp.WhatsApp")) == "", "WhatsApp")
        // The glasses not saying whether it is a group is a group.
        func told(_ json: [String: RNLink.JSONValue]) -> Bool? {
            ReplySender(RNLink.Envelope(kind: 7, json: json, data: Data("com.apple.MobileSMS\u{1f}Sam".utf8)))?.group
        }
        try expect(told([:]) == true && told(["group": .number(1)]) == true && told(["group": .number(0)]) == false, "what the glasses say")
    }

    let quick = ReplyDesk.Times(again: .milliseconds(150), start: .milliseconds(500), check: .milliseconds(300), send: .milliseconds(300), look: .milliseconds(10))
    let sam = WaitingReply(to: ReplySender(app: ReplyApp.messages.id, title: "Sam"), text: "Yes")
    func made() -> (ReplyDesk, Rings) {
        let rings = Rings()
        return (ReplyDesk(times: quick, ring: { await rings.ring() }, handing: { await rings.hand() }), rings)
    }
    func offered(_ desk: ReplyDesk) async -> Task<ReplyOutcome, Never> {
        let sending = Task { await desk.send(sam) }
        try? await Task.sleep(for: .milliseconds(40))
        return sending
    }

    await test("the shortcut takes a reply once, checks the person, sends, and only then is it told as given") {
        let (desk, rings) = made()
        try expect(await refused { _ = try await desk.take() }, "nothing waits yet")
        let sending = await offered(desk)
        try expect(try await desk.take() == sam, "the reply")
        try expect(await refused { _ = try await desk.take() }, "a second shortcut got it too")
        try expect(await refused { try await desk.sent() }, "told as sent before it was handed on")
        try await desk.found(1)
        try expect(await rings.handed == 1, "the one waiting on the phone was not taken back")
        try await desk.sent()
        let outcome = await sending.value
        try expect(outcome == .given, "\(outcome)")
        try expect(await rings.rung == 1, "rang again")
        try expect(await refused { _ = try await desk.take() }, "it is kept")
        try expect(outcome.words(sam, waits: true) == "Given to Messages for Sam: Yes", "words")
    }

    await test("a shortcut that does not run, or runs late, sends nothing, and it is not told as sent") {
        let (desk, rings) = made()
        let outcome = await offered(desk).value
        try expect(outcome == .notSent("The shortcut did not start."), "\(outcome)")
        let (rung, handed) = await (rings.rung, rings.handed)
        try expect(rung == 2 && handed == 0, "it rings once more, no oftener")
        try expect(await refused { _ = try await desk.take() }, "a late shortcut got it")
        // It got the reply and stopped: "Send Message" was never reached, nor can it be any more.
        let second = await offered(desk)
        _ = try await desk.take()
        try expect(await second.value == .notSent("The shortcut stopped."), "stopped")
        try expect(await refused { try await desk.found(1) }, "goes on too late")
    }

    await test("two contacts of one name, or none, and nothing is sent; after Send Message silence is not known") {
        let (desk, rings) = made()
        for (count, why) in [(0, "No contact has exactly that name."), (2, "2 contacts have that name.")] {
            let sending = await offered(desk)
            _ = try await desk.take()
            try expect(await refused { try await desk.found(count) }, "\(count) went on")
            try expect(await sending.value == .notSent(why), why)
        }
        try expect(await rings.handed == 0, "handed on")
        let sending = await offered(desk)
        _ = try await desk.take()
        try await desk.found(1)
        try expect(await desk.send(sam) == .notSent("Another reply is under way."), "two at once")
        let outcome = await sending.value
        try expect(outcome == .unknown && !outcome.words(sam, waits: true).contains("Given"), "\(outcome)")
    }
}
