import CryptoKit
// Runs Lens's glasses link code against the firmware's responder (`rnlink_stdio`), which is on the
// other end of this process's stdin and stdout. Results go to stderr. See io-local/tools/test_lens_link.sh.
import Foundation

// The harness starts itself like this to be killed in the middle of saving (HostedMore.swift).
if let folder = ProcessInfo.processInfo.environment["LENS_SAVE_WITHOUT_END"] { saveWithoutEnd(folder) }

/// The responder's line protocol: one command out, replies in until a line with just ".".
actor Responder: LinkTransport {
    private let sink: AsyncStream<Data>.Continuation
    private let stream: AsyncStream<Data>
    var written: [Data] = []

    init() {
        (stream, sink) = AsyncStream.makeStream(of: Data.self)
    }

    private func hex(_ data: Data) -> String { data.map { String(format: "%02x", $0) }.joined() }
    private func unhex(_ text: String) -> Data {
        var data = Data()
        var index = text.startIndex
        while let next = text.index(index, offsetBy: 2, limitedBy: text.endIndex) {
            data.append(UInt8(text[index..<next], radix: 16) ?? 0)
            index = next
        }
        return data
    }

    @discardableResult
    func command(_ line: String) -> [String] {
        FileHandle.standardOutput.write(Data((line + "\n").utf8))
        var replies: [String] = []
        while let reply = readLine(), reply != "." {
            if reply.hasPrefix("N ") {
                sink.yield(unhex(String(reply.dropFirst(2))))
            } else {
                replies.append(reply)
            }
        }
        return replies
    }

    func pairingInfo() async throws -> Data {
        unhex(String(command("P").first?.dropFirst(2) ?? ""))
    }

    func send(_ data: Data) async throws {
        written.append(data)
        // As a phone would: at most 182 bytes to a write.
        var rest = data
        while !rest.isEmpty {
            command("W " + hex(rest.prefix(182)))
            rest = rest.dropFirst(182)
        }
    }

    nonisolated func notifications() -> AsyncStream<Data> { stream }

    /// The words on the lens: "<app> <view>", the top line, the body lines, the bottom line.
    func screen() -> [String] {
        let text = String(decoding: unhex(String(command("S").first?.dropFirst(2) ?? "")), as: UTF8.self)
        return text.components(separatedBy: "\n")
    }
}

actor FakeDesktop: GlassesBackend {
    var feed = GlanceFeed()
    var agentList: [AgentInfo] = []
    var meetings: [RecentMeeting] = []
    var down = false
    var calls: [String] = []

    func setFeed(_ feed: GlanceFeed) { self.feed = feed }
    func setAgents(_ list: [AgentInfo]) { agentList = list }
    func setMeetings(_ list: [RecentMeeting]) { meetings = list }
    func setDown(_ value: Bool) { down = value }
    func takeCalls() -> [String] {
        defer { calls = [] }
        return calls
    }

    func glance() async throws -> GlanceFeed {
        if down { throw RNLink.Failure("down") }
        return feed
    }
    func agents() async throws -> [AgentInfo] { agentList }
    func recent() async throws -> [RecentMeeting] { meetings }
    func todoDone(title: String) async throws {
        calls.append("done:\(title)")
        feed.todos?.removeAll { $0.title == title }
        feed.todoCount = feed.todos?.count
    }
    /// What each agent is waiting on, and what the desktop says instead of taking an answer.
    var asking: [String: AgentNeeds] = [:]
    var refusal: String?
    /// Moments marked on the glasses that got here.
    var marks: [(id: String, at: Date)] = []
    var marksFail = false
    var dataCards: DataCards.Wire?
    func setAsking(_ pane: String, _ needs: AgentNeeds?) { asking[pane] = needs }
    func setRefusal(_ text: String?) { refusal = text }

    func agentSummary(pane: String) async throws -> AgentSummary {
        AgentSummary(text: "Summary for \(pane): all 14 tests pass.", needs: asking[pane])
    }
    /// A stand-in: nothing here reaches a real agent.
    func agentAnswer(pane: String, choice: String, mark: String) async throws {
        if let refusal {
            calls.append("refused:\(pane):\(choice):\(mark)")
            throw RNLink.Failure(refusal)
        }
        calls.append("answer:\(pane):\(choice):\(mark)")
        asking[pane] = nil
    }
    func agentOutput(pane: String) async throws -> String {
        (1...70).map { "\(pane) line \($0)" }.joined(separator: "\n") + "\n\u{2502} a long line " + String(repeating: "word ", count: 20)
    }
    func agentPrompt(pane: String, text: String) async throws { calls.append("prompt:\(pane):\(text)") }
    /// The conversation that came with the last question, what is answered, and what is said instead of an answer.
    var turns: [AskTurn] = []
    var answer = "Two things: standup at 10 and the roadmap review at 4."
    var askFails: String?
    /// The question is taken and nothing comes of it.
    var mute = false
    func setAnswer(_ text: String, fails: String? = nil, mute: Bool = false) { (answer, askFails, self.mute) = (text, fails, mute) }
    func ask(_ question: String, after turns: [AskTurn]) async throws -> String {
        calls.append("ask:\(question)")
        self.turns = turns
        if mute { try await Task.sleep(for: .seconds(60)) }
        if let askFails { throw RNLink.Failure(askFails) }
        return answer
    }
}

extension FakeDesktop {
    func set(cards: DataCards.Wire?) { dataCards = cards }
    func cards() async -> DataCards.Wire? { dataCards }
    func setMarksFail(_ value: Bool) { marksFail = value }
    func mark(id: String, at: Date) async throws {
        if marksFail { throw RNLink.Failure("The disk is full.") }
        marks.append((id, at))
    }
}

actor FakeMicrophone: GlassesVoice {
    private var waiting: CheckedContinuation<String, any Error>?
    private var line: (@Sendable (TranslatedLine) -> Void)?
    var said = ""
    var refuses = false

    func setSaid(_ text: String) { said = text }
    func setRefuses(_ value: Bool) { refuses = value }
    var listening: Bool { waiting != nil }
    var translatingNow: Bool { line != nil }
    /// Whether all-day listening is on and the glasses' microphone open.
    var hears = false
    func setHears(_ value: Bool) { hears = value }
    func listens() -> Bool { hears }
    /// How often it was asked to listen; and the glasses' microphone does not open by itself.
    var begun = 0
    var slow = false
    func setSlow(_ value: Bool) { slow = value }
    private var told: (@Sendable (Hearing) -> Void)?

    func listen(_ told: @escaping @Sendable (Hearing) -> Void) async throws -> String {
        begun += 1
        if refuses { throw SpokenPrompt.closed(nil) }
        // As in Lens: there is one microphone.
        if line != nil || waiting != nil { throw RNLink.Failure("The microphone is taken.") }
        self.told = told
        if !slow { told(.open) }
        return try await withCheckedThrowingContinuation { waiting = $0 }
    }
    func open() { told?(.open) }
    /// Eight seconds in which nobody says anything.
    func nobody() {
        waiting?.resume(throwing: SpokenPrompt.Nobody())
        waiting = nil
    }
    /// The speaker pauses: listening ends by itself.
    func pause() { stopNow() }
    func stop() async { stopNow() }
    private func stopNow() {
        if waiting != nil { told?(.over) }
        waiting?.resume(returning: said)
        waiting = nil
    }
    func cancel() async {
        waiting?.resume(throwing: CancellationError())
        waiting = nil
    }
    func startTranslating(line: @escaping @Sendable (TranslatedLine) -> Void) async throws { self.line = line }
    func stopTranslating() async { line = nil }
    /// As Lens does: note what was asked, and tell the bridge when the pause now ends.
    var pauses: [Int] = []
    private var paused: (@Sendable (Int) -> Void)?
    func onPause(_ tell: @escaping @Sendable (Int) -> Void) { paused = tell }
    func pauseListening(minutes: Int) async {
        pauses.append(minutes)
        paused?(minutes)
    }
    func hear(_ heard: String, _ english: String) { line?(TranslatedLine(heard: heard, english: english)) }
    func show(_ next: TranslatedLine?) { if let next { line?(next) } }
}

struct Failed: Error { let message: String }

final class Flag: @unchecked Sendable {
    private let lock = NSLock()
    private var on = false
    func set() { lock.withLock { on = true } }
    var isSet: Bool { lock.withLock { on } }
}

/// What Lens wrote in the phone's log.
final class Notes: @unchecked Sendable {
    private let lock = NSLock()
    private var all: [String] = []
    var lines: [String] { lock.withLock { all } }
    func add(_ line: String) { lock.withLock { all.append(line) } }
}

final class Steps: @unchecked Sendable {
    private let lock = NSLock()
    private var steps: [FirmwareInstall.Step] = []
    func add(_ step: FirmwareInstall.Step) { lock.withLock { steps.append(step) } }
    var all: [FirmwareInstall.Step] { lock.withLock { steps } }
}

let responder = Responder()
let desktop = FakeDesktop()
let microphone = FakeMicrophone()
let phone = Data([0x02, 0x00, 0x00, 0x00, 0x00, 0x02])
let session = GlassesSession(transport: responder, phone: phone, timeout: .seconds(5))
let talk = AskTalk()
let bridge = GlassesBridge(session: session, backend: desktop, voice: microphone, noteTime: .milliseconds(400), sendAfter: nil,
                           answerSettle: .milliseconds(300), talk: talk, talkAfter: .milliseconds(700), answerTime: .seconds(3), mapPage: { mapPages.add(["left", "open", "press", "driving", "end", "go"][$0] + ($1 > 1 ? " look \($1)" : "")) },
                           findPlaces: { wanted in NearText.list(wanted, [("Shell", 640), ("Chevron Broadway and Main", 1900), ("Costco Gas", 5200)], imperial: true) })
var passed = 0

func log(_ text: String) { FileHandle.standardError.write(Data((text + "\n").utf8)) }

/// Wait until the lens shows what `wanted` accepts, or fail with what it shows instead.
@MainActor @discardableResult
func shows(_ what: String, _ wanted: ([String]) -> Bool) async throws -> [String] {
    var last: [String] = []
    for _ in 0..<150 {
        last = await responder.screen()
        if wanted(last) { return last }
        try await Task.sleep(for: .milliseconds(20))
    }
    throw Failed(message: "\(what): the lens shows \(last)")
}

@MainActor func called(_ what: String, _ expected: [String]) async throws {
    var calls: [String] = []
    for _ in 0..<150 {
        calls += await desktop.takeCalls()
        if calls == expected { return }
        try await Task.sleep(for: .milliseconds(20))
    }
    throw Failed(message: "\(what): the desktop was asked \(calls), expected \(expected)")
}

func expect(_ condition: Bool, _ what: String) throws {
    if !condition { throw Failed(message: what) }
}

@MainActor func wearer(_ inputs: String...) async {
    for input in inputs { await responder.command("I " + input) }
}

/// What the reader of the glasses' microphone gave, as it came.
final class Heard: @unchecked Sendable {
    private let lock = NSLock()
    private var blocks: [(block: GlassesAudio.Block, live: Bool, offset: Int64)] = []
    private var statuses: [GlassesAudio.Status] = []
    func note(_ block: GlassesAudio.Block, _ live: Bool, _ offset: Int64) { lock.withLock { blocks.append((block, live, offset)) } }
    func note(_ status: GlassesAudio.Status) { lock.withLock { statuses.append(status) } }
    var all: [(block: GlassesAudio.Block, live: Bool, offset: Int64)] { lock.withLock { blocks } }
    var first: GlassesAudio.Status? { lock.withLock { statuses.first } }
}

/// The furthest an install said it had got.
final class Progress: @unchecked Sendable {
    private let lock = NSLock()
    private var furthest = 0.0
    func note(_ value: Double) { lock.withLock { furthest = max(furthest, value) } }
    var last: Double { lock.withLock { furthest } }
}

@MainActor func test(_ name: String, _ body: @MainActor () async throws -> Void) async {
    do {
        try await body()
        passed += 1
        log("ok   \(name)")
    } catch let failure as Failed {
        log("FAIL \(name)\n     \(failure.message)")
        exit(1)
    } catch {
        log("FAIL \(name)\n     \(error.localizedDescription)")
        exit(1)
    }
}

let recently = ISO8601DateFormatter().string(from: Date().addingTimeInterval(-12 * 60 - 5))
await desktop.setFeed(GlanceFeed(
    nextEvent: "Roadmap review at 4:00 PM", weather: "64F Clear",
    recording: true, title: "Standup", ambient: false, started: recently,
    todos: [
        .init(title: "Send the deck", due: "Tue 3:00 PM"),
        .init(title: "Call Sam about \u{201C}the relay\u{201D} \u{2014} today", due: ""),
        .init(title: "Book flights", due: nil),
    ],
    todoCount: 3, meetingsToday: 1, heard: "so the plan is"
))
await desktop.setAgents([
    AgentInfo(pane: "w1:p1", status: "blocked", title: "relay", folder: "relay", agent: "claude"),
    AgentInfo(pane: "w1:p2", status: "working", title: "", folder: "firmware", agent: "claude"),
])
await desktop.setMeetings([
    RecentMeeting(title: "Roadmap", when: "Tue 3:00 PM", summary: "We agreed the plan.", actions: "Send the deck."),
])

let running = Task { try await bridge.run(battery: 80, charging: false) }

await test("signs in, sets the clock and fills the dashboard") {
    await wearer("open")
    let hour = Calendar.current.component(.hour, from: Date()) % 12
    let screen = try await shows("dashboard") { $0.count == 8 && $0[5] == "- Book flights" && $0[7].hasPrefix("Needs you") }
    try expect(screen[0] == "Dashboard Glance", "app and view: \(screen[0])")
    try expect(screen[1].hasPrefix("\(hour == 0 ? 12 : hour):") && screen[1].hasSuffix(" - REC 12m - Standup"), "top line: \(screen[1])")
    try expect(Array(screen[3...5]) == ["- Send the deck - Tue 3:00 PM", "- Call Sam about \"the relay\" - today", "- Book flights"], "to-dos: \(screen)")
    try expect(screen[6] == "Roadmap review at 4:00 PM", "next event: \(screen[6])")
    try expect(screen[7] == "Needs you: relay - 1 working", "bottom line: \(screen[7])")
}

/// How often the glasses were told whether there are agents to show.
@MainActor func toldOfAgents() async -> Int {
    await responder.written.filter { $0.range(of: Data("\"hasAgents\"".utf8)) != nil }.count
}

@MainActor func toldOfAgents(_ times: Int) async throws {
    for _ in 0..<150 {
        if await toldOfAgents() == times { return }
        try await Task.sleep(for: .milliseconds(20))
    }
    throw Failed(message: "the glasses were told \(await toldOfAgents()) times, expected \(times)")
}

/// Wait until Lens has had nothing to send for half a second.
@MainActor func quiet() async throws {
    var before = -1
    for _ in 0..<40 {
        let now = await responder.written.count
        if now == before { return }
        before = now
        try await Task.sleep(for: .milliseconds(500))
    }
    throw Failed(message: "Lens does not stop sending")
}

await test("Agents is in the glasses' menu once the relay says that it has them, and not while the menu is open") {
    let without = "Navigation,Apps,Teleprompter,Settings,Ask,Dashboard,To-dos,Live,Translate,Day"
    let with = "Navigation,Apps,Teleprompter,Settings,Ask,Dashboard,To-dos,Live,Translate,Agents,Day"
    func menu(_ row: String, _ what: String) async throws {
        try await shows(what) { $0[0].contains(" menu=\(row) on=Dashboard") }
    }
    func says(_ has: Bool?) async {
        var feed = await desktop.feed
        feed.hasAgents = has
        await desktop.setFeed(feed)
        bridge.post(.refresh)
    }
    // A relay from before this says nothing: neither does Lens, and new glasses have no Agents.
    try expect(await toldOfAgents() == 0, "told without being asked to")
    await wearer("open", "press")
    try await menu(without, "never told")

    await says(true)
    try await toldOfAgents(1)
    try await menu(without, "the open menu stays")
    await wearer("open", "press")
    try await menu(with, "the next opening")

    // The same again is not sent again, nor is nothing.
    await says(true)
    await says(nil)
    try await quiet()
    try await toldOfAgents(1)

    await says(false)
    try await toldOfAgents(2)
    try await menu(with, "the open menu stays")
    await wearer("open", "press")
    try await menu(without, "gone at the next opening")

    await says(true)
    try await toldOfAgents(3)
    // Opened afresh, the dashboard asks for everything again, but not for this: the glasses save it.
    await wearer("open")
    try await quiet()
    try await toldOfAgents(3)
}

await test("a to-do pressed on the glasses is marked done on the desktop by its real title") {
    await wearer("todos", "down", "press")
    try await called("done", ["done:Call Sam about \u{201C}the relay\u{201D} \u{2014} today"])
    let screen = try await shows("two left") { $0[1] == "TO-DOS - 2" && $0.contains("> Book flights") }
    try expect(screen[2] == "  Send the deck - Tue 3:00 PM", "rows: \(screen)")
    // The list is whole again, so the next press works straight away.
    try await shows("fresh list") { _ in true }
    await wearer("press")
    try await called("second", ["done:Book flights"])
    try await shows("one left") { $0[1] == "TO-DOS - 1" && $0[2] == "> Send the deck - Tue 3:00 PM" }
}

await test("a meeting shows its summary and its action items") {
    // The day opens on what is still to come; the meetings written up are a turn further.
    await wearer("day", "down")
    let screen = try await shows("meeting") { $0[0] == "Dashboard Meetings" && $0.count >= 4 }
    try expect(Array(screen[1...3]) == ["MEETING 1/1 - Tue 3:00 PM", "Roadmap", "We agreed the plan."], "\(screen)")
    await wearer("press")
    try await shows("actions") { $0[3] == "Send the deck." }
}

await test("an agent can be opened and answered with one press") {
    await wearer("agents")
    try await shows("agents") { Array($0[1...3]) == ["AGENTS - 2", "> relay - needs you", "  firmware - working"] }
    await wearer("down", "press")
    try await shows("summary") { $0[1] == "firmware - working" && $0[2] == "Summary for w1:p2: all 14 tests pass." }
    await wearer("down", "down", "press")
    try await called("quick reply", ["prompt:w1:p2:Continue"])
    try await shows("sent") { $0.last == "Sent: Continue" || $0.last == "Sent to firmware." }
}

await test("agents on two servers have a tab each, and the crown goes from one to the other") {
    let before = await desktop.agentList
    await desktop.setAgents(before + [AgentInfo(pane: "orca:lab:term_1", status: "idle", title: "lab: site", folder: "site", agent: "claude", server: "lab")])
    await wearer("open", "agents")
    try await shows("who waits, in the first tab") { $0[1] == "AGENTS - 3" && $0[2] == "[Other 2!]  lab 1" && $0[3] == "> relay - needs you" }
    await wearer("down", "down")
    try await shows("the second tab") { $0[2] == "Other 2!  [lab 1]" && $0[3] == "> site - idle" }
    await wearer("press")
    try await shows("its page") { $0[1] == "lab: site - idle" && $0[2] == "Summary for orca:lab:term_1: all 14 tests pass." }
    await desktop.setAgents(before)
    // As the tests after this one expect it: on the second agent, with Continue chosen.
    await wearer("open", "agents")
    try await shows("no tabs again") { $0[1] == "AGENTS - 2" && $0[2] == "> relay - needs you" }
    await wearer("down", "press", "down", "down")
}

await test("an agent's window can be opened and scrolled") {
    // Still on the firmware agent with Continue chosen: Output is three steps further.
    await wearer("down", "down", "down", "press")
    try await shows("the end of the window") {
        $0[1].hasSuffix("of 60") && $0[1].hasPrefix("firmware - lines 56-60") && $0.contains { $0.hasPrefix("? a long line word") }
    }
    await wearer("up")
    try await shows("scrolled up") { $0[1].hasPrefix("firmware - lines 53-57") }
    await wearer("press")
    try await shows("back at the agent") { $0[1] == "firmware - working" }
    await wearer("down", "down")
}

await test("a prompt spoken into the phone is shown on the glasses before it is sent") {
    await microphone.setSaid("Yes, go ahead \u{2014} merge it.")
    await wearer("up", "up", "press")
    try await shows("listening") { $0[1] == "SPEAK - firmware" && $0[2] == "Listening..." }
    try expect(await microphone.listening, "the phone is not listening")
    await wearer("press")
    try await shows("draft") { $0[2] == "Yes, go ahead - merge it." && $0.last == "Press: send - turn: discard" }
    try await called("nothing sent yet", [])
    await wearer("press")
    try await called("prompt", ["prompt:w1:p2:Yes, go ahead - merge it."])
    try await shows("back to the agent") { $0[1] == "firmware - working" }
}

await test("turning the crown throws a draft away and stops the phone listening") {
    await wearer("press")
    try await shows("listening") { $0[2] == "Listening..." }
    await wearer("down")
    try await shows("idle again") { $0[1] == "firmware - working" }
    try expect(!(await microphone.listening), "the phone is still listening")
    await wearer("press")
    try await shows("listening") { $0[2] == "Listening..." }
    await microphone.pause()
    try await shows("draft") { $0.last == "Press: send - turn: discard" }
    await wearer("down")
    try await shows("discarded") { $0[1] == "firmware - working" }
    try await called("nothing sent", [])
}

await test("a question is asked by voice and the answer comes back to the glasses") {
    await microphone.setSaid("What is on my calendar tomorrow?")
    // Ask is in the list a turn of the crown on the resting dashboard brings up, second.
    await wearer("more", "down", "press")
    try await shows("ask") { $0[0] == "Dashboard Ask" }
    await wearer("press")
    try await shows("listening") { $0[1] == "SPEAK - ASK" }
    await microphone.pause()
    try await shows("draft") { $0[2] == "What is on my calendar tomorrow?" }
    await wearer("press")
    try await called("ask", ["ask:What is on my calendar tomorrow?"])
    try await shows("answer") {
        $0.count >= 4 && $0[2] == "What is on my calendar tomorrow?" && $0[3] == "Two things: standup at 10 and the roadmap review at 4."
    }
}

await test("a spoken question is sent without a second press, unless the crown is turned first") {
    await bridge.setSendAfter(.milliseconds(700))
    await microphone.setSaid("And the day after?")
    await wearer("press")
    try await shows("listening") { $0[1] == "SPEAK - ASK" }
    await microphone.pause()
    try await shows("notice") { $0.contains("And the day after?") && $0.last == "Turn: discard" }
    try await called("sent by itself", ["ask:And the day after?"])
    try await shows("answer") { $0[2] == "And the day after?" && $0.contains("Two things: standup at 10 and the roadmap review at 4.") }

    await microphone.setSaid("Never mind this one.")
    await wearer("press")
    try await shows("listening") { $0[1] == "SPEAK - ASK" }
    await microphone.pause()
    try await shows("draft") { $0.contains("Never mind this one.") }
    await wearer("down")
    try await shows("cancelled") { !$0.contains("Never mind this one.") && $0.last != "Turn: discard" }
    try await Task.sleep(for: .milliseconds(1200))
    try await called("nothing sent", [])
    await bridge.setSendAfter(nil)
}

await test("when nothing can be heard the glasses say why") {
    await microphone.setRefuses(true)
    await wearer("press")
    try await shows("reason") { $0.contains("The glasses' microphone did not start. Press to try again.") }
    try await shows("not stuck listening") { $0[1] == "ASK" }
    await microphone.setRefuses(false)
}

await askPageTests()
await livePageTests()

await test("translation is switched on and off from the glasses") {
    // Out of Ask: one turn asks, the second leaves.
    await wearer("up")
    try await shows("asked first") { $0[1] == "ASK" && $0.last == "Turn again to go back" }
    await wearer("up", "down", "press")
    try await shows("translate") { $0[1] == "TRANSLATE - off" }
    await wearer("press")
    try await shows("on") { $0[1] == "TRANSLATE - listening" }
    await microphone.hear("Wo ist der Bahnhof?", "Where is the station?")
    try await shows("line") { Array($0[2...3]) == ["Where is the station?", "Wo ist der Bahnhof?"] }
    // The next sentence shows beneath while it is being said, the last translation staying to be read; then its own
    // comes above. Neither line moves.
    var page = LivePage()
    await microphone.show(page.words("Und wann", of: 2, whole: false))
    try await shows("being said") { Array($0[2...4]) == ["Where is the station?", "", "Und wann"] }
    await microphone.show(page.words("Und wann f\u{E4}hrt der Zug?", of: 2, whole: true))
    try await shows("said") { Array($0[2...4]) == ["Where is the station?", "", "Und wann f\u{E4}hrt der Zug?"] }
    let arrived = Flag()
    var last = page.finish(heard: "Und wann f\u{E4}hrt der Zug?", english: "And when does the train go?", of: 2)
    last?.onGlasses = { arrived.set() }
    await microphone.show(last)
    try await shows("translated") { Array($0[2...4]) == ["And when does the train go?", "", "Und wann f\u{E4}hrt der Zug?"] }
    try expect(arrived.isSet, "not told that the glasses have it")
    // A jolt the glasses take for a tap on the temple asks to stop too, so one ask is not enough.
    await wearer("press")
    try await Task.sleep(for: .milliseconds(300))
    try expect(await microphone.translatingNow, "a single press stopped the translation")
    await wearer("press")
    try await shows("off") { $0[1] == "TRANSLATE - off" }
    try expect(!(await microphone.translatingNow), "the phone is still translating")
}

await test("reopening the dashboard gets everything again, as after a restart of the glasses") {
    await wearer("tap")
    await responder.command("T 1000")
    await wearer("open")
    try await shows("dashboard") { $0[0] == "Dashboard Glance" && $0.contains("- Send the deck - Tue 3:00 PM") }
}

await test("a desktop that cannot be reached is reported on the glasses") {
    await desktop.setDown(true)
    bridge.post(.refresh)
    try await shows("problem") { $0.last == "Can't reach your relay." }
    await desktop.setDown(false)
    try await shows("cleared") { $0.last == "Needs you: relay - 1 working" }
}

await test("settings change only what Lens owns, and firmware and battery can be read") {
    var settings = try await session.readSettings()
    try expect(settings.count == 14, "settings length \(settings.count)")
    let before = settings
    settings[settings.startIndex + 8] = 35
    settings[settings.startIndex + 10] = 0
    // Automatic brightness off.
    settings[settings.startIndex + 13] = 1
    let after = try await session.writeSettings(settings)
    try expect(after == settings, "the glasses reported \(Array(after)) after writing \(Array(settings))")
    try expect(try await session.readSettings() == settings, "read back differs")
    for index in [2, 3, 4, 5, 6, 7, 9, 11, 12] {
        try expect(after[after.startIndex + index] == before[before.startIndex + index], "byte \(index) changed")
    }
    let status = try await session.status()
    // "iOrange" is what builds before the firmware was renamed call themselves.
    try expect(["io-local", "iOrange"].contains { status.firmware?.contains($0) == true }, "firmware: \(String(describing: status.firmware))")
    try expect(status.battery != nil, "no battery level")
}

await test("map positions become the glasses' 5 m grid, and off the map ends a line") {
    let anchor = NavMap.Place(lat: 45.5189, lon: -122.6793)   // Pioneer Courthouse Square, Portland
    let north = NavMap.Place(lat: anchor.lat + 100 / 111_320.0, lon: anchor.lon)
    let east = NavMap.Place(lat: anchor.lat, lon: anchor.lon + 100 / (111_320.0 * cos(anchor.lat * .pi / 180)))
    try expect(abs(NavMap.distance(anchor, north) - 100) < 0.01, "100 m north measures \(NavMap.distance(anchor, north))")
    try expect(abs(NavMap.bearing(anchor, east) - 90) < 0.01, "east bears \(NavMap.bearing(anchor, east))")
    try expect(NavMap.pose(north, heading: 90, anchor: anchor) == "8094007f", NavMap.pose(north, heading: 90, anchor: anchor))
    try expect(NavMap.pose(anchor, heading: 180, anchor: anchor) == "80808100", NavMap.pose(anchor, heading: 180, anchor: anchor))
    let far = NavMap.Place(lat: anchor.lat + 2000 / 111_320.0, lon: anchor.lon)
    try expect(NavMap.route([anchor, north, far, anchor], from: 0, anchor: anchor) == "80808094", "the route stops where it leaves the map")
    try expect(NavMap.route([anchor, north, east], from: 1, anchor: anchor) == "80949480", "the route starts where the wearer is")
    try expect(NavMap.road(kind: 1, metres: [[-50, 0], [50, 0], [900, 0]], centre: anchor, anchor: anchor) == "176808a80", "a road is cut at the edge")
    try expect(NavMap.road(kind: 7, metres: [[0, 0], [0, 100]], centre: north, anchor: anchor) == "3809480a8", "a road moves with its centre")
    try expect(NavMap.road(kind: 0, metres: [[900, 0], [0, 0]], centre: anchor, anchor: anchor) == nil, "one point is not a road")
    try expect(NavMap.length(204, imperial: true) == "670 ft" && NavMap.length(4383, imperial: true) == "2.7 mi", "imperial lengths")
    try expect(NavMap.length(204, imperial: false) == "200 m" && NavMap.length(4383, imperial: false) == "4.4 km", "metric lengths")
    for (words, turn) in [("Turn left onto Main St", "left"), ("At the roundabout, take the second exit", "roundabout"),
                          ("Make a U-turn", "uturn"), ("The destination is on your right", "arrive"), ("Continue onto Main St", "straight")] {
        try expect(NavMap.turn(words) == turn, "\(words) drew \(NavMap.turn(words))")
    }
}

await test("a running route reaches the glasses whole, follows the car, and is taken away when it ends") {
    let text = NavMap.text(toTurn: 204, instruction: "Turn left onto Main St", remaining: 4383, seconds: 472,
                           arrival: "10:53 PM", then: "Turn right onto Oak Ave", destination: "City Library", imperial: true)
    bridge.post(.nav(NavFrame(text: text, pose: "8090007f", route: "808080908890", roads: ["180809080", "380808090"])))
    try await shows("the driving screen") {
        $0[0].hasSuffix(" Driving roads=2 route=3 pose=Some(((128, 144), 0, 127)) | 670 ft | Turn left onto Main St | "
            + "2.7 mi - 8 min - ETA 10:53 PM | right onto Oak Ave | to City Library | left")
    }
    bridge.post(.nav(NavFrame(text: text, pose: "8091007f", route: "808080908890", roads: ["180809080"])))
    try await shows("moved on, fewer roads") { $0[0].contains("roads=1 route=3 pose=Some(((128, 145), 0, 127))") }
    // Off the route: the map stays and moves, the words say why.
    bridge.post(.nav(NavFrame(text: NavMap.offRoute("Off route. No network.", destination: "City Library"), pose: "8092007f", route: "808080908890", roads: ["180809080"])))
    try await shows("off the route") { $0[0].contains("Driving") && $0[0].contains("pose=Some(((128, 146), 0, 127))") && $0[0].contains("| Off route. No network. |") && $0[0].contains("to City Library") }
    bridge.post(.nav(.off))
    try await shows("back to the dashboard") { !$0[0].contains("Driving") }
}

await idleMapTests()
await navMoreTests()

await test("today's meetings, the rain and sunset reach the glasses in their own clock's terms") {
    // The glasses' clock is set from this machine's, as it is from the phone's. Again here: the stand-in's own
    // goes on only when it is told to, and a minute behind, the rain that begins now has not begun there.
    try await session.setClock(Date())
    let midnight = Calendar.current.startOfDay(for: Date())
    let now = Date().timeIntervalSince(midnight) / 60
    // Too close to midnight for a meeting later today: nothing to check.
    if now > 1200 { return }
    let iso = { (minutes: Double) in ISO8601DateFormatter().string(from: midnight.addingTimeInterval(minutes * 60)) }
    try expect(GlassesWire.minute(iso(991)) == 991, "\(String(describing: GlassesWire.minute(iso(991))))")
    try expect(GlassesWire.minute("2026-01-05T10:00:00.250Z") != nil, "fractional seconds are read")
    try expect(GlassesWire.agenda([.init(title: "Late\none", start: iso(1400), end: iso(1500), leaveBy: nil)]) == "1400 1439 - Late one", "past midnight")
    var feed = await desktop.feed
    let before = feed
    feed.agenda = [
        .init(title: "Roadmap review", start: iso(now + 45), end: iso(now + 105), leaveBy: iso(now + 20)),
        .init(title: "Bad", start: "never", end: iso(now + 50), leaveBy: nil),
        .init(title: "Design sync", start: iso(now + 120), end: iso(now + 150), leaveBy: nil),
    ]
    feed.rain = .init(at: iso(now), bars: "000259986300")
    feed.sunset = iso(now + 200)
    feed.place = "Portland"
    feed.recording = false
    feed.todos = [.init(title: "Send the deck", due: "Tue 3:00 PM", dueShort: "overdue 2h")]
    await desktop.setFeed(feed)
    bridge.post(.refresh)
    try await shows("the next meeting, counted down by the glasses") {
        $0[0].contains(" home=NEXT|Roadmap review|in 4") && $0[0].contains(" min - leave by ") && $0[0].contains("|Rain in 15 min|Sunset ") && $0[0].contains("|Portland|")
            && $0[0].contains("Send the deck (overdue 2h)")
    }
    feed.agenda = []
    feed.rain = nil
    await desktop.setFeed(feed)
    bridge.post(.refresh)
    try await shows("nothing today") { !$0[0].contains(" home=") }
    await desktop.setFeed(before)
    bridge.post(.refresh)
}

await test("the glasses' log is read whole, in pieces, with nothing missing or repeated") {
    let log = String(decoding: try await session.log(), as: UTF8.self)
    // 3000 lines were written and the glasses kept the last 16000 bytes; the newest 15000 are read.
    let wanted = String((0..<3000).map { String(format: "[BT] line %04d\n", $0) }.joined().suffix(15000))
    try expect(log == wanted, "\(log.count) bytes: \(log.prefix(40)) ... \(log.suffix(40))")
}

await test("the glasses say how many storage questions they take at once") {
    try expect(await session.storageWindow() == 12, "window \(await session.storageWindow())")
}

await test("what the glasses' microphone heard is read block by block, checked, kept on disk and decoded to the sound that went in") {
    // The block numbers the phone has, when they are not one run.
    var have = GlassesAudio.Have()
    for seq in [5, 0, 1, 7, 6, 2] as [UInt32] { have.insert(seq) }
    try expect(have.runs == [[0, 3], [5, 8]] && have.firstMissing(from: 0) == 3 && have.firstMissing(from: 5) == 8 && have.firstMissing(from: 4) == 4, "\(have.runs)")
    have.drop(below: 6)
    try expect(have.runs == [[6, 8]] && !have.contains(5) && have.contains(7), "\(have.runs)")
    // A frame decodes from the state it carries: sixteen steps up from nothing.
    let frame = Data([0, 0, 0, 0] + [UInt8](repeating: 0x77, count: 160))
    let ramp = GlassesAudio.IMA.decode(frame) ?? []
    try expect(ramp.count == 320 && Array(ramp.prefix(4)) == [11, 41, 104, 240] && GlassesAudio.IMA.decode(frame.dropLast()) == nil, "\(ramp.prefix(4))")

    let folder = FileManager.default.temporaryDirectory.appendingPathComponent("lens-audio-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: folder) }
    let store = GlassesAudio.Store(folder: folder)
    // Before anything is asked the glasses are not capturing, and say what they hold.
    let before = try await session.audioStatus()
    guard let quiet = GlassesAudio.Status(before) else { throw Failed(message: "the status was \(before.json)") }
    try expect(!quiet.want && !quiet.capturing && quiet.boot == 0x51A9_D1A0 && quiet.now == 160_000, "\(quiet)")
    try expect(quiet.lost == 0 && quiet.overruns == 0 && quiet.reader == 70 && quiet.encoder == 20, "\(quiet)")
    // The battery switches: nothing is said of them until the phone names them; then how they
    // stand comes back, and off is how they are left. The radio's sleep (8) stays off with it.
    try expect(quiet.power == nil && before.json["pw"] == nil, "said of the trials unasked: \(before.json)")
    let trial = GlassesAudio.Status(try await session.audioStatus(slowClock: true))
    try expect(trial?.power == 1, "the slower processor on read \(String(describing: trial?.power))")
    let ended = GlassesAudio.Status(try await session.audioStatus(slowClock: false))
    try expect(ended?.power == 0, "the slower processor off read \(String(describing: ended?.power))")

    let heard = Heard()
    let listener = GlassesAudio.Listener(
        status: { heard.note($0) },
        block: { block, live, offset in heard.note(block, live, offset) }
    )
    // The glasses encode as ADPCM, which every Lens can play.
    try expect(quiet.codec == 1, "the codec is \(String(describing: quiet.codec))")
    // Read the way a Lens from before blocks were sent unasked reads: asking for each.
    let reading = Task { try await GlassesAudio.listen(session, store: store, to: listener, push: false, rest: .milliseconds(50), wall: { 1_000_000_000_000 }) }
    let wanted = Int(quiet.head - quiet.tail)
    for _ in 0..<6000 where heard.all.count < wanted { try await Task.sleep(for: .milliseconds(100)) }
    reading.cancel()
    _ = await reading.result
    let all = heard.all
    try expect(all.count == wanted, "\(all.count) blocks came of \(wanted)")
    guard let first = heard.first else { throw Failed(message: "no status came") }
    // Asked to capture, they do; and everything they already held is older sound, not live.
    try expect(first.want && first.capturing && first.why == nil, "\(first)")
    try expect(all.allSatisfy { !$0.live && $0.offset == 1_000_000_000_000 - 160_000 }, "a block came as live, or with the wrong clock")
    try expect(all.map(\.block.seq) == Array(quiet.tail..<quiet.head), "they came as \(all.map(\.block.seq))")
    try expect(all.allSatisfy { $0.block.boot == quiet.boot && $0.block.codec == 1 && $0.block.fresh }, "a block from another start, or another codec")
    // Every block says which of its frames were loud enough to be the wearer's own speech.
    try expect(all.allSatisfy { $0.block.marked && $0.block.own(0) != nil }, "a block came without its marks")
    // Each is on the phone's disk as it came, and the phone remembers having it.
    let kept = store.waiting()
    try expect(kept.map(\.seq) == all.map(\.block.seq) && zip(kept, all).allSatisfy { store.block($0) == $1.block }, "\(kept.count) blocks on disk")
    try expect(store.memory.boot == quiet.boot && store.memory.have.firstMissing(from: quiet.head - 1) == quiet.head, "\(store.memory.have.runs)")
    // The glasses were told, and have let them go.
    let after = try await session.audioStatus(on: false)
    guard let done = GlassesAudio.Status(after) else { throw Failed(message: "the status was \(after.json)") }
    try expect(!done.want && !done.capturing && done.tail == quiet.head && done.waiting == 0 && !done.push, "\(done)")

    // The sound, laid out by the glasses' clock from the first sample they were given (at 100 s).
    let blocks = all.map(\.block)
    var line = [Int16]()
    var frames = 0
    for block in blocks {
        for stretch in GlassesAudio.decode(block) {
            guard case .sound(let at, let samples) = stretch else { continue }
            let start = (Int(at) - 100_000) * 16
            try expect(start >= line.count - 320, "block \(block.seq) starts before the one before it ended")
            if start > line.count { line.append(contentsOf: [Int16](repeating: 0, count: start - line.count)) }
            line.append(contentsOf: samples)
            frames += samples.count / 320
        }
    }
    log(String(format: "     %d blocks, %.2f s of sound kept, ending %.2f s in", blocks.count, Double(frames) * 0.02, Double(line.count) / 16000))
    if ProcessInfo.processInfo.environment["LENS_AUDIO_OUT"] != nil {
        // Another sound was put in: the next test writes what came out, for whoever asked to compare.
        return
    }
    // The stand-in's sound: a second of silence, two of a 440 Hz tone, two of silence. The gate
    // keeps frames 35 to 224: sixteen blocks of twelve frames, the last cut short at ten.
    try expect(blocks.count == 16 && frames == 190, "\(blocks.count) blocks, \(frames) frames")
    try expect(blocks.enumerated().allSatisfy { $1.t0 == 100_700 + UInt32($0) * 240 }, "they start at \(blocks.map(\.t0))")
    try expect(blocks.map(\.gap) == [true] + [Bool](repeating: false, count: 15), "gaps \(blocks.map(\.gap))")
    try expect(blocks.map(\.closedEarly) == [Bool](repeating: false, count: 15) + [true], "closed early \(blocks.map(\.closedEarly))")
    try expect(blocks.dropLast().allSatisfy { GlassesAudio.span($0) == 240 } && GlassesAudio.span(blocks[15]) == 200, "spans \(blocks.map(GlassesAudio.span))")
    let source = { (k: Int) -> Double in (16_000..<48_000).contains(k) ? Double(Int16(8000 * sin(2 * Double.pi * 440 * Double(k) / 16_000))) : 0 }
    var signal = 0.0, noise = 0.0
    for k in 16_000..<48_000 {
        let got = Double(line[k])
        signal += source(k) * source(k)
        noise += (got - source(k)) * (got - source(k))
    }
    let snr = 10 * log10(signal / max(noise, 1))
    log(String(format: "     the tone came back %.1f dB above what the codec added", snr))
    try expect(snr > 20, "the tone came back only \(snr) dB above the noise")
    try expect(line[11_200..<16_000].allSatisfy { abs($0) < 64 }, "the silence before the tone is not silent")
    // As one piece for the desktop: all sixteen, the same sound, stamped where the first began.
    guard let piece = GlassesAudio.piece(from: blocks) else { throw Failed(message: "no piece") }
    try expect(piece.blocks == 16 && piece.at == 100_700 && piece.samples == Array(line[11_200...]), "\(piece.blocks) blocks from \(piece.at), \(piece.samples.count) samples")
    let wav = GlassesAudio.wav(piece.samples)
    try expect(wav.count == 44 + piece.samples.count * 2 && wav.prefix(4) == Data("RIFF".utf8), "\(wav.count) bytes")
    // A piece stops where capture began again.
    try expect(GlassesAudio.piece(from: Array(blocks[3...]) + [blocks[0]])?.blocks == 13, "a piece ran on over a gap")
}

await test("glasses with an older build send Opus, unasked and without its filling, and the decoder built into Lens still plays it") {
    // Pieces of a pushed block go together only in order, from piece 0.
    var parts = GlassesAudio.Assembler()
    let header = { (index: UInt8, seq: UInt8) in Data([index, seq, 0, 0, 0, 40, 0]) }
    try expect(parts.take(header(1, 9) + Data(count: 20)) == nil && parts.take(header(0, 9) + Data(count: 20)) == nil, "a piece out of order began a block")
    // Forty bytes that are not a block: put together, and refused.
    try expect(parts.take(header(1, 9) + Data(count: 20)) == nil && GlassesAudio.Block(packed: Data(count: 40)) == nil, "forty zero bytes were taken for a block")

    // The decoder is libopus's own; a packet that is not the glasses' kind is refused.
    guard let opus = GlassesAudio.Opus() else { throw Failed(message: "the Opus decoder did not start") }
    try expect(opus.decode(Data([0x08, 1, 2, 3])) == nil && opus.decode(Data()) == nil, "a packet that is not CELT wideband was played")

    let folder = FileManager.default.temporaryDirectory.appendingPathComponent("lens-opus-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: folder) }
    let store = GlassesAudio.Store(folder: folder)
    // The glasses now only make ADPCM. The stand-in is told to be glasses with an older build,
    // which could be asked for Opus: it makes its sound again, as Opus, under another start's number.
    await responder.command("O 1")
    let asked = try await session.audioStatus()
    guard let quiet = GlassesAudio.Status(asked) else { throw Failed(message: "the status was \(asked.json)") }
    try expect(quiet.codec == 2 && quiet.boot == 0x51A9_D1A1 && quiet.head > quiet.tail, "\(quiet)")
    let heard = Heard()
    let listener = GlassesAudio.Listener(block: { block, live, offset in heard.note(block, live, offset) })
    let reading = Task { try await GlassesAudio.listen(session, store: store, to: listener, rest: .milliseconds(50), wall: { 1_000_000_000_000 }) }
    let wanted = Int(quiet.head - quiet.tail)
    for _ in 0..<6000 where heard.all.count < wanted { try await Task.sleep(for: .milliseconds(100)) }
    // Told what the phone has (within a second of the last piece), the glasses let it go.
    var sent: GlassesAudio.Status?
    for _ in 0..<50 {
        sent = GlassesAudio.Status(try await session.audioStatus())
        if sent?.waiting == 0 { break }
        try await Task.sleep(for: .milliseconds(100))
    }
    reading.cancel()
    _ = await reading.result
    try expect(sent?.push == true && sent?.waiting == 0 && sent?.tail == quiet.head, "\(String(describing: sent))")
    try expect(store.waiting().map(\.seq) == Array(quiet.tail..<quiet.head), "on disk: \(store.waiting().map(\.seq))")
    // Asked to stop sending unasked, they stop.
    let stopped = GlassesAudio.Status(try await session.audioStatus(on: false, push: false))
    try expect(stopped?.push == false, "\(String(describing: stopped))")
    let blocks = heard.all.map(\.block)
    try expect(blocks.count == wanted && blocks.allSatisfy { $0.codec == 2 && $0.boot == quiet.boot }, "\(blocks.count) blocks of \(wanted), codecs \(Set(blocks.map(\.codec)))")

    // In order through one decoder, laid out by the glasses' clock.
    var decoder = GlassesAudio.Decoder()
    var line = [Int16]()
    var frames = 0
    for block in blocks {
        for stretch in decoder.decode(block) {
            guard case .sound(let at, let samples) = stretch else { throw Failed(message: "block \(block.seq) holds a frame that does not decode") }
            let start = (Int(at) - 100_000) * 16
            try expect(start >= line.count - 320, "block \(block.seq) starts before the one before it ended")
            if start > line.count { line.append(contentsOf: [Int16](repeating: 0, count: start - line.count)) }
            line.append(contentsOf: samples)
            frames += samples.count / 320
        }
    }
    let bytes = blocks.reduce(0) { $0 + $1.items.reduce(0) { total, item in if case .frame(let frame) = item { total + frame.count } else { total } } }
    log(String(format: "     %d blocks, %.2f s of sound kept in %d bytes (%.1f kbit/s)", blocks.count, Double(frames) * 0.02, bytes, Double(bytes) * 8 / (Double(frames) * 20)))
    if let out = ProcessInfo.processInfo.environment["LENS_AUDIO_OUT"] {
        // Another sound was put in: write what came out, for whoever asked to compare.
        try GlassesAudio.wav(line).write(to: URL(fileURLWithPath: out))
        return
    }
    // The same 190 frames the gate keeps of the stand-in's tone, in a third of the blocks; only
    // the first block starts the encoder afresh, and only the last was closed early.
    try expect(frames == 190 && blocks.count <= 7, "\(blocks.count) blocks, \(frames) frames")
    try expect(blocks.map(\.fresh) == [true] + [Bool](repeating: false, count: blocks.count - 1), "fresh \(blocks.map(\.fresh))")
    try expect(blocks.map(\.gap) == blocks.map(\.fresh) && blocks.map(\.closedEarly) == [Bool](repeating: false, count: blocks.count - 1) + [true], "gaps \(blocks.map(\.gap))")
    try expect(blocks[0].t0 == 100_700 && bytes * 8 < frames * 20 * 28, "starts at \(blocks[0].t0), \(bytes) bytes")
    // Opus delays the sound by a few milliseconds; set against the tone that went in, it is the tone.
    let source = { (k: Int) -> Double in (16_000..<48_000).contains(k) ? Double(Int16(8000 * sin(2 * Double.pi * 440 * Double(k) / 16_000))) : 0 }
    var best = (snr: -100.0, delay: 0)
    for delay in 0..<120 {
        var signal = 0.0, noise = 0.0
        for k in 17_000..<47_000 {
            let got = Double(line[k + delay])
            signal += source(k) * source(k)
            noise += (got - source(k)) * (got - source(k))
        }
        let snr = 10 * log10(signal / max(noise, 1))
        if snr > best.snr { best = (snr, delay) }
    }
    log(String(format: "     the tone came back %.1f dB above what the codec added, %.1f ms late", best.snr, Double(best.delay) / 16))
    try expect(best.snr > 15, "the tone came back only \(best.snr) dB above the noise")
    try expect(line[11_200..<15_600].allSatisfy { abs($0) < 64 }, "the silence before the tone is not silent")
    // A block on its own, without the ones before it, still plays (its first frames less well).
    try expect(GlassesAudio.decode(blocks[2]).allSatisfy { if case .sound = $0 { true } else { false } }, "a block alone did not decode")
    // As one piece for the desktop: every block, the same sound.
    guard let piece = GlassesAudio.piece(from: blocks) else { throw Failed(message: "no piece") }
    try expect(piece.blocks == blocks.count && piece.at == 100_700 && piece.samples == Array(line[11_200...]), "\(piece.blocks) blocks from \(piece.at), \(piece.samples.count) samples")
}

await test("the glasses say which frames were loud enough to be the wearer's own speech, and the desktop is told which of a piece that is") {
    // What the desktop is told: how many 20 ms, and a bit for each, the earliest highest.
    let unknown = GlassesAudio.ownUnknown, yes = GlassesAudio.ownYes, no = GlassesAudio.ownNo
    try expect(GlassesAudio.ownQuery([]) == nil && GlassesAudio.ownQuery([UInt8](repeating: unknown, count: 640)) == nil, "something was said of sound the glasses said nothing about")
    let told = [UInt8](repeating: yes, count: 320) + [UInt8](repeating: no, count: 640) + [UInt8](repeating: unknown, count: 320) + [UInt8](repeating: yes, count: 100)
    try expect(GlassesAudio.ownQuery(told) == "5.88", "\(String(describing: GlassesAudio.ownQuery(told)))")
    try expect(GlassesAudio.ownQuery([UInt8](repeating: no, count: 320 * 9)) == "9.000", "nine frames not the wearer's")

    let folder = FileManager.default.temporaryDirectory.appendingPathComponent("lens-marks-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: folder) }
    let store = GlassesAudio.Store(folder: folder)
    // The stand-in marks as the glasses do, by loudness. As the glasses are now, it makes its
    // sound again as ADPCM.
    await responder.command("O 0")
    let asked = try await session.audioStatus()
    guard let quiet = GlassesAudio.Status(asked) else { throw Failed(message: "the status was \(asked.json)") }
    try expect(quiet.boot == 0x51A9_D1A0 && quiet.head > quiet.tail, "\(quiet)")
    let heard = Heard()
    let listener = GlassesAudio.Listener(block: { block, live, offset in heard.note(block, live, offset) })
    let reading = Task { try await GlassesAudio.listen(session, store: store, to: listener, push: false, rest: .milliseconds(50), wall: { 1_000_000_000_000 }) }
    let wanted = Int(quiet.head - quiet.tail)
    for _ in 0..<6000 where heard.all.count < wanted { try await Task.sleep(for: .milliseconds(100)) }
    reading.cancel()
    _ = await reading.result
    let blocks = heard.all.map(\.block)
    try expect(blocks.count == wanted && blocks.allSatisfy { $0.marked && $0.codec == 1 }, "\(blocks.count) blocks of \(wanted), marked \(blocks.map(\.marked))")
    // The stand-in's tone (an RMS of 707 at the microphone) runs from one to three seconds in:
    // loud from its second frame, and for the nine frames after it that the mark hangs on.
    var decoder = GlassesAudio.Decoder()
    var frames = 0, own = 0
    for block in blocks {
        let stretches = decoder.decode(block)
        guard let marks = decoder.own, marks.count == stretches.count else { throw Failed(message: "block \(block.seq) decoded without its marks") }
        for (stretch, marks) in zip(stretches, marks) {
            guard case .sound(let at, let samples) = stretch else { throw Failed(message: "block \(block.seq) holds a frame that does not decode") }
            try expect(marks.count == samples.count / 320, "\(marks.count) marks for \(samples.count) samples")
            for (n, mark) in marks.enumerated() {
                let ms = Int(at) + 20 * n - 100_000
                try expect(mark == (1020..<3180).contains(ms), "the frame \(ms) ms in is marked \(mark)")
                frames += 1
                own += mark ? 1 : 0
            }
        }
    }
    try expect(frames == 190 && own == 108, "\(own) of \(frames) frames marked")
    // As one piece for the desktop: 190 frames from 0.7 s in, the loud ones from the 16th.
    guard let piece = GlassesAudio.piece(from: blocks), let query = GlassesAudio.ownQuery(piece.own) else { throw Failed(message: "no piece, or nothing to say of it") }
    let bits = query.dropFirst(4).flatMap { digit in (0..<4).map { (Int(String(digit), radix: 16) ?? 0) & (8 >> $0) != 0 } }
    try expect(query.hasPrefix("190.") && piece.own.count == piece.samples.count, "\(query.prefix(8)), \(piece.own.count) marks for \(piece.samples.count) samples")
    try expect(Array(bits.prefix(190)) == (0..<190).map { (16..<124).contains($0) }, "the piece is marked \(query)")
    _ = try await session.audioStatus(on: false)
}

await test("collecting the microphone's sound in blocks is switched and asked after") {
    try expect(try await !MicBlocks.ask(session).on, "on before it was switched on")
    try expect(try await MicBlocks.ask(session, on: true) == MicBlocks.State(on: true, reads: true, why: nil), "not switched on")
    try expect(try await MicBlocks.ask(session).words == "In use.", "not kept")
    try expect(try await !MicBlocks.ask(session, on: false).on, "still on")
    try expect(MicBlocks.state(json: Data(#"{"ok":1,"on":0,"reads":0,"why":"arrives"}"#.utf8))?.words?.contains("arrives") == true, "nothing said of why")
    try expect(MicBlocks.state(json: Data(#"{"ok":1,"on":0,"reads":0,"why":"restart"}"#.utf8))?.words == "Not until the glasses next start. \(GlassesRestart.how)", "the refusal is not said")
}

await test("with my own voice marked, the pickup's marks come beside the loudness and go to the desktop by themselves") {
    // The two kinds of mark in one string, and what the desktop is sent of it.
    let loud = GlassesAudio.mark(own: true, bone: false), both = GlassesAudio.mark(own: true, bone: true), unsaid = GlassesAudio.mark(own: true)
    let told = [UInt8](repeating: both, count: 320) + [UInt8](repeating: loud, count: 640) + [UInt8](repeating: unsaid, count: 320) + [UInt8](repeating: both, count: 100)
    try expect(GlassesAudio.ownQuery(told) == "5.f8~88", "\(String(describing: GlassesAudio.ownQuery(told)))")
    try expect(GlassesAudio.ownItems("5.f8~88").map { "\($0.name)=\($0.value ?? "")" } == ["own=5.f8", "bone=5.88"], "\(GlassesAudio.ownItems("5.f8~88"))")
    try expect(GlassesAudio.ownItems("5.f8").count == 1 && GlassesAudio.ownItems(nil).isEmpty, "something was made up")
    try expect(GlassesAudio.ownQuery([UInt8](repeating: GlassesAudio.mark(own: nil), count: 640)) == nil, "something was said of nothing")

    // Off as the glasses come; asking changes nothing, and the glasses keep what they are told.
    try expect(try await !WearerMark.ask(session).on, "on before it was switched on")
    let on = try await WearerMark.ask(session, on: true)
    try expect(on == WearerMark.State(on: true, open: true, why: nil) && on.words == nil, "\(on)")
    try expect(try await WearerMark.ask(session).on, "not kept")
    try expect(WearerMark.state(json: Data(#"{"ok":1,"on":1,"open":0,"why":"full"}"#.utf8))?.words != nil, "nothing said of why it is not used")
    // Firmware that only measures: said beside the switch that the glasses do not listen, and that it is over when it is.
    let measuring = WearerMark.state(json: Data(#"{"ok":1,"on":1,"open":1,"mea":1,"l":7,"p":16,"n":0,"of":50,"only":1}"#.utf8))
    try expect(measuring?.only == true && measuring?.about.contains("NOT listening") == true && measuring?.words == nil, "\(String(describing: measuring))")
    let over = WearerMark.state(json: Data(#"{"ok":1,"on":0,"open":0,"only":1,"why":"time"}"#.utf8))
    try expect(over?.about.contains("do not listen") == true && over?.words?.contains("listen as usual") == true, "\(String(describing: over))")
    try expect(!on.only && !on.about.contains("not listen"), "\(on.about)")

    let folder = FileManager.default.temporaryDirectory.appendingPathComponent("lens-bone-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: folder) }
    let store = GlassesAudio.Store(folder: folder)
    guard let status = GlassesAudio.Status(try await session.audioStatus()) else { throw Failed(message: "no status") }
    try expect(status.boot == 0x51A9_D1A2 && status.head > status.tail, "\(status)")
    let heard = Heard()
    let listener = GlassesAudio.Listener(block: { block, live, offset in heard.note(block, live, offset) })
    let reading = Task { try await GlassesAudio.listen(session, store: store, to: listener, push: false, rest: .milliseconds(50), wall: { 1_000_000_000_000 }) }
    let wanted = Int(status.head - status.tail)
    for _ in 0..<6000 where heard.all.count < wanted { try await Task.sleep(for: .milliseconds(100)) }
    reading.cancel()
    _ = await reading.result
    let blocks = heard.all.map(\.block)
    try expect(blocks.count == wanted && blocks.allSatisfy { $0.bone(0) != nil }, "\(blocks.count) blocks of \(wanted)")
    // The tone is loud from one to three seconds in; the pickup has the wearer in its first second.
    guard let piece = GlassesAudio.piece(from: blocks) else { throw Failed(message: "no piece") }
    let bits = GlassesAudio.ownItems(GlassesAudio.ownQuery(piece.own)).map { item in
        (item.value ?? "").drop { $0 != "." }.dropFirst().flatMap { digit in (0..<4).map { (Int(String(digit), radix: 16) ?? 0) & (8 >> $0) != 0 } }.prefix(190)
    }
    try expect(bits.count == 2, "\(bits.count) kinds of mark")
    try expect(Array(bits[0]) == (0..<190).map { (16..<124).contains($0) }, "the loudness marks are not as without the pickup")
    try expect(Array(bits[1]) == (0..<190).map { (15..<65).contains($0) }, "the pickup's marks are \(bits[1].map { $0 ? 1 : 0 })")
    _ = try await session.audioStatus(on: false)

    try expect(try await !WearerMark.ask(session, on: false).on, "still on")
    guard let again = GlassesAudio.Status(try await session.audioStatus()) else { throw Failed(message: "no status") }
    try expect(again.boot == 0x51A9_D1A0, "\(again)")
}

await test("a new build is sent in pieces, checked whole by the glasses, and they then call themselves by it") {
    var payload = Data((0..<5003).map { UInt8(truncatingIfNeeded: $0 &* 31 &+ 7) })
    let hash = { (data: Data) in SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined() }
    // One that does not match its hash is taken in but never accepted.
    do {
        try await session.install(payload, crc32: 1, sha256: hash(Data([1, 2, 3])), progress: { _ in })
        try expect(false, "a build that does not match its hash was accepted")
    } catch let refused as RNLink.Failure {
        try expect(refused.message.contains("did not arrive whole"), refused.message)
    }
    try expect(try await session.status().firmware == "io-local 0.1.0", "the glasses still run what they ran")
    payload.append(0x55)
    let seen = Progress()
    try await session.install(payload, crc32: 1, sha256: hash(payload)) { seen.note($0) }
    try expect(seen.last == 1, "progress ended at \(seen.last)")
    try expect(try await session.status().firmware == "io-local updated", "\(String(describing: try await session.status().firmware))")
}

await test("the apps whose notifications are wanted reach the glasses, and none means off") {
    var choice = NotifyApps.Choice()
    try expect(NotifyApps.rows(choice).isEmpty, "off until switched on")
    choice.on = true
    try expect(NotifyApps.rows(choice) == ["com.apple.MobileSMS\u{1f}Messages", "com.apple.mobilephone\u{1f}Phone",
        "com.microsoft.skype.teams\u{1f}Teams", "com.microsoft.Office.Outlook\u{1f}Outlook"], "\(NotifyApps.rows(choice))")
    choice.others = true
    bridge.post(.notify(NotifyApps.rows(choice)))
    try await shows("five rows, the last for all other apps") { $0[0].contains(" notify=5 teams=Some(\"Teams\") other=Some(\"\")") }
    choice.others = false
    choice.apps.remove("com.microsoft.skype.teams")
    bridge.post(.notify(NotifyApps.rows(choice)))
    try await shows("Teams and unlisted apps are off") { $0[0].contains(" notify=3 teams=None other=None") }
    choice.on = false
    bridge.post(.notify(NotifyApps.rows(choice)))
    try await shows("off") { !$0[0].contains(" notify=") }
}

await test("the weather line keeps the mark the glasses split it at") {
    try expect(GlassesWire.weather("Rain in 8 min \u{b7} 44\u{b0}F") == "Rain in 8 min \u{b7} 44\u{b0}F", GlassesWire.weather("Rain in 8 min \u{b7} 44\u{b0}F"))
    try expect(GlassesWire.weather("64\u{b0}F Mostly\u{2014}Clear \u{b7} H 68\u{b0} L 54\u{b0}") == "64\u{b0}F Mostly-Clear \u{b7} H 68\u{b0} L 54\u{b0}", "other marks are still made plain")
    try expect(GlassesWire.weather("") == "", "nothing stays nothing")
}

await test("what is heard and the cards reach the Live page a line at a time, and the crown rewinds through them") {
    let sep = GlassesWire.separator
    try expect(GlassesWire.live(seq: 257, kind: .task, seconds: 54_000, words: "Send the deck") == "1\(sep)t\(sep)54000\(sep)Send the deck", "the line's parts")
    let long = (1...60).map { "word\($0)" }.joined(separator: " ")
    let pieces = GlassesWire.liveLines(long, kind: .heard)
    try expect(pieces.count == 4 && pieces.allSatisfy { $0.utf8.count <= GlassesWire.liveBytes } && pieces.joined(separator: " ") == long, "heard, in pieces: \(pieces)")
    // However long someone goes on without stopping, every word of it is there.
    let breath = (0..<400).map { "word\($0)" }.joined(separator: " ")
    let lines = GlassesWire.liveLines(breath, kind: .heard)
    try expect(lines.joined(separator: " ") == breath && lines.allSatisfy { $0.utf8.count <= GlassesWire.liveBytes && !$0.hasSuffix("...") }, "a long breath: \(lines.count) lines")
    // A short card is one line, as it always was. A long one goes on in further lines, broken
    // between words, and only one longer than the glasses show whole ends in "...".
    try expect(GlassesWire.liveLines("Dentist at 4", kind: .card) == ["Dentist at 4"], "a short card is one line")
    let answer = "Claude: The Columbia River is about 1,243 miles long. It starts in the Rocky Mountains of British Columbia, runs through Washington, and reaches the Pacific at Astoria."
    let parts = GlassesWire.liveLines(answer, kind: .card)
    try expect(parts.count == 2 && parts.allSatisfy { $0.utf8.count <= GlassesWire.liveBytes } && parts.joined(separator: " ") == answer, "a long card, whole in two lines: \(parts)")
    let card = GlassesWire.liveLines(long, kind: .card)
    try expect(card.count > 1 && card.allSatisfy { $0.utf8.count <= GlassesWire.liveBytes } && card.joined(separator: " ").utf8.count <= GlassesWire.cardBytes
        && card.last?.hasSuffix("...") == true, "a card too long to show whole is cut: \(card)")
    try expect(GlassesWire.liveKind(.card, line: 0) == .card && GlassesWire.liveKind(.task, line: 1) == .more && GlassesWire.liveKind(.heard, line: 3) == .heard,
               "what goes on from a card is sent as more of it")
    try expect(GlassesWire.live(seq: 7, kind: .more, seconds: 54_000, words: "and the rest") == "7\(sep)+\(sep)54000\(sep)and the rest", "more of a card, on the wire")
    try expect(GlassesWire.liveLines(" \n ", kind: .heard).isEmpty, "nothing said is no line")

    await wearer("tap")
    await responder.command("T 1000")
    await wearer("open")
    try await shows("dashboard") { $0[0] == "Dashboard Glance" }
    await wearer("live")
    try await shows("nothing yet") { $0[0] == "Dashboard Live" && $0[1] == "LIVE" && $0[2] == "Nothing heard yet." }

    // Two lines from a little while ago, as the bridge would have sent them then; one of them twice.
    let time = Calendar.current.dateComponents([.hour, .minute, .second], from: Date())
    let now = (time.hour ?? 0) * 3600 + (time.minute ?? 0) * 60 + (time.second ?? 0)
    let ago = { (seconds: Int) in (now + 86_400 - seconds) % 86_400 }
    try await session.put(.live, GlassesWire.live(seq: 200, kind: .heard, seconds: ago(40), words: "said forty seconds ago"))
    try await session.put(.live, GlassesWire.live(seq: 201, kind: .card, seconds: ago(20), words: "A card from twenty seconds ago"))
    try await session.put(.live, GlassesWire.live(seq: 201, kind: .card, seconds: ago(20), words: "A card from twenty seconds ago"))
    bridge.post(.live(kind: .heard, text: "So the plan is \u{201C}relay first\u{201D} \u{2014} agreed?"))
    bridge.post(.live(kind: .task, text: "Sam: send the deck"))
    bridge.post(.live(kind: .reminder, text: "Dentist at 4"))
    try await shows("five lines, newest last") {
        Array($0.dropFirst(2)) == ["said forty seconds ago", "* A card from twenty seconds ago", "So the plan is \"relay first\" - agreed?",
                                   "[ ] Sam: send the deck", "(!) Dentist at 4", "Turn up: rewind 15 s - press: home"]
    }
    // Every card, task and reminder comes up as a banner too, the newest in place of the one before,
    // though the display was on all along; what is heard does not. A press puts it away.
    try await shows("the newest as a banner") { $0[0].hasSuffix(" banner=Reminder|Dentist at 4") }
    await wearer("press")
    try await shows("put away by a press, the page untouched") { !$0[0].contains("banner=") && $0[1] == "LIVE" }
    await wearer("up")
    try await shows("fifteen seconds back") { $0[1] == "LIVE - REWIND -15s" && $0[$0.count - 2] == "* A card from twenty seconds ago" }
    // What comes in meanwhile is kept, and the page stays where the wearer put it.
    bridge.post(.live(kind: .heard, text: "said while looking back"))
    await wearer("up")
    try await shows("thirty seconds back") { $0[1] == "LIVE - REWIND -30s" && Array($0.dropFirst(2).dropLast()) == ["said forty seconds ago"] }
    await wearer("down", "down")
    try await shows("back to now") { $0[1] == "LIVE" && $0[$0.count - 2] == "said while looking back" }
    await wearer("up", "press")
    try await shows("a press comes back to now too") { $0[0] == "Dashboard Live" && $0[1] == "LIVE" }
    await wearer("press")
    try await shows("and then leaves, for home") { $0[0] == "Dashboard Glance" }

    // An answer: first that it is being thought about, then the answer in its place, all of it,
    // though it is longer than one line of the Live page holds.
    bridge.post(.live(kind: .card, text: "Claude: thinking..."))
    try await shows("thinking, as a banner over home") { $0[0].hasPrefix("Dashboard Glance") && $0[0].hasSuffix(" banner=Card|Claude: thinking...") }
    bridge.post(.live(kind: .card, text: answer))
    try await shows("the whole answer in its place") { $0[0].hasSuffix(" banner=Card|\(answer)") }
    // It stays longer than a short one, and then goes by itself.
    await responder.command("T 9000")
    try await shows("still up after nine seconds") { $0[0].contains("banner=Card|Claude: The Columbia") }
    await responder.command("T 8000")
    try await shows("gone after seventeen") { !$0[0].contains("banner=") }
    // On the Live page it is one card, not two.
    await wearer("live")
    try await shows("one card on the Live page") {
        let marks = $0.filter { $0.hasPrefix("* Claude: The Columbia") }.count
        return $0[0] == "Dashboard Live" && marks == 1 && $0.filter { $0.hasPrefix("* ") && !$0.contains("thinking") && !$0.contains("twenty") }.count == 1
            && $0.dropFirst(2).joined(separator: " ").contains(answer)
    }
    await wearer("press")
    try await shows("and home again") { $0[0] == "Dashboard Glance" }
}

await test("a place shared from a maps app reaches Lens with its name, address and position") {
    let apple = URL(string: "https://maps.apple.com/place?address=100%20Main%20St,%20Springfield&coordinate=44.05,-123.02&name=Corner%20Bakery&place-id=X")
    let link = SharedPlace.link(url: apple, text: "Corner Bakery")
    let place = link.flatMap(SharedPlace.init(link:))
    try expect(place?.name == "Corner Bakery" && place?.address == "100 Main St, Springfield", "\(String(describing: place))")
    try expect(place?.latitude == 44.05 && place?.longitude == -123.02, "\(String(describing: place))")

    let older = SharedPlace.read(url: URL(string: "https://maps.apple.com/?address=5%20Oak%20Ave&ll=44.1,-123.1&q=Hardware%20Store"), text: nil)
    try expect(older?.query == "Hardware Store, 5 Oak Ave" && older?.latitude == 44.1, "\(String(describing: older))")

    let google = SharedPlace.read(url: URL(string: "https://www.google.com/maps/place/Corner+Bakery/@44.05,-123.02,17z/data=x"), text: nil)
    try expect(google?.name == "Corner Bakery" && google?.longitude == -123.02, "\(String(describing: google))")

    // A short link says nothing until it is followed; words alone are searched for.
    let short = SharedPlace.read(url: URL(string: "https://maps.app.goo.gl/abc123"), text: nil)
    try expect(short?.follow != nil && short?.latitude == nil, "\(String(describing: short))")
    let words = SharedPlace.read(url: nil, text: "Corner Bakery\n100 Main St\nhttps://example.com/x")
    try expect(words?.query == "Corner Bakery, 100 Main St", "\(String(describing: words))")
    try expect(SharedPlace.read(url: URL(string: "https://example.com/"), text: nil) == nil, "a link to nowhere in particular")
    try expect(SharedPlace(link: URL(string: "lens://other?name=x")!) == nil && SharedPlace(link: URL(string: "lens://drive")!) == nil, "not a place")
}

await test("what the glasses do not take is left out for good, and the link goes on") {
    // As a field newer than the glasses' firmware would be.
    try await session.put(row: "somethingNew", index: 0, count: 1, rev: 1, "x")
    try expect(await session.refused == ["somethingNew"], "\(await session.refused)")
    try await quiet()
    let before = await responder.written.count
    try await session.put(row: "somethingNew", index: 0, count: 1, rev: 2, "y")
    try expect(await responder.written.count == before, "it was sent again")
    try await session.put(.status, "Still here")
    try await shows("the rest goes on") { $0.last == "Still here" }
    try await session.put(.status, "")
}

await test("with no relay the glasses still have their microphone mark, for as long as Lens listens") {
    var feed = await desktop.feed
    let before = feed
    // What `PhoneDay.glance` gives: nothing of a recording.
    (feed.recording, feed.ambient, feed.title, feed.started) = (nil, nil, nil, nil)
    await desktop.setFeed(feed)
    await wearer("open")
    try await shows("nothing listens") { !$0[1].contains("LISTENING") && !$0[1].contains("REC") }
    await microphone.setHears(true)
    bridge.post(.refresh)
    try await shows("listening") { $0[1].hasSuffix("LISTENING") }
    await microphone.setHears(false)
    bridge.post(.refresh)
    try await shows("not any more") { !$0[1].contains("LISTENING") }
    await desktop.setFeed(before)
    bridge.post(.fetch)
    try await shows("as before") { $0[1].contains("REC 1") }
}

await test("Hey Claude: a box that says Listening, the question over Thinking, and the answer in their place") {
    await wearer("open")
    bridge.post(.live(kind: .called, text: "Listening..."))
    try await shows("listening") { $0[0].hasSuffix(" banner=Ask|Listening...") }
    bridge.post(.live(kind: .asked, text: "how far is the moon?"))
    try await shows("asked") { $0[0].hasSuffix(" banner=Ask|how far is the moon? / Thinking...") }
    bridge.post(.live(kind: .card, text: "384,400 km."))
    try await shows("answered") { $0[0].hasSuffix(" banner=Card|384,400 km.") }
    await wearer("press")
    try await shows("put away") { !$0[0].contains("banner=") }
    // A false alarm: gone by itself. A question of any length is one line on the link.
    bridge.post(.live(kind: .called, text: "Listening..."))
    try await shows("listening") { $0[0].contains("banner=Ask|") }
    await responder.command("T 9000")
    try await shows("gone") { !$0[0].contains("banner=") }
    bridge.post(.live(kind: .asked, text: String(repeating: "how far ", count: 40)))
    try await shows("cut, and still thinking") { $0[0].contains("banner=Ask|how far") && $0[0].hasSuffix(" / Thinking...") }
    await wearer("press")
    try await shows("put away") { !$0[0].contains("banner=") }
}

await test("a relay that is away is reported once, and the top line says listening only while nothing is lost") {
    var feed = await desktop.feed
    let before = feed
    feed.ambient = true
    await desktop.setFeed(feed)
    await wearer("open")
    try await shows("listening") { $0[1].contains("LISTENING 1") }
    await desktop.setDown(true)
    bridge.post(.refresh)
    try await shows("said once") { $0.last == "Can't reach your relay." }
    try await shows("and gone") { $0.last != "Can't reach your relay." }
    let sent = await responder.written.count
    bridge.post(.refresh)
    try await Task.sleep(for: .milliseconds(300))
    try expect(await responder.written.dropFirst(sent).allSatisfy { $0.range(of: Data("reach your relay".utf8)) == nil }, "said again at the second try")
    try await shows("still listening: Lens keeps it") { $0[1].contains("LISTENING 1") }
    bridge.post(.relay(away: true, kept: false))
    try await shows("not listening: words are lost") { !$0[1].contains("LISTENING") }
    bridge.post(.relay(away: true, kept: true))
    try await shows("kept again") { $0[1].contains("LISTENING 1") }
    await desktop.setDown(false)
    await desktop.setFeed(before)
    bridge.post(.relay(away: false, kept: true))
    try await shows("back, without waiting for the next look") { $0[1].contains("REC 1") }
}

await test("the glasses are told how old things are, by when the phone knew them, after an answer and not without one") {
    let ago = { (minutes: Double) in ISO8601DateFormatter().string(from: Date().addingTimeInterval(-minutes * 60 - 5)) }
    try expect(GlassesWire.fresh(weather: 95, calendar: 3, todos: 0, agents: nil, battery: 12) == "95 3 0 - 12", "the words of it")
    var feed = await desktop.feed
    let before = feed
    feed.told = .init(weather: ago(95), calendar: ago(3))
    await desktop.setFeed(feed)
    let start = await responder.written.count
    await wearer("open")
    func told() async -> [Data] { await responder.written.dropFirst(start).filter { $0.range(of: Data("\"fresh\"".utf8)) != nil } }
    for _ in 0..<150 where await told().isEmpty { try await Task.sleep(for: .milliseconds(20)) }
    let first = await told()
    try expect(first.count == 1 && first[0].range(of: Data("95 3 0 0 0".utf8)) != nil, "told \(first.count) times")
    bridge.post(.fetch)
    try await quiet()
    try expect(await told().count == 1, "told again within minutes")
    try expect(!(await session.refused).contains("fresh"), "this firmware does not take it")
    await desktop.setFeed(before)
    await wearer("open")
}

await test("a value too long for the glasses is refused here, not sent") {
    do {
        try await session.put(.status, String(repeating: "x", count: 385))
        throw Failed(message: "sent 385 bytes")
    } catch is RNLink.Failure {}
}

await test("a pause asked for from the glasses reaches the phone, and the glasses count down what it sends back") {
    let cal = Calendar.current
    let noon = cal.date(bySettingHour: 12, minute: 0, second: 30, of: Date())!
    try expect(GlassesWire.pause(until: noon.addingTimeInterval(1800), now: noon) == "750", GlassesWire.pause(until: noon.addingTimeInterval(1800), now: noon))
    try expect(GlassesWire.pause(until: cal.date(bySettingHour: 0, minute: 10, second: 0, of: noon)!.addingTimeInterval(86_400), now: noon) == "10", "past midnight")
    try expect(GlassesWire.pause(until: nil, now: noon) == "" && GlassesWire.pause(until: noon, now: noon) == "", "no pause, or one that has run out, is empty")

    // As Lens answers: the pause it set, or when it ended one, that and a word on the glasses.
    let link = bridge
    await microphone.onPause { minutes in
        link.post(.pause(until: minutes > 0 ? Date().addingTimeInterval(Double(minutes) * 60) : nil))
        if minutes == 0 { link.post(.note("Listening again")) }
    }
    // The pause is the last of the four things in the list past the to-dos on the resting dashboard.
    await wearer("more", "down", "down", "down")
    try await shows("the list's last row") { $0[1] == "MORE" && $0.contains("> Pause 30 min") }
    try expect(await microphone.pauses.isEmpty, "turning the crown paused something")
    await wearer("press")
    // The stand-in glasses' clock was set when they signed in and only moves when told to, so it
    // can be a minute behind this machine's.
    let counting = { (header: String, minutes: Int) in (minutes - 1...minutes + 1).contains { header.hasSuffix(" - PAUSED \($0)m") } }
    try await shows("paused, by the glasses' own clock") { counting($0[1], 30) && $0.contains("> Resume listening") }
    try expect(await microphone.pauses == [30], "the phone was asked \(await microphone.pauses)")

    // The glasses restart, or their app is opened again: they are told again.
    await wearer("tap")
    await responder.command("T 1000")
    await wearer("open")
    try await shows("still paused on the dashboard") { $0[0] == "Dashboard Glance" && counting($0[1], 30) }
    // All-day listening that is paused is not called listening on the top line.
    var feed = await desktop.feed
    let before = feed
    feed.ambient = true
    await desktop.setFeed(feed)
    bridge.post(.refresh)
    try await shows("not LISTENING while paused") { !$0[1].contains("LISTENING") && !$0[1].contains("REC") && counting($0[1], 30) }

    await wearer("more", "down", "down", "down", "press")
    try await shows("listening again, and said so") { $0[1] == "MORE" && $0.contains("> Pause 30 min") && $0.last == "Listening again" }
    try expect(await microphone.pauses == [30, 0], "the phone was asked \(await microphone.pauses)")
    await desktop.setFeed(before)
    bridge.post(.refresh)
    // A pause set on the phone, or one still running when the glasses connect, comes the same way.
    bridge.post(.pause(until: Date().addingTimeInterval(600)))
    try await shows("ten minutes, set on the phone") { counting($0[1], 10) }
    bridge.post(.pause(until: nil))
    try await shows("ended on the phone") { $0[1] == "MORE" }
}

await test("timers set on the phone count down on the glasses by their own clock, ring there, and go when cancelled") {
    let sep = GlassesWire.separator
    var cal = Calendar(identifier: .gregorian)
    cal.timeZone = TimeZone(identifier: "UTC")!
    let noon = Date(timeIntervalSince1970: 1_799_971_200 + 43_230.4)
    let timer = { (after: Double, label: String) in GlassesWire.Timer(end: noon.addingTimeInterval(after - 0.4), label: label) }
    try expect(GlassesWire.timers([], now: noon, calendar: cal) == "", "none running is empty")
    let one = GlassesWire.timers([timer(600, "pasta")], now: noon, calendar: cal)
    try expect(one == "43230\(sep)43830 pasta", one)
    // The soonest three, soonest first; one that is over or a day off is left out; and whatever
    // they are called, all of it fits what the glasses take.
    let many = GlassesWire.timers([timer(7200, "the sourdough loaves"), timer(0, "over"), timer(90_000, "tomorrow"), timer(45, "soft-boiled eggs\u{1F}"),
                                   timer(300, "tea"), timer(60, "laundry in the dryer")], now: noon, calendar: cal)
    try expect(many == "43230\(sep)43275 soft-bo\(sep)43290 laundry\(sep)43530 tea", many)
    let longest = GlassesWire.timers([timer(86_399, String(repeating: "w", count: 40)), timer(86_398, String(repeating: "w", count: 40)),
                                      timer(86_397, String(repeating: "w", count: 40))], now: noon.addingTimeInterval(40_000), calendar: cal)
    try expect(longest.utf8.count <= GlassesWire.timersBytes && longest.hasPrefix("83230\(sep)43227 wwwwwww\(sep)"), "\(longest.utf8.count): \(longest)")
    try expect(GlassesWire.timers([timer(600, "a name of sixteen bytes and more")], now: noon, calendar: cal) == "43230\(sep)43830 a name of sixtee", "one long label")

    // The stand-in glasses' clock moves only when told to, so what they count is exact.
    let soon = { (after: Double, label: String) in GlassesWire.Timer(end: Date(timeIntervalSince1970: (Date().timeIntervalSince1970 + after).rounded(.down)), label: label) }
    let pasta = soon(600, "pasta")
    bridge.post(.timers([pasta]))
    try await shows("ten minutes, beside the top line") { $0[0].hasSuffix(" timer=TIMER 10:00") || $0[0].hasSuffix(" timer=TIMER 9:59") }
    await responder.command("T 2000")
    try await shows("two seconds on, by their clock alone") { $0[0].hasSuffix(" timer=TIMER 9:58") || $0[0].hasSuffix(" timer=TIMER 9:57") }
    // A second, shorter one: it is the one counted, and it rings when it runs out.
    bridge.post(.timers([pasta, soon(2, "tea")]))
    try await shows("the soonest of two") { $0[0].contains(" timer=TIMER 0:0") && $0[0].hasSuffix(" +1") }
    await responder.command("T 2500")
    try await shows("timer done, with what it was for") { $0[0].contains(" timer=TIMER 9:5") && $0[0].hasSuffix(" banner=Timer done|tea") }
    // The phone, whose timer ran out too, names only the other from now on. A press puts the banner away.
    bridge.post(.timers([pasta]))
    await wearer("press")
    try await shows("put away by a press, the menu untouched") { !$0[0].contains("banner=") && $0[0].contains(" timer=TIMER 9:5") && $0[1] == "MORE" }
    bridge.post(.timers([]))
    try await shows("cancelled on the phone") { !$0[0].contains("timer=") }
    await responder.command("T 1000")
    try await shows("and it does not ring") { !$0[0].contains("banner=") }
}

await test("what an agent is waiting on is shown as it asked it, answered with its mark, and a refusal is said") {
    let sep = GlassesWire.separator
    try expect(GlassesWire.needs(tag: 70, options: ["no", "always", "yes"], words: "Bash: rm \u{2014}rf build/\n&& make")
        == "6\(sep)yes,no\(sep)Bash: rm -rf build/ && make", "the row's parts")
    let long = GlassesWire.needs(tag: 1, options: [], words: String(repeating: "word ", count: 80))
    try expect(long.utf8.count <= 3 + GlassesWire.needsBytes && long.hasSuffix("..."), "a long one is cut: \(long.utf8.count)")

    let command = "Bash: rm -rf build/ && cargo build --release"
    await desktop.setAsking("w1:p1", AgentNeeds(text: command, options: ["yes", "no", "always"], kind: "command", mark: "abc123"))
    await wearer("agents")
    try await shows("agents") { $0[1].hasPrefix("AGENTS - 2") && $0[2] == "> relay - needs you" }
    await wearer("press")
    // Only the answers the desktop can give and the glasses know, and the selection on No.
    try await shows("what it asks") { $0[1] == "relay - Needs you:" && $0[2] == command && $0[3] == "Yes  [No]  Output" }
    _ = await desktop.takeCalls()
    // A press as it comes up answers nothing; nor does turning the crown.
    await wearer("press", "up", "down")
    await responder.command("T 1500")
    try await called("nothing sent by a press too soon or by turning", [])

    // The desktop no longer finds that on the agent's screen: it says so, nothing is sent, and it is asked again.
    await desktop.setRefusal("That is no longer what it is asking.")
    await wearer("up")
    try await shows("yes chosen") { $0[3] == "[Yes]  No  Output" }
    await wearer("press")
    try await called("the answer goes with the mark it was asked under", ["refused:w1:p1:yes:abc123"])
    try await shows("why not") { $0.last == "That is no longer what it is asking." }
    try await shows("asked again, back on No") { $0[2] == command && $0[3] == "Yes  [No]  Output" && $0.last == "Turn: choose - press: send it" }

    await desktop.setRefusal(nil)
    await responder.command("T 1500")
    await wearer("press")
    try await shows("sent") { $0[3] == "Sent: no" }
    try await called("no, with the mark", ["answer:w1:p1:no:abc123"])
    // The agent moved on: its page is as it is for one that waits on nothing.
    try await shows("answered") { $0[1] == "relay - needs you" && $0[2] == "Summary for w1:p1: all 14 tests pass." && $0[3].hasPrefix("[Speak]") }
}

// MARK: Firmware update, against a stand-in for stock firmware

/// Plays the glasses' side of a stock firmware update: sign-in, the checks, then pulling the
/// version, the file list and every file in small ranges, asking for one range twice.
actor StockGlasses: LinkTransport {
    static let address = Data([0x02, 0x00, 0x00, 0x00, 0x00, 0x01])
    private let phone: Data
    private let sink: AsyncStream<Data>.Continuation
    private let stream: AsyncStream<Data>
    private var reader = RNLink.FrameReader()
    private var sequence: UInt16 = 100
    private var wanted: [(name: String, start: Int, size: Int)] = []
    private(set) var received: [String: Data] = [:]
    private(set) var startsSeen = 0
    var battery = 80
    var refuseVersion = false

    init(phone: Data) {
        self.phone = phone
        (stream, sink) = AsyncStream.makeStream(of: Data.self)
    }

    func setBattery(_ level: Int) { battery = level }
    /// Answers to the first questions that Lens does not know.
    enum Oddity { case none, otherWords, silent }
    private var firmware = "Strix OS 1.0.8.22"
    private var piece = 1000
    private var oddity = Oddity.none
    /// The version the phone said it brings.
    private(set) var told: String?
    func set(firmware: String, piece: Int = 1000, oddity: Oddity = .none) { (self.firmware, self.piece, self.oddity) = (firmware, piece, oddity) }
    nonisolated func notifications() -> AsyncStream<Data> { stream }
    func pairingInfo() async throws -> Data { Self.address + Data(count: 14) }

    private func reply(_ business: RNLink.Business, _ payload: Data) {
        sequence &+= 1
        let frame = RNLink.frame(sequence: sequence, business: business, payload: payload)
        // In pieces, as Bluetooth delivers them.
        var rest = frame
        while !rest.isEmpty {
            sink.yield(Data(rest.prefix(180)))
            rest = rest.dropFirst(180)
        }
    }

    private func update(_ kind: Int, _ json: String?) {
        var payload = Data([0x08, 0x01, 0x10, UInt8(kind)])
        if let json {
            payload.append(0x1A)
            payload.append(RNLink.varint(json.utf8.count))
            payload.append(Data(json.utf8))
        }
        reply(.ota, payload)
    }

    private func askNext() {
        guard let next = wanted.first else { return update(9, "{}") }
        update(7, "{\"Name\":\"\(next.name)\",\"Start\":\(next.start),\"Size\":\(next.size)}")
    }

    func send(_ data: Data) async throws {
        for frame in try reader.feed(data) {
            if frame.business == RNLink.Business.pairing.rawValue {
                if frame.payload.first == 17 {
                    reply(.pairing, RNLink.tlv(17, RNLink.tlv(16, Data([1])) + RNLink.tlv(17, Self.address)))
                } else {
                    let random = Data([9, 8, 7, 6])
                    let proof = RNLink.proof(random: random, phone: phone, glasses: Self.address)
                    reply(.pairing, RNLink.tlv(25, RNLink.tlv(16, random) + RNLink.tlv(17, proof)))
                }
                continue
            }
            if frame.payload.count > 3, frame.payload[frame.payload.startIndex + 3] == 6 {
                // The file list is a JSON array, which the envelope reader does not take.
                let rows = try JSONDecoder().decode([FirmwarePackage.Row].self, from: manifestBytes(frame.payload))
                for row in rows {
                    var start = 0
                    repeat {
                        let size = min(piece, row.Size - start)
                        wanted.append((row.Name, start, size))
                        if start == piece { wanted.append((row.Name, start, size)) }
                        start += size
                    } while start < row.Size
                }
                update(8, "{\"Progress\":1}")
                askNext()
                continue
            }
            let message = try RNLink.parseEnvelope(frame.payload)
            switch message.kind {
            case 1...11 where oddity == .silent: break
            case 2 where oddity == .otherWords: update(2, "{\"Level\":80}")
            case 1: update(1, "{\"OsVersion\":\(RNLink.quoted(firmware)),\"OtaValidationState\":\"idle\",\"OtaValidationConfirmed\":true}")
            case 2: update(2, "{\"BatteryLevel\":\(battery)}")
            case 3, 11: update(message.kind, "{\"Result\":true}")
            case 4:
                startsSeen += 1
                update(4, "{\"Result\":true}")
                update(5, nil)
            case 5:
                told = message.json["OtaVersion"]?.string
                update(6, "{\"OtaVersion\":\(RNLink.quoted(message.json["OtaVersion"]?.string ?? ""))}")
            case 7:
                let asked = wanted.removeFirst()
                guard message.json["Name"]?.string == asked.name, message.json["Start"]?.int == asked.start,
                      message.data.count == asked.size else { return update(10, "{\"errcode\":8}") }
                var file = received[asked.name] ?? Data()
                if file.count == asked.start { file.append(message.data) }
                received[asked.name] = file
                askNext()
            default: break
            }
        }
    }

    /// The JSON field of an envelope, as raw bytes (the file list is an array, not an object).
    private func manifestBytes(_ payload: Data) -> Data {
        let bytes = [UInt8](payload)
        var at = 5, size = 0, shift = 0
        while true {
            let byte = bytes[at]
            at += 1
            size |= Int(byte & 127) << shift
            shift += 7
            if byte < 128 { break }
        }
        return Data(bytes[at..<(at + size)])
    }
}

func md5(_ data: Data) -> String { Insecure.MD5.hash(data: data).map { String(format: "%02x", $0) }.joined() }

let apImage = Data((0..<5300).map { UInt8(truncatingIfNeeded: $0 &* 7) })
let radioImage = Data((0..<1000).map { UInt8(truncatingIfNeeded: $0 &* 3) })
let fileList = Data("""
[{"Name":"nuttx_ap.bin","Size":5300,"Md5":"\(md5(apImage))","BurnMode":1,"BurnAddr":"0","BurnPath":""},
 {"Name":"nuttx_bth.bin","Size":1000,"Md5":"\(md5(radioImage))","BurnMode":1,"BurnAddr":"0","BurnPath":""}]
""".utf8)
let files = ["nuttx_ap.bin": apImage, "nuttx_bth.bin": radioImage]

await test("a firmware package with a damaged, missing or extra file is refused") {
    _ = try FirmwarePackage(version: "Strix OS 1.0.8.22", manifest: fileList, members: files)
    var damaged = files
    damaged["nuttx_ap.bin"]![17] ^= 1
    for bad in [damaged, ["nuttx_ap.bin": apImage], files.merging(["extra.bin": Data([1])]) { a, _ in a }] {
        do {
            _ = try FirmwarePackage(version: "Strix OS 1.0.8.22", manifest: fileList, members: bad)
            throw Failed(message: "accepted a bad package")
        } catch is RNLink.Failure {}
    }
}

await test("a request for a part of a file that does not exist is refused") {
    let package = try FirmwarePackage(version: "Strix OS 1.0.8.22", manifest: fileList, members: files)
    func ask(_ json: String) throws -> (json: Data, data: Data)? {
        var payload = Data([0x08, 0x01, 0x10, 7, 0x1A])
        payload.append(RNLink.varint(json.utf8.count))
        payload.append(Data(json.utf8))
        return try FirmwareInstall.answer(to: RNLink.parseEnvelope(payload), with: package)
    }
    try expect(try ask("{\"Name\":\"nuttx_ap.bin\",\"Start\":5000,\"Size\":300}")?.data == apImage.suffix(300), "last range")
    try expect(try ask("{\"Name\":\"nuttx_ap.bin\",\"Start\":5300,\"Size\":0}")?.data.isEmpty == true, "empty range at the end")
    for bad in ["{\"Name\":\"nuttx_ap.bin\",\"Start\":5000,\"Size\":301}", "{\"Name\":\"nuttx_ap.bin\",\"Start\":-1,\"Size\":5}",
                "{\"Name\":\"other.bin\",\"Start\":0,\"Size\":5}", "{\"Name\":\"nuttx_ap.bin\",\"Start\":0}"] {
        do {
            _ = try ask(bad)
            throw Failed(message: "answered \(bad)")
        } catch is RNLink.Failure {}
    }
}

await test("a whole firmware update is served to glasses that pull it, and they end up with every byte") {
    let glasses = StockGlasses(phone: phone)
    let link = GlassesSession(transport: glasses, phone: phone, timeout: .seconds(5))
    try await link.signIn()
    let package = try FirmwarePackage(version: "Strix OS 1.0.8.22", manifest: fileList, members: files)
    let ready = try await FirmwareInstall.check(link, packageBytes: 4000)
    try expect(ready.problems(for: package).isEmpty && !ready.custom, "ready: \(ready)")
    for name in ["io-local 261229.0958", "iOrange 0.1.0"] {
        var ours = ready
        ours.firmware = name
        try expect(ours.custom, "\(name) taken for stock")
    }
    let steps = Steps()
    try await FirmwareInstall.run(link, package: package, zipBytes: 4000) { steps.add($0) }
    try expect(await glasses.received == files, "the glasses hold different bytes")
    try expect(steps.all.last == .installing, "last step \(String(describing: steps.all.last))")
    try expect(steps.all.contains(.sending(file: "nuttx_bth.bin", sent: 6300)), "progress never reached the end")
}

await test("an update is not started on glasses with a low battery") {
    let glasses = StockGlasses(phone: phone)
    await glasses.setBattery(30)
    let link = GlassesSession(transport: glasses, phone: phone, timeout: .seconds(5))
    try await link.signIn()
    let package = try FirmwarePackage(version: "Strix OS 1.0.8.22", manifest: fileList, members: files)
    do {
        try await FirmwareInstall.run(link, package: package, zipBytes: 4000) { _ in }
        throw Failed(message: "started anyway")
    } catch is RNLink.Failure {}
    try expect(await glasses.startsSeen == 0, "the start message was sent")
}

// A backup of the glasses' storage, carried to a scratch relay on the desktop (test_lens_link.sh
// starts one and forwards it here). The stand-in answers with the firmware's own code from
// made-up chips; the script checks what landed on disk afterwards.
actor Troubles {
    var linkCalls = 0, deskCalls = 0
    var waits = 0, lines: Set<String> = [], highest = 0.0, etaSeen = false
    /// The glasses go out of reach for two tries, some way in.
    func linkDown() -> Bool {
        linkCalls += 1
        return linkCalls == 40 || linkCalls == 41
    }
    /// The desktop does not answer twice, later on.
    func deskDown() -> Bool {
        deskCalls += 1
        return deskCalls == 90 || deskCalls == 91
    }
    func saw(_ progress: GlassesBackup.Progress) {
        if progress.waiting { waits += 1 }
        lines.insert(progress.line)
        highest = max(highest, progress.fraction)
        if progress.eta != nil { etaSeen = true }
    }
}

struct FlakyDesk: BackupDesk {
    let real: HTTPBackupDesk
    let troubles: Troubles
    func next(id: String?, answers: Data) async throws -> GlassesBackup.Step {
        if await troubles.deskDown() { throw RNLink.Failure("down") }
        return try await real.next(id: id, answers: answers)
    }
}

await phoneBackupTests(session)

await test("the look at the record area: one reading question, and only a whole answer about all sixteen places counts") {
    try expect(RecordArea.ask.k == 22 && RecordArea.ask.j == #"{"d":0,"o":13893632,"n":16}"#, "asks \(RecordArea.ask.k) \(RecordArea.ask.j)")
    func answer(_ data: Data, kind: Int = 22, ok: Int = 1, at: Int = 13_893_632, n: Int = 16, sum: UInt32? = nil) -> GlassesBackup.Answer {
        GlassesBackup.Answer(kind: kind, json: Data(#"{"ok":\#(ok),"d":0,"o":\#(at),"n":\#(n),"c":\#(sum ?? HostedZip.crc32([UInt8](data)))}"#.utf8), data: data)
    }
    let blank = Data(repeating: 1, count: 16)
    var used = blank
    used[4] = 0
    guard let empty = RecordArea.seen(answer(blank)), let one = RecordArea.seen(answer(used)) else { throw Failed(message: "a good answer was not read") }
    try expect(empty.full == 0 && empty.rows.count == 16 && empty.rows.allSatisfy { $0.hasSuffix(": empty") } && empty.meaning.hasPrefix("All 16"), "\(empty)")
    try expect(one.full == 1 && one.rows[4] == "0xD44000: not empty" && one.rows[15] == "0xD4F000: empty" && one.meaning.contains("must not use"), "\(one)")
    try expect(one.line.contains("1111011111111111") && !one.line.contains("\n"), one.line)
    var odd = blank
    odd[3] = 7
    for (what, bad) in [("another kind", answer(blank, kind: 23)), ("a refusal", answer(blank, ok: 0)), ("another place", answer(blank, at: 0)), ("fewer places", answer(blank, n: 15)),
                        ("fewer bytes", answer(blank.dropLast())), ("a damaged one", answer(used, sum: HostedZip.crc32([UInt8](blank)))), ("no yes or no", answer(odd)), ("no JSON", .init(kind: 22, json: Data(), data: blank))] {
        try expect(RecordArea.seen(bad) == nil, "\(what) was taken")
    }
}

if let address = ProcessInfo.processInfo.environment["LENS_BACKUP_DESK"], let base = URL(string: address) {
    await test("a backup of the glasses' storage reaches the desktop whole, through a dropped link and a desktop that goes away") {
        let troubles = Troubles()
        let last = try await GlassesBackup.run(
            link: {
                if await troubles.linkDown() { throw RNLink.Failure("The glasses are not connected.") }
                return session
            },
            desk: FlakyDesk(real: HTTPBackupDesk(base: base), troubles: troubles),
            patience: .seconds(30), pause: .milliseconds(50)
        ) { progress in
            Task { await troubles.saw(progress) }
        }
        try expect(last.done && last.complete == true, "finished \(last.done), complete \(String(describing: last.complete)): \(last.line)")
        try expect(last.folder?.hasSuffix("/backup/020000000001") == true, "folder \(last.folder ?? "none")")
        try await Task.sleep(for: .milliseconds(100))
        try expect(await troubles.linkCalls > 100, "only \(await troubles.linkCalls) batches")
        try expect(await troubles.waits >= 4, "the waits were not shown: \(await troubles.waits)")
        try expect(await troubles.lines.contains("Copying the font"), "steps shown: \(await troubles.lines.sorted())")
        let (highest, etaSeen) = (await troubles.highest, await troubles.etaSeen)
        try expect(highest > 0.9 && etaSeen, "progress \(highest), time left shown \(etaSeen)")
        // The glasses were in use the whole time: the dashboard still answers.
        try expect(!(await responder.screen()).isEmpty, "the screen went away")
    }

    await test("the glasses' log asked for on the desktop is wanted at the next glance, read from the glasses and handed over") {
        // The app's part between these is `RelayBackend.glance` and `GlassesLink.sendLog`.
        func ask(_ path: String, _ body: Data? = nil) async throws -> Data {
            var request = URLRequest(url: base.appendingPathComponent(path))
            if let body {
                request.httpMethod = "POST"
                request.httpBody = body
                request.setValue("text/plain", forHTTPHeaderField: "Content-Type")
            }
            let (data, response) = try await URLSession.shared.data(for: request)
            let code = (response as? HTTPURLResponse)?.statusCode ?? 0
            try expect(code == 200, "\(path) answered \(code): \(String(decoding: data, as: UTF8.self))")
            return data
        }
        func wanted() async throws -> Bool { try JSONDecoder().decode(GlanceFeed.self, from: await ask("api/glance")).wantLog == true }
        try expect(!(try await wanted()), "wanted before it was asked for")
        _ = try await ask("api/glasses-log/ask", Data())
        try expect(try await wanted(), "asked for, and the glance does not say so")
        let log = try await session.log()
        let taken = try JSONDecoder().decode([String: Int].self, from: await ask("api/glasses-log", log))
        try expect(log.count == 15000 && taken["bytes"] == log.count, "read \(log.count) bytes, the desktop took \(taken)")
        try expect(!(try await wanted()), "still wanted after it came")
    }

    await test("the glasses' own answer about the record area is read, and the made-up glasses have nothing there") {
        let seen = try await RecordArea.look(session)
        try expect(seen.empty == Array(repeating: true, count: 16), seen.line)
    }

    await test("glasses that do not answer storage questions end the backup with a reason, not a wait") {
        struct Quiet: BackupDesk {
            func next(id: String?, answers: Data) async throws -> GlassesBackup.Step {
                // Kind 19 is nothing the glasses know: they say so with a different kind, which is not an answer.
                GlassesBackup.Step(id: nil, requests: [.init(k: 19, j: "{}")], phase: "report", line: "", progress: 0, eta: nil, done: false, complete: nil, folder: nil, failed: nil)
            }
        }
        do {
            _ = try await GlassesBackup.run(link: { session }, desk: Quiet(), patience: .seconds(5), pause: .milliseconds(10), answerWait: .milliseconds(300)) { _ in }
            throw Failed(message: "went on")
        } catch let failure as RNLink.Failure {
            try expect(failure.message.contains("did not answer"), failure.message)
        }
    }
} else {
    log("skip the backup tests: no scratch relay was given (LENS_BACKUP_DESK)")
}

await test("the switches come as the glasses are used: listening on, every trial off, and a value set by hand is kept") {
    let name = "lens-defaults-\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: name)!
    defer { defaults.removePersistentDomain(forName: name) }
    // Nothing stored, as on a new install.
    try expect(LensDefaults.listenAllDay.value(in: defaults) && LensDefaults.onlyWithGlasses.value(in: defaults), "listening is not on as it comes")
    try expect(LensDefaults.everyday.allSatisfy { $0.comes }, "an everyday switch comes off")
    try expect(LensDefaults.trials.count == 3 && LensDefaults.trials.allSatisfy { !$0.comes && !$0.value(in: defaults) }, "a trial comes on")
    try expect(GlassesStorage.wantsKeep(in: defaults), "sound is not kept as it comes")
    // What was switched by hand stays, off or on.
    LensDefaults.listenAllDay.set(false, in: defaults)
    LensDefaults.onlyWithGlasses.set(false, in: defaults)
    try expect(!LensDefaults.listenAllDay.value(in: defaults) && !LensDefaults.onlyWithGlasses.value(in: defaults), "an off made by hand was lost")
    LensDefaults.listenAllDay.set(true, in: defaults)
    try expect(LensDefaults.listenAllDay.value(in: defaults), "an on made by hand was lost")
    // The keys are the ones installs already have values under.
    try expect(LensDefaults.listenAllDay.key == "proactiveCards" && LensDefaults.onlyWithGlasses.key == "listenWithGlassesOnly", "a key changed")
}

await test("the radio's sleep and the stopped clock are always told off, and what an earlier Lens stored for them is forgotten") {
    let name = "lens-retired-\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: name)!
    defer { defaults.removePersistentDomain(forName: name) }
    // As a phone that had every switch on.
    for key in LensDefaults.retired + LensDefaults.trials.map(\.key) { defaults.set(true, forKey: key) }
    LensDefaults.clearRetired(in: defaults)
    try expect(["glassesRadioSleep", "glassesDeepSleepClock"].allSatisfy { defaults.object(forKey: $0) == nil }, "still stored")
    try expect(LensDefaults.trials.allSatisfy { $0.value(in: defaults) }, "a switch that stays lost its value")
    // The switches that stay all on: the two that are gone go out as off.
    let from = await responder.written.count
    let status = GlassesAudio.Status(try await session.audioStatus(slowClock: true, folded: (deeper: true, deepMinutes: LensDefaults.deepSleepMinutes, shipTest: false)))
    let sent = await responder.written.dropFirst(from).map { String(decoding: $0, as: UTF8.self) }.joined()
    try expect(sent.contains("\"slow\":1,\"rsl\":0") && sent.contains("\"dfr\":1,\"dsl\":10,\"dsd\":1") && !sent.contains("ship"), sent)
    try expect(status?.power == 1, "the glasses took up \(String(describing: status?.power))")
    _ = try await session.audioStatus(slowClock: false, folded: (deeper: false, deepMinutes: 0, shipTest: false))
}

// The stand-in runs the firmware's own one-block test and audio log on its made-up storage chip
// (present only when test_lens_link.sh gave it one).
if ProcessInfo.processInfo.environment["LENS_BACKUP_DESK"] != nil {
    await test("a dashboard or script for glasses whose storage is still the maker's: nothing is written before a yes, and Lens says what to do") {
        try expect(try await GlassesStorage.standing(session).area == false, "taken already")
        let picture = Data(base64Encoded: "REwBAAEGAwMJAAAAV2Fsa2luZwAAAAAAAAAAAAAAAAAAAAYAAihQAQ4YRgD/AP8AAAAAAA0IOAAOWBgB/wAAAAAAAAABCDgAbhSsAQAAAAAAAAEADgg4AA408AD/AAEAAAIAAAEJOACMGFQBAQACBgcAAQABKJQBjxRQAAIAAgAAAAEARwYAAAAAAABHBQAAAAAAAAwBCgAAAAAAAgFIAgEKAgEO")!
        for work in [{ try await DashboardDesk(session: session, agreed: { false }).store(picture, in: 1) },
                     { _ = try await PrompterDesk(session: session, agreed: { false }).send(PrompterWire.Ready(name: "A", text: "One two"), in: 0) }] as [() async throws -> Void] {
            do { try await work(); throw Failed(message: "stored") } catch let problem as DashboardFiles.Problem {
                try expect(problem.words == GlassesStorage.notAgreedWords, problem.words)
            }
        }
        let now = try await GlassesStorage.standing(session)
        try expect(now.area == false && !now.tested, "\(now)")
        // Asked for all the same, the glasses refuse to be taken untested.
        try expect(try await GlassesStorage.ask(session, kind: 27, json: "{\"take\":1}")["why"] != nil, "taken untested")
    }

    await test("what Lens says when the storage fails names the step, the block and the chip") {
        let bad = GlassesStorage.TestResult(passed: false, why: "program", block: 991, eraseMicros: nil, programMicros: nil, page: 7, tried: 3, chip: "C881C8").words
        try expect(bad.hasSuffix("program, block 991, page 7, 3 blocks failed, chip C881C8."), bad)
        let full = GlassesStorage.TestResult(passed: false, why: "no blank block", block: 0, eraseMicros: nil, programMicros: nil, page: 0, tried: 0, chip: "C881C8").words
        try expect(full.hasSuffix("no blank block, chip C881C8."), full)
        let soon = GlassesStorage.TestResult(passed: false, why: "too soon after starting", block: 0, eraseMicros: nil, programMicros: nil).words
        try expect(soon.contains("Try again in a minute") && !soon.contains("report"), soon)
        let other = GlassesStorage.Standing(["area": 0, "dash": 1, "not": "the storage chip is of a kind io-local does not know", "id": "EFAA21", "fault": 0x8000_0000 + 998 * 64 + 3]).words
        try expect(["kind io-local does not know", "only 1 of the 4", "program at block 998, page 3", "chip EFAA21"].allSatisfy(other.contains), other)
        try expect(GlassesStorage.Standing(["keep": 0]).words.contains("Update io-local"), "older firmware")
    }

    await test("the storage test erases, writes and reads back one block a step at a time, and passes") {
        let before = try await GlassesStorage.status(session)
        try expect(!before.tested && before.blocksHeld == 0, "before: \(before)")
        let result = try await GlassesStorage.test(session)
        try expect(result.passed, "not passed: \(result.why ?? "?") at block \(result.block)")
        try expect((467...1003).contains(result.block), "block \(result.block) is not in the store's region")
        try expect((result.eraseMicros ?? 0) > 0 && (result.programMicros ?? 0) > 0, "no timings")
        try expect(try await GlassesStorage.status(session).tested, "the pass was not kept")
        // Glasses holding nothing have nothing to forget, and say so at once.
        try await GlassesStorage.forget(session)
        try expect(try await GlassesStorage.status(session).blocksHeld == 0, "something is held")
    }

    await test("a dashboard is stored once that was agreed to, though sound was never kept on the glasses") {
        // The block that is tested is one of those it goes in.
        let result = try await GlassesStorage.test(session, agreed: true, dashboards: true)
        try expect(result.passed && (996...999).contains(result.block), "\(result)")
        try await GlassesStorage.prepare(session, agreed: true)
        let now = try await GlassesStorage.standing(session)
        try expect(now.area == true && now.not == nil, "\(now)")
        try expect(!(try await GlassesStorage.keeping(session)).keep, "sound was switched on with it")
        let desk = PrompterDesk(session: session, agreed: { false })
        let slot = try await desk.send(PrompterWire.Ready(name: "A", text: "One two"), in: 0)
        try expect(await desk.state()?.slot(slot)?.name == "A", "not there")
        try await desk.delete(slot)
        let boards = DashboardDesk(session: session, agreed: { false })
        try await boards.store(Data(base64Encoded: "REwBAAEGAwMJAAAAV2Fsa2luZwAAAAAAAAAAAAAAAAAAAAYAAihQAQ4YRgD/AP8AAAAAAA0IOAAOWBgB/wAAAAAAAAABCDgAbhSsAQAAAAAAAAEADgg4AA408AD/AAEAAAIAAAEJOACMGFQBAQACBgcAAQABKJQBjxRQAAIAAgAAAAEARwYAAAAAAABHBQAAAAAAAAwBCgAAAAAAAgFIAgEKAgEO")!, in: 1)
        try expect(await boards.state()?.slot(1)?.name == "Walking", "not there")
        try await boards.delete(1)
    }

    await test("sound the glasses kept on their storage from an earlier start reaches the phone with its time, and is then erased") {
        // Off until the phone says so; the stand-in then holds seven seconds an earlier start recorded.
        try expect(!(try await GlassesStorage.keeping(session)).keep, "kept before it was asked")
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("lens-stored-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        let store = GlassesAudio.Store(folder: folder)
        try expect(try await GlassesStorage.drain(session, store: store).blocks == 0, "something came before the switch")
        try await GlassesStorage.keep(session, on: true)
        try expect((try await GlassesStorage.keeping(session)).keep, "the switch did not stay on")
        let held = try await GlassesStorage.status(session).blocksHeld
        try expect(held >= 1, "nothing held")
        let count = try await GlassesStorage.drain(session, store: store, wall: { 1_900_000_000_000 }).blocks
        let kept = store.waiting()
        try expect(count >= 3 && kept.count == count, "\(count) came, \(kept.count) on disk")
        try expect(kept.allSatisfy { $0.boot == 0x0A11_D0E5 }, "another start's blocks")
        try expect(kept.map(\.seq) == Array(0..<UInt32(count)), "out of order: \(kept.map(\.seq))")
        // The glasses' storage says when that start's clock read 0; the sound decodes to the tone.
        try expect(GlassesStorage.offset(of: 0x0A11_D0E5, in: folder) == 1_800_000_000_000, "\(String(describing: GlassesStorage.offset(of: 0x0A11_D0E5, in: folder)))")
        let blocks = kept.compactMap { store.block($0) }
        let samples = GlassesAudio.piece(from: blocks)?.samples.count ?? 0
        try expect(samples >= 16_000, "\(samples) samples")
        // Told the phone has it, the glasses let it go: a second fetch brings nothing.
        try expect(try await GlassesStorage.drain(session, store: store) == .init(), "it came twice")
        // Switched off, nothing is left, the mark neither.
        try await GlassesStorage.keep(session, on: false)
        try expect(!(try await GlassesStorage.keeping(session)).keep, "still kept")
        try expect(try await GlassesStorage.status(session).blocksHeld == 0, "blocks still held")
    }

    await keptFetchTests(session)
    await keptAgainTests(session)

    await test("the glasses keep sound without being asked: switched on at a connection, and an off made by hand is left alone") {
        let name = "lens-keep-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: name)!
        defer { defaults.removePersistentDomain(forName: name) }
        // A new install, and glasses that never kept sound: nothing is written before a yes.
        try expect(GlassesStorage.wantsKeep(in: defaults), "a fresh install does not want sound kept")
        try expect(!(try await GlassesStorage.keeping(session)).keep, "kept before the connection")
        for _ in 0..<2 {
            let before = try await GlassesStorage.status(session)
            try expect(!GlassesStorage.mayTakeArea(in: defaults), "agreed to by itself")
            try expect(await GlassesStorage.keepByDefault(session, defaults: defaults) == .notAgreed, "the area was not asked about")
            try expect(!(try await GlassesStorage.keeping(session)).keep, "taken without a yes")
            try expect(try await GlassesStorage.status(session) == before, "the storage was touched before a yes")
            // The second time round after "Not now".
            GlassesStorage.answerArea(false, in: defaults)
            try expect(defaults.bool(forKey: GlassesStorage.areaAskedKey), "asked again after Not now")
        }
        GlassesStorage.answerArea(true, in: defaults)
        try expect(await GlassesStorage.keepByDefault(session, defaults: defaults) == .switchedOn, "not switched on")
        try expect((try await GlassesStorage.keeping(session)).keep, "the glasses do not keep sound")
        // The next connection finds it on and does nothing; nothing was noted as a choice.
        try expect(await GlassesStorage.keepByDefault(session, defaults: defaults) == .alreadyOn, "switched twice")
        try expect(defaults.object(forKey: GlassesStorage.keepChoiceKey) == nil, "a choice was noted that nobody made")
        // A phone from before the question, with glasses that keep sound: on as it was, never asked, and
        // switched on again by itself if the glasses lose it.
        let olderName = "lens-keep-older-\(UUID().uuidString)"
        let older = UserDefaults(suiteName: olderName)!
        defer { older.removePersistentDomain(forName: olderName) }
        try expect(await GlassesStorage.keepByDefault(session, defaults: older) == .alreadyOn, "an install where it is on was changed")
        try expect(GlassesStorage.mayTakeArea(in: older), "an install where it is on would be asked")
        try await GlassesStorage.keep(session, on: false)
        try expect(await GlassesStorage.keepByDefault(session, defaults: older) == .switchedOn, "an install where it was on was asked")
        // Switched off by hand in Maintenance: noted, and left alone at every connection after.
        try await GlassesStorage.keep(session, on: false)
        GlassesStorage.noteKeepChoice(false, in: defaults)
        try expect(!GlassesStorage.wantsKeep(in: defaults), "the off was not noted")
        try expect(await GlassesStorage.keepByDefault(session, defaults: defaults) == .leftOff, "an off made by hand was undone")
        try expect(!(try await GlassesStorage.keeping(session)).keep, "kept again")
        // Switched back on by hand: on at every connection again.
        GlassesStorage.noteKeepChoice(true, in: defaults)
        try expect(await GlassesStorage.keepByDefault(session, defaults: defaults) == .switchedOn, "not switched on again")
        // Left as the tests after this one expect it.
        try await GlassesStorage.keep(session, on: false)
    }
}

await test("the glasses' own settings are read, set one at a time and read back, and the glasses' own changes show") {
    let first = try await session.ownSettings()
    try expect(first.lookAround && first.fullMotion && first.crown == 1 && !first.holdToOpen && first.extraMemory && first.memory == .ready, "as they come: \(first)")
    var expected = first
    for change in [OwnSettings.Change.lookAround(false), .fullMotion(false), .crown(2), .holdToOpen(true), .crown(0), .extraMemory(false)] {
        expected = expected.with(change)
        let answer = try await session.ownSettings(change)
        let back = try await session.ownSettings()
        try expect(answer == expected && back == expected, "after \(change): \(answer), then \(back)")
    }
    // How the eyes are lined up goes with them, no further than there is room, and other changes leave it.
    try expect(first.eyes == .init(), "the eyes as they come: \(String(describing: first.eyes))")
    for eyes in [OwnSettings.Eyes(left: 3, right: -8, closer: 1), .init(left: 90, right: 0, closer: -90)] {
        expected = expected.with(.eyes(eyes))
        try expect(try await session.ownSettings(.eyes(eyes)) == expected, "\(eyes)")
    }
    try expect(expected.eyes == .init(left: 8, right: 0, closer: -8), "\(String(describing: expected.eyes))")
    try expect(try await session.ownSettings(.crown(0)) == expected, "another change moved the eyes")
    // What Lens puts back at a connection is another record, and leaves these alone.
    _ = try await session.writeSettings(try await session.readSettings())
    try expect(try await session.ownSettings() == expected, "the settings record changed them")

    // Changed on the glasses: the app menu, two steps back from the Dashboard (Settings), the third row, a press.
    await wearer("home", "press", "up", "up", "press", "down", "down", "press")
    expected.lookAround = true
    try expect(try await session.ownSettings() == expected, "not what the wearer chose: \(try await session.ownSettings())")
    for change in [OwnSettings.Change.fullMotion(true), .crown(1), .holdToOpen(false), .extraMemory(true), .eyes(.init())] { _ = try await session.ownSettings(change) }
    try expect(try await session.ownSettings() == first, "not put back")
    await wearer("home")
}

await test("a brightness chosen on the glasses is told to the phone unasked, and Auto is its end") {
    var settings = [UInt8](try await session.readSettings())
    let first = Data(settings)
    settings[4] = 240
    _ = try await session.writeSettings(Data(settings))
    let news = Task { () -> [UInt8] in
        var levels: [UInt8] = []
        for await raw in session.settingsNews {
            // Not what an earlier test changed.
            let level = [UInt8](raw)[4]
            if !levels.isEmpty || level == 255 { levels.append(level) }
            if levels.count == 3 { break }
        }
        return levels
    }
    // Settings opens on the row last chosen, the third (the test before). From there to the first, opened,
    // and two steps up: the brightest, then Auto; and one down.
    await wearer("home", "press", "up", "up", "press", "up", "up", "press", "down", "down", "up")
    // What never comes is a failure, not a wait without end.
    let limit = Task { try await Task.sleep(for: .seconds(5)); news.cancel() }
    let levels = await news.value
    limit.cancel()
    try expect(levels == [255, 210, 195], "\(levels)")
    _ = try await session.writeSettings(first)
    await wearer("press", "home")
}

await test("glasses without their own settings on the link do not answer, and Lens hides the section") {
    var shown = OwnSettingsShown()
    try expect(shown.offered(connected: false) && !shown.usable(connected: false), "not there before the first connection")
    shown.connected()
    try expect(!shown.offered(connected: true), "there before the glasses said they have them")
    do {
        // Tag 0x7E is nothing the glasses know, as 0x07 is nothing to an older firmware.
        _ = try await session.ownSettings(patience: .milliseconds(300), tag: 0x7E)
        throw Failed(message: "tag 0x7E was answered")
    } catch is RNLink.Failure {
        shown.unknown()
    }
    try expect(!shown.offered(connected: true) && !shown.offered(connected: false), "shown for an older firmware")
    // The firmware before had no eyes to line up; and what is said of them.
    try expect(OwnSettings(Data([1, 7, 1, 1, 1, 1, 0, 1, 1]))?.eyes == nil, "eyes out of nothing")
    let said = [0, 2, -3].map { OwnSettings.Eyes.words($0, less: "up", more: "down") }
    try expect(said == ["0", "2 down", "3 up"], "\(said)")
    // What the glasses say of the extra memory, in words.
    let says = { (on: UInt8, note: UInt8) in OwnSettings(Data([1, 7, 1, 1, 1, 1, 0, on, note])) }
    try expect(says(0, 1)?.memory == .off && says(0, 3)?.memory == .cutShort && says(1, 0)?.memory == .notNow && says(1, 4)?.memory == .testing, "the plain states")
    for (note, word) in [(17, "latch"), (28, "setup"), (29, "plloff"), (32, "word"), (33, "nomark")] as [(UInt8, String)] {
        try expect(says(1, note)?.memory == .notAvailable(word) && says(1, note)?.memoryWords?.contains("would not (") == false, "\(note)")
    }
    // Nothing under the switch asks for a restart, and where one would start RayNeo's firmware it says so.
    let under = { (note: UInt8) in says(1, note)?.memoryWords ?? "" }
    try expect(under(17).contains("Do not restart the glasses") && under(33).contains("A restart does not help") && under(33).contains("Maintenance"), under(33))
    for note in [28, 29, 32] as [UInt8] { try expect(under(note).contains("You do not have to do anything") && !under(note).contains("estart"), under(note)) }
    try expect(says(0, 3)?.memoryWords?.contains("They leave it off") == true, "nothing said of a check that was cut short")
    try expect(GlassesRestart.how.contains("first minute") && GlassesRestart.how.contains("RayNeo's firmware"), GlassesRestart.how)
    try expect(says(1, 99)?.memory == .notAvailable("99") && says(2, 0) == nil, "what this Lens does not know")
    // The link goes on as before, and newer firmware brings the section back.
    shown.connected()
    let told = try await session.ownSettings()
    shown.answered(told, turn: shown.turn)
    try expect(shown.usable(connected: true) && shown.values == told, "\(shown)")
    // Two quick changes: the answer to the first does not undo the second; no answer brings back what was said.
    shown.changing(.lookAround(false))
    let early = shown.turn
    shown.changing(.crown(2))
    shown.answered(told.with(.lookAround(false)), turn: early)
    try expect(shown.values == told.with(.lookAround(false)).with(.crown(2)), "\(shown)")
    shown.failed(turn: shown.turn)
    try expect(shown.values == told.with(.lookAround(false)), "\(shown)")
    // Away: still seen, not usable. Back: not usable until the glasses have said how they stand.
    try expect(shown.offered(connected: false) && !shown.usable(connected: false), "\(shown)")
    shown.connected()
    try expect(shown.offered(connected: true) && !shown.usable(connected: true), "\(shown)")
}

await test("the extra memory's one test is made, left waiting and read back; the steps that are gone are refused") {
    let said = Notes()
    let note: @Sendable (String) -> Void = { said.add($0) }
    let idle = try await ExtraMemory.ask(session)
    try expect(idle.outcome == .notMade && !idle.waiting && ExtraMemory.words(idle) == nil, "\(idle)")
    // As an older Lens may still ask.
    for old in 1...4 {
        let state = try await ExtraMemory.ask(session, "{\"step\":\(old)}")
        try expect(state.refused == "order" && state.outcome == .notMade, "step \(old): \(state)")
    }
    let released = try await ExtraMemory.ask(session, "{\"release\":1}")
    try expect(released == idle, "\(released)")
    let kept = try await ExtraMemory.test(session, off: .halfMinute, pause: .milliseconds(5), note: note)
    try expect(ExtraMemory.words(kept)?.hasPrefix("Passed: all of 1 MB") == true, "\(kept)")
    // Known before it is asked for, and after.
    try expect(said.lines.first == "extra memory: asking for the test, clock off for 30 s" && said.lines.last?.hasPrefix("extra memory: Passed") == true, "\(said.lines)")
    // A longer wait: Lens leaves it to the glasses, sees it going on, and has it read back.
    let lies = try await ExtraMemory.test(session, off: .untilAsked, pause: .milliseconds(5), note: note)
    try expect(lies.waiting && ExtraMemory.words(lies)?.contains("check it whenever") == true, "\(lies)")
    try expect(try await ExtraMemory.ask(session).waiting, "no longer there")
    let checked = try await ExtraMemory.checkNow(session, pause: .milliseconds(5), note: note)
    try expect(checked.outcome == .passed && !checked.waiting, "\(checked)")
    do {
        _ = try await ExtraMemory.checkNow(session, pause: .milliseconds(5), note: note)
        throw Failed(message: "checked with nothing there")
    } catch let failure as RNLink.Failure {
        try expect(failure.message.contains("No pattern"), failure.message)
    }
    // Answers of a firmware from before, which still has the steps.
    let lost = ExtraMemory.state(json: Data(#"{"ok":1,"run":0,"st":[2,2,2,2],"hold":1,"r5":2,"off":600,"want":600,"chg":12,"flip":15}"#.utf8))
    try expect(lost.flatMap { ExtraMemory.words($0) }?.hasPrefix("Not kept: 12 of 262144 words (15 bits) changed in 10 min") == true, "\(String(describing: lost))")
    let folded = ExtraMemory.state(json: Data(#"{"ok":1,"run":0,"st":[0,0,0,0],"hold":0,"r5":4,"w5":"folded"}"#.utf8))
    try expect(folded.flatMap { ExtraMemory.words($0) }?.contains("folded or at rest") == true, "\(String(describing: folded))")
    let bad = ExtraMemory.state(json: Data(#"{"ok":1,"r5":3,"w5":"word","at":"38123450"}"#.utf8))
    try expect(bad.flatMap { ExtraMemory.words($0) } == "Did not pass: the word at 38123450 did not read back.", "\(String(describing: bad))")
    try expect(ExtraMemory.refusal("nothold").contains("Extra memory switch"), "no word of the switch")
    try expect(ExtraMemory.state(json: Data("{\"ok\":0}".utf8)) == nil, "a refusal read as an answer")
    do {
        _ = try await ExtraMemory.ask(session, "{\"step\":5}", patience: .milliseconds(300), kind: 19)
        throw Failed(message: "kind 19 was answered")
    } catch let failure as RNLink.Failure {
        try expect(failure.message.contains("update the glasses"), failure.message)
    }
}

await test("the ship mode test cannot be begun, and says why and what brings it back") {
    try expect(!ShipMode.mayTest, "the button can be pressed")
    for word in ["displays stayed dark", "on the charger", "first try", "log"] { try expect(ShipMode.whyNot.contains(word), "no word of: \(word)") }
}

await test("the kept settings of the battery-powered chips are shown in words, and never kept anew") {
    let suite = "held-\(UUID().uuidString)", store = UserDefaults(suiteName: suite)!
    let noon = Date(timeIntervalSince1970: 1_798_000_000)
    // No record yet.
    let none = try await HeldRecord.ask(session)
    try expect(none.standing == .notYet && none.record.isEmpty && none.words.hasPrefix("Nothing is kept yet") && none.advice == nil, "\(none)")
    try expect(HeldRecord.seen(none, now: noon, defaults: store) == nil, "a date for nothing")
    // One was kept in this start: the phone notes when it saw it, once.
    let taken = try await HeldRecord.ask(session)
    try expect(taken.standing == .taken && taken.record.count == 192 && taken.words.hasPrefix("Kept in this start"), "\(taken)")
    let first = HeldRecord.seen(taken, now: noon, defaults: store)
    try expect(first?.at == noon && first?.fresh == true && first?.words.hasPrefix("Kept shortly before") == true, "\(String(describing: first))")
    let same = try await HeldRecord.ask(session)
    try expect(same.standing == .same && same.words == "0 of 85 differ." && same.advice == nil, "\(same.words)")
    try expect(HeldRecord.seen(same, now: noon + 86_400, defaults: store) == first, "the date moved")
    // Two chips differ, one does not answer.
    let other = try await HeldRecord.ask(session)
    try expect(other.words == "2 of 76 differ: the left battery's charging and protection and the voltage converter. Not compared, because it did not answer: the displays' power supply.", other.words)
    try expect(other.advice?.contains("Restart the glasses") == true && other.advice?.contains("take them off the charger") == true, other.advice ?? "no advice")
    // Another record, first seen some time after it was kept.
    let later = HeldRecord.State(standing: .same, differ: 0, compared: 85, chips: [], answered: .all, record: Data(repeating: 1, count: 192))
    let second = HeldRecord.seen(later, now: noon + 9, defaults: store)
    try expect(second?.fresh == false && second?.at == noon + 9 && second?.words.contains("first saw it") == true, "\(String(describing: second))")
    // Firmware from before says only how many; a compare not made yet; a failure; a busy store.
    let read = { (json: String, bytes: Int) in HeldRecord.state(.init(kind: HeldRecord.kind, json: Data(json.utf8), data: Data(count: bytes))) }
    try expect(read(#"{"ok":1,"v":1,"st":2,"diff":3,"asked":0}"#, 192)?.words == "3 differ.", "older firmware")
    try expect(read(#"{"ok":1,"v":1,"st":2,"diff":3,"asked":0}"#, 192)?.advice != nil, "older firmware's advice")
    try expect(read(#"{"ok":1,"v":1,"st":2,"diff":1,"of":85,"in":16,"read":31,"asked":0}"#, 192)?.advice?.contains("charger") == false, "a warning about charging for another chip")
    try expect(read(#"{"ok":1,"v":1,"st":0,"diff":0,"asked":0}"#, 192)?.words.hasPrefix("Not compared yet") == true, "not compared")
    try expect(read(#"{"ok":1,"v":1,"st":4,"diff":0,"asked":0}"#, 0)?.words.contains("could not read") == true, "failed")
    try expect(read(#"{"ok":0,"err":"busy"}"#, 0) == nil, "busy read as an answer")
    store.removePersistentDomain(forName: suite)
}

await test("the compass is set up step by step: turned in the hand, four directions, two checks, one pose shaken") {
    // Before anything: nothing going on, nothing kept.
    let idle = try await CompassSetup.ask(session, nil)
    try expect(idle.phase == .idle && idle.have == 0 && idle.map == nil && CompassSetup.resultWords(idle) == nil, "\(idle)")
    // Turned in the hand for a while (the stand-in's second passes at each asking).
    let begun = try await CompassSetup.perform(session, .tumbleStart)
    try expect(begun.phase == .tumbling, "\(begun)")
    for _ in 0..<30 { _ = try await CompassSetup.ask(session, nil) }
    let fitted = try await CompassSetup.perform(session, .tumbleEnd, settle: .milliseconds(5))
    guard let fit = fitted.fit else { throw Failed(message: "no fit: \(fitted)") }
    try expect(fitted.phase == .idle && fit.believed, "\(fitted)")
    // The stand-in's own magnetism and the strength of its field.
    try expect(abs(fit.centre[0] + 4.4) < 0.5 && abs(fit.centre[1] + 21.3) < 0.5 && abs(fit.centre[2] - 1.9) < 0.5, "\(fit)")
    try expect(abs(fit.radius - 49.2) < 0.5 && fit.rms < 0.5, "\(fit)")
    try expect(CompassSetup.fitWords(fitted).hasPrefix("Good:"), CompassSetup.fitWords(fitted))
    // North, east, south: saved one by one, no result yet.
    for pose in [CompassSetup.Step.north, .east, .south] {
        let now = try await CompassSetup.perform(session, pose, pause: .milliseconds(5))
        try expect(now.result == 1 && now.kept(pose) && CompassSetup.markWords(now) == "Saved", "\(pose): \(now)")
        try expect(CompassSetup.resultWords(now) == nil, "a result after \(pose)")
    }
    let west = try await CompassSetup.perform(session, .west, pause: .milliseconds(5))
    guard let map = west.map else { throw Failed(message: "no mapping: \(west)") }
    try expect(west.allDirections && map.believed && !map.mirrored && map.worst < 1, "\(map)")
    // The stand-in's sensors are the head's own axes: ahead is x. Its field dips 66 degrees.
    try expect(abs(map.forward[0] - 1) < 0.01 && abs(map.forward[1]) < 0.02 && abs(map.forward[2]) < 0.02, "\(map.forward)")
    try expect(abs(map.dip - 66) < 1 && map.checks == [nil, nil], "\(map)")
    try expect(CompassSetup.resultWords(west) == "Compass set up: error about 1 degrees.", CompassSetup.resultWords(west) ?? "nil")
    // Looking down is kept; the lean is shaken the first time and kept the second.
    let down = try await CompassSetup.perform(session, .down, pause: .milliseconds(5))
    try expect(down.result == 1 && down.kept(.down), "\(down)")
    let shaken = try await CompassSetup.perform(session, .tilt, pause: .milliseconds(5))
    try expect(shaken.result == 2 && !shaken.kept(.tilt) && CompassSetup.markWords(shaken) == "Hold still and try again", "\(shaken)")
    try expect((shaken.accelScatter ?? 0) > 0.04, "\(shaken)")
    let leant = try await CompassSetup.perform(session, .tilt, pause: .milliseconds(5))
    try expect(leant.result == 1 && leant.have == 63, "\(leant)")
    try expect(leant.map?.checks.allSatisfy { $0.map { abs($0) < 2 } == true } == true, "\(String(describing: leant.map))")
    // Forgotten: the poses go, the fit stays.
    let cleared = try await CompassSetup.perform(session, .clear)
    try expect(cleared.have == 0 && cleared.map == nil && cleared.fit != nil, "\(cleared)")
}

await test("east and west faced the wrong way round are named, not believed, and put right by doing the two again") {
    // The answers the glasses give when the marks are the wrong way round, read as they come.
    let four = try CompassSetup.state(
        json: Data("{\"ok\":1,\"st\":0,\"pose\":4,\"res\":1,\"have\":15,\"t\":0}".utf8),
        data: Data("{\"mount\":[0,0,0],\"map\":[0,5,660,3,1000,0,0,1,1,-2,3,-5,9999,9999],\"swap\":3}".utf8))
    try expect(four?.swap == .either && four?.map?.believed == false, "\(String(describing: four))")
    try expect(four.flatMap(CompassSetup.resultWords)?.hasPrefix("Two directions look swapped") == true, "the words for either")
    let told = try CompassSetup.state(
        json: Data("{\"ok\":1,\"st\":0,\"pose\":5,\"res\":1,\"have\":31,\"t\":0}".utf8),
        data: Data("{\"mount\":[0,0,0],\"map\":[0,5,660,3,1000,0,0,1,1,-2,3,-5,9999,9999],\"swap\":1}".utf8))
    try expect(told?.swap == .eastWest && told?.swap?.poses == [.east, .west], "\(String(describing: told))")
    try expect(told.flatMap(CompassSetup.resultWords) == "East and west look swapped. Face each direction again by the phone's Compass app and press.", "the words for east and west")
    let other = try CompassSetup.state(
        json: Data("{\"ok\":1,\"st\":0,\"pose\":5,\"res\":1,\"have\":31,\"t\":0}".utf8),
        data: Data("{\"mount\":[0,0,0],\"map\":[0,5,660,3,1000,0,0,1,1,-2,3,-5,9999,9999],\"swap\":2}".utf8))
    try expect(other.flatMap(CompassSetup.resultWords)?.hasPrefix("North and south look swapped") == true, "the words for north and south")
    // And from the stand-in itself: once its poses have been forgotten, its wearer faces west
    // when first asked for east and east when first asked for west.
    for pose in [CompassSetup.Step.north, .east, .south, .west] {
        let now = try await CompassSetup.perform(session, pose, pause: .milliseconds(5))
        try expect(now.result == 1, "\(pose): \(now)")
    }
    let swapped = try await CompassSetup.ask(session, nil)
    try expect(swapped.allDirections && swapped.map?.believed == false && swapped.map?.mirrored == true, "\(swapped)")
    try expect(swapped.swap == .either, "\(String(describing: swapped.swap))")
    // The look down settles which pair; the two done again put it right.
    let down = try await CompassSetup.perform(session, .down, pause: .milliseconds(5))
    try expect(down.swap == .eastWest, "\(String(describing: down.swap))")
    _ = try await CompassSetup.perform(session, .east, pause: .milliseconds(5))
    let right = try await CompassSetup.perform(session, .west, pause: .milliseconds(5))
    try expect(right.swap == nil && right.map?.believed == true, "\(right)")
    _ = try await CompassSetup.perform(session, .clear)
}

await test("glasses without the compass set-up do not answer, and Lens says so instead of waiting") {
    do {
        _ = try await CompassSetup.ask(session, .north, patience: .milliseconds(300), kind: 19)
        throw Failed(message: "kind 19 was answered")
    } catch let failure as RNLink.Failure {
        try expect(failure.message.contains("did not answer") && failure.message.contains("update the glasses"), failure.message)
    }
    // Glasses whose compass is not running say so, and that is passed on in plain words.
    do {
        _ = try CompassSetup.state(json: Data("{\"ok\":0,\"err\":\"none\"}".utf8), data: Data())
        throw Failed(message: "no compass read as an answer")
    } catch let failure as RNLink.Failure {
        try expect(failure.message.contains("not running"), failure.message)
    }
    try expect(try CompassSetup.state(json: Data("{\"ok\":1}".utf8), data: Data()) == nil, "half an answer read as one")
}

await test("a compass calibration Lens holds goes back to glasses that have lost theirs, and gives a heading at once") {
    // The glasses as they are after a restart that lost the set-up: an offset perhaps, no direction.
    let lost = try await CompassSetup.send(session, "{}")
    try expect(lost.kept?.forward == nil && lost.heading == nil && !lost.trueNorth && lost.declination == nil, "\(lost)")
    // The link that puts a known calibration into Lens, as the glasses' log gives the numbers.
    let owners = CompassKept(link: URL(string: "lens://compass-restore?c=-55,-225,-5&r=508&f=-360,828,-429")!)
    try expect(owners == CompassKept(centre: [-55, -225, -5], radius: 508, forward: [-360, 828, -429]) && owners?.valid == true, "\(String(describing: owners))")
    try expect(owners?.json == "{\"cx\":-55,\"cy\":-225,\"cz\":-5,\"cr\":508,\"fx\":-360,\"fy\":828,\"fz\":-429}", owners?.json ?? "nil")
    for bad in ["lens://compass-restore?c=-55,-225&r=508&f=-360,828,-429", "lens://compass-restore?c=-55,-225,-5&r=908&f=-360,828,-429",
                "lens://compass-restore?c=-55,-225,-5&r=508&f=0,0,0", "lens://compass-restore?c=-55,x,-5&r=508&f=-360,828,-429",
                "lens://drive?c=-55,-225,-5&r=508&f=-360,828,-429", "https://compass-restore?c=-55,-225,-5&r=508&f=-360,828,-429"] {
        try expect(CompassKept(link: URL(string: bad)!) == nil, "taken: \(bad)")
    }
    // A link is asked about before anything is replaced, and nonsense is refused.
    let good = "lens://compass-restore?c=-55,-225,-5&r=508&f=-360,828,-429"
    try expect(CompassLink(URL(string: good + "&e=70")!) == .calibration(owners!, error: 7), "with its error")
    try expect(CompassLink(URL(string: good)!) == .calibration(owners!, error: nil), "without one")
    for bad in ["lens://compass-restore", "lens://compass-restore?c=-9223372036854775808,0,0&r=508&f=-360,828,-429",
                "lens://compass-restore?c=99999999999999999999,0,0&r=508&f=-360,828,-429",
                "lens://compass-restore?c=-55,-225,-5&r=508&f=9223372036854775807,828,-429", good + "&e=9999", good + "&e=x"] {
        try expect(CompassLink(URL(string: bad)!) == .nonsense, "not refused: \(bad)")
    }
    try expect(CompassLink(URL(string: "lens://drive?q=Berlin")!) == nil, "a place taken for a compass")
    let words = CompassLink.question(new: owners!, error: 7, held: true, heldError: 6.2)
    try expect(words.contains("now, error about 7\u{b0} is replaced") && words.contains("centre -5.5, -22.5, -0.5, field 50.8 \u{b5}T, error about 7\u{b0}."), words)
    // The stand-in's own: its magnetism (-4.4, -21.3, 1.9), the field 49.2, the head facing along x.
    let mine = CompassKept(centre: [-44, -213, 19], radius: 492, forward: [1000, 0, 0])
    let plan = CompassSync.plan(lost, held: .init(kept: mine, declination: 13.5, trim: -2))
    try expect(plan.restoring && plan.keep == nil, "\(plan)")
    try expect(plan.send == "{\"cx\":-44,\"cy\":-213,\"cz\":19,\"cr\":492,\"fx\":1000,\"fy\":0,\"fz\":0,\"decl\":135,\"trim\":-20}", plan.send ?? "nil")
    let back = try await CompassSetup.send(session, plan.send!)
    try expect(back.kept == mine && back.keptFrom == 2, "\(back)")
    try expect(back.declination == 13.5 && back.trim == -2 && back.trueNorth, "\(back)")
    // The stand-in faces north: magnetic 0, and with the declination and the trim 11 or 12 true.
    let facing = try await CompassSetup.send(session, "{\"live\":1}")
    try expect(facing.heading.map { (11...12).contains($0) } == true && facing.trueNorth, "\(facing)")
    // In step now: nothing more to send, nothing to keep.
    try expect(CompassSync.plan(facing, held: .init(kept: mine, declination: 13.9, trim: -2)) == CompassSync.Plan(), "in step")
    // The declination has moved by more than a degree (a journey): only that goes.
    try expect(CompassSync.plan(facing, held: .init(kept: mine, declination: 11.9, trim: -2)).send == "{\"decl\":119}", "the declination")
    // A Lens with nothing of its own (reinstalled) takes the glasses' calibration and trim, and sends nothing.
    let fresh = CompassSync.plan(facing, held: .init(kept: nil, declination: nil, trim: nil))
    try expect(fresh.keep == mine && fresh.trim == -2 && fresh.send == nil && !fresh.restoring, "\(fresh)")
    // A different set-up on the glasses is the newer one: Lens keeps it and does not send its own.
    let older = CompassKept(centre: [-10, -200, 0], radius: 480, forward: [0, 1000, 0])
    let newer = CompassSync.plan(facing, held: .init(kept: older, declination: 13.5, trim: -2))
    try expect(newer.keep == mine && newer.send == nil, "\(newer)")
    // A copy put into Lens by the restore link replaces what the glasses hold, once: it is sent, and
    // once the glasses hold the same nothing more is.
    let forced = CompassSync.plan(facing, held: .init(kept: older, declination: 13.5, trim: -2, force: true))
    try expect(forced.restoring && forced.keep == nil && forced.send == "{\"cx\":-10,\"cy\":-200,\"cz\":0,\"cr\":480,\"fx\":0,\"fy\":1000,\"fz\":0}", "\(forced)")
    try expect(CompassSync.plan(facing, held: .init(kept: mine, declination: 13.5, trim: -2, force: true)) == CompassSync.Plan(), "forced when the same")
    try expect(CompassKept.error(link: URL(string: "lens://compass-restore?c=-55,-225,-5&r=508&f=-360,828,-429&e=70")!) == 7, "the error in the link")
    try expect(CompassKept.error(link: URL(string: "lens://compass-restore?c=-55,-225,-5&r=508&f=-360,828,-429")!) == nil, "no error in the link")
    // Numbers that cannot be right are refused by the glasses and change nothing.
    let refused = try await CompassSetup.send(session, "{\"decl\":900,\"trim\":400,\"cx\":-44,\"cy\":-213,\"cz\":19,\"cr\":9000}")
    try expect(refused.kept == mine && refused.declination == 13.5 && refused.trim == -2, "\(refused)")
    // Forgetting the directions (before a set-up is done again) takes the direction from what is kept too.
    let cleared = try await CompassSetup.send(session, "{\"mark\":9,\"trim\":0}")
    try expect(cleared.kept?.forward == nil && cleared.kept?.centre == mine.centre && cleared.trim == 0 && cleared.keptFrom == 3, "\(cleared)")
    // While a step of the set-up is going on, nothing is sent back over it.
    let turning = try await CompassSetup.perform(session, .tumbleStart)
    try expect(!CompassSync.plan(turning, held: .init(kept: mine, declination: nil, trim: 0)).restoring, "sent back during a set-up")
    _ = try await CompassSetup.perform(session, .tumbleEnd, settle: .milliseconds(5))
}

await test("the compass is checked against twenty straight walks, and looking aside or turning is not a walk") {
    var check = WalkCheck()
    var clock = 0.0
    // Ten seconds of walking the way `course` says with the head facing `heading`.
    func walk(_ course: Double, heading: Double, speed: Double = 1.4, wobble: Double = 1, glanceAt: Int? = nil) -> Int {
        var walks = 0
        for second in 0..<10 {
            clock += 1
            let sway = (second % 2 == 0 ? wobble : -wobble)
            let facing = second == glanceAt ? heading + 60 : heading + sway
            if check.feed(.init(time: clock, speed: speed, course: (course + sway + 360).truncatingRemainder(dividingBy: 360),
                                courseAccuracy: 12, heading: (facing + 360).truncatingRemainder(dividingBy: 360))) != nil { walks += 1 }
        }
        clock += 30
        return walks
    }
    try expect(check.words == "Not checked while walking yet." && check.correction == nil, check.words)
    try expect(walk(90, heading: 94) == 1 && check.walks == 1, "a straight walk east: \(check.walks)")
    try expect(walk(90, heading: 94, glanceAt: 5) == 0, "a glance aside counted")
    try expect(walk(90, heading: 150) == 0, "looking sideways all the way counted")
    try expect(walk(90, heading: 94, speed: 0.6) == 0, "a stroll under walking pace counted")
    try expect(walk(90, heading: 94, speed: 5) == 0, "a bicycle counted")
    try expect(walk(90, heading: 94, wobble: 9) == 0, "a winding walk counted")
    // Across north the middle is taken the short way round.
    try expect(walk(358, heading: 3) == 1 && abs(check.mean! - 4.5) < 0.6, "across north: \(check.mean!)")
    // Two walks close together in time are one.
    clock -= 30
    try expect(walk(180, heading: 184) == 0, "a second walk straight after the first counted")
    try expect(check.walks == 2 && !check.done && check.correction == nil, "\(check.walks)")
    for at in 0..<18 { _ = walk(Double(at % 8) * 45, heading: Double(at % 8) * 45 + 4 + Double(at % 3 - 1)) }
    try expect(check.done && check.walks == 20, "\(check.walks) walks")
    try expect(abs(check.mean! - 4) < 0.5 && check.spread! < 2, check.summary)
    try expect(abs(check.correction! + 4) < 0.5, "the correction is \(check.correction!)")
    try expect(check.words == "Checked while walking: off by about 4° (20 walks)", check.words)
    try expect(check.summary.hasPrefix("walks 20, mean 4.") && check.summary.contains("NE 3: 4.0 ±0.8"), check.summary)
    // The twenty are all there are: more walking changes nothing.
    try expect(walk(90, heading: 120) == 0 && check.walks == 20, "a twenty-first walk")
    // It survives being saved, and what is saved holds sums only.
    let saved = try JSONEncoder().encode(check)
    try expect(try JSONDecoder().decode(WalkCheck.self, from: saved).summary == check.summary, "saved and read back")
    try expect(Set((try JSONSerialization.jsonObject(with: saved) as! [String: Any]).keys) == ["counts", "sums", "squares"], String(decoding: saved, as: UTF8.self))

    // Walks that do not agree with each other correct nothing.
    check = WalkCheck()
    for at in 0..<20 { _ = walk(Double(at % 8) * 45, heading: Double(at % 8) * 45 + (at % 2 == 0 ? 14 : -10)) }
    try expect(check.done && check.spread! > WalkCheck.agree && check.correction == nil, check.summary)
    // A compass that is right is left alone; one that is far out is corrected by fifteen degrees at most.
    check = WalkCheck()
    for at in 0..<20 { _ = walk(Double(at % 8) * 45, heading: Double(at % 8) * 45 + 1) }
    try expect(check.done && check.correction == nil, check.summary)
    check = WalkCheck()
    for at in 0..<20 { _ = walk(Double(at % 8) * 45, heading: Double(at % 8) * 45 - 22) }
    try expect(check.correction == 15, "\(String(describing: check.correction))")
}

await test("on foot the route carries the bearing to walk and the glasses turn their arrow to it; in a car it does not") {
    // The bearing to walk: along the route when on it, back towards it when beside it, round a corner a little early.
    let start = NavMap.Place(lat: 47, lon: -122)
    func place(east: Double, north: Double) -> NavMap.Place {
        NavMap.Place(lat: start.lat + north / 111_320, lon: start.lon + east / (111_320 * cos(start.lat * .pi / 180)))
    }
    let path = [start, place(east: 0, north: 100), place(east: 100, north: 100)]
    let along = [0.0, 100, 200]
    func bearing(_ here: NavMap.Place, at: Double, route: Double) -> Double {
        NavMap.walkBearing(from: here, path: path, along: along, at: at, routeBearing: route)
    }
    try expect(abs(bearing(place(east: 0, north: 30), at: 30, route: 0)) < 1, "on the route, north")
    let beside = bearing(place(east: -15, north: 30), at: 30, route: 0)
    try expect(beside > 25 && beside < 45, "beside the route: \(beside)")
    let corner = bearing(place(east: 0, north: 90), at: 90, route: 0)
    try expect(corner > 30 && corner < 60, "before the corner: \(corner)")
    try expect(abs(bearing(place(east: 95, north: 100), at: 195, route: 90) - 90) < 1, "at the end the route's own direction")

    let driving = NavMap.text(toTurn: 204, instruction: "Turn left onto Main St", remaining: 4383, seconds: 472,
                              arrival: "10:53 PM", then: "Turn right onto Oak Ave", destination: "City Library", imperial: true)
    let walking = NavMap.text(toTurn: 204, instruction: "Turn left onto Main St", remaining: 4383, seconds: 472,
                              arrival: "10:53 PM", then: "Turn right onto Oak Ave", destination: "City Library", imperial: true, walking: 89.6)
    try expect(walking == driving + GlassesWire.separator + "90", "the seventh part")
    try expect(NavMap.text(toTurn: 1, instruction: "", remaining: 1, seconds: 1, arrival: "", then: "", destination: "", imperial: true, walking: -0.4).hasSuffix(GlassesWire.separator + "0"), "north")
    try expect(NavMap.text(toTurn: 1, instruction: "", remaining: 1, seconds: 1, arrival: "", then: "", destination: "", imperial: true, walking: 359.7).hasSuffix(GlassesWire.separator + "0"), "just short of north")
    // The longest there can be still fits what the glasses keep, bearing and all.
    let long = String(repeating: "w", count: 300)
    let fullest = NavMap.text(toTurn: 99_999_999, instruction: long, remaining: 99_999_999, seconds: 9_999_999, arrival: long,
                              then: long, destination: long, imperial: true, walking: 359)
    try expect(fullest.utf8.count <= 240 && fullest.hasSuffix(GlassesWire.separator + "359"), "\(fullest.utf8.count) bytes")

    for bearing in [nil, 359.0] {
        let full = NavMap.text(toTurn: 99_999_999, instruction: long, remaining: 99_999_999, seconds: 9_999_999, arrival: long,
                               then: long, destination: long, imperial: true, walking: bearing, travel: "d999 km/h", soon: true)
        try expect(full.utf8.count <= 240 && full.hasSuffix(GlassesWire.separator + "d999 km/h" + GlassesWire.separator + "1"), "\(full.utf8.count) bytes")
    }

    // The glasses' compass is set up and counts from true north (the stand-in faces north: 11 or 12 true).
    let mine = CompassKept(centre: [-44, -213, 19], radius: 492, forward: [1000, 0, 0])
    let set = try await CompassSetup.send(session, mine.json.dropLast() + ",\"decl\":135,\"trim\":-20}")
    try expect(set.kept == mine && set.trueNorth, "\(set)")
    bridge.post(.nav(NavFrame(text: walking, pose: "8090007f", route: "808080908890", roads: [])))
    try await shows("the walking screen") { $0[0].contains(" Walking ") && $0[0].hasSuffix("| left | 90") }
    bridge.post(.nav(NavFrame(text: driving, pose: "8090007f", route: "808080908890", roads: [])))
    try await shows("the driving screen again") { $0[0].contains(" Driving ") && $0[0].hasSuffix("| left") }
    bridge.post(.nav(.off))
    try await shows("back to the dashboard") { !$0[0].contains("Driving") && !$0[0].contains("Walking") }
    _ = try await CompassSetup.send(session, "{\"mark\":9,\"trim\":0}")
}

await alertTests()
await hostedTests()
await hostedNoticeTests()
await hostedSenseTests()
await hostedMotionTests()
await hostedFormTests()
await hostedTailscaleTests()
await dashboardTests()
await glassesDashboardTests()
await prompterTests()
await mirrorTests()
await markTests()
await dataCardTests()
await relayAddressTests()
await relayRouteTests()
await brainModeTests()
await consentTests()
await relayCallTests()
await laterAskTests()
await wakeLookTests()
await pieceTests()
await dependableTests(session)
await keptSoundTests()
await steadyTests()
await offRouteTests()
await firstInstallTests()
await wakeAlarmTests()

await test("a new connection tells the glasses again whether there are agents to show") {
    var feed = await desktop.feed
    feed.hasAgents = false
    await desktop.setFeed(feed)
    bridge.post(.refresh)
    let before = await toldOfAgents()
    try await toldOfAgents(before + 1)
    let next = GlassesBridge(session: session, backend: desktop, voice: microphone)
    let again = Task { try await next.run() }
    defer { again.cancel() }
    try await toldOfAgents(before + 2)
}

running.cancel()
await todoBoardTests()
await dayListTests()
await replyTests()
log("\(passed) passed")
exit(0)
