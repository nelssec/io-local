import Foundation
import WebKit

/// One hosted app, running, with nothing to reach but the calls of `HostedPrelude`. It has no
/// network, no microphone, no files, no contacts and no photos, because nothing hands it any; the
/// calendar, named hosts, the position and words heard (`HostedSense`) are there only when the owner gave them.
///
/// The app runs in a web view that is never shown, in a worker of that page, and so in a process
/// of its own that iOS runs beside Lens. That is what stops an app that never comes to an end:
/// Lens counts how long it waits for each call, and when that is too long it lets the web view go,
/// and the process ends with it, whatever the app was in the middle of. Lens itself never waits.
///
/// It is held to a time for each call and to a share of time over half a minute. Its memory is
/// its own process's, which iOS ends when it takes too much; Lens cannot see how much that is.
///
/// iOS lets that process run only while it lets Lens run a web page. How long that is after
/// Lens has left the screen is iOS's to say; an app that gets no answer then is ended, in words.
final class HostedSandbox: @unchecked Sendable {
    enum Event: Sendable, Equatable {
        case frame(Data)
        case log(String)
        /// Words of an app that has been handed a secret, or may be told of `HostedSense`: for the owner to see, and for no log.
        case console(String)
        /// A listening session opened or closed the microphone: see `isListening`.
        case listening
        /// What the app asks to be told of the head's movements has changed: see `motion`.
        case motion
        /// It is over, and why, in words to show; `nil` when the app or Lens closed it.
        case ended(String?)
        /// What came of an errand: a line in the app's own words, and whether it went well.
        case answer(String, Bool)
    }

    /// One entry of the calendar as an app gets it.
    struct Entry: Codable, Sendable, Equatable {
        var title: String
        /// Milliseconds since 1970, as JavaScript counts.
        var start: Double
        var end: Double
    }

    struct Grants: Sendable {
        /// Hosts the owner has approved for this app.
        var hosts: Set<String> = []
        /// Addresses on the home network the owner has approved for it, each with the fingerprint
        /// of its certificate if the phone does not know that, or an empty text.
        var homes: [HostedHome: String] = [:]
        var settings = HostedSettings()
        /// Where it may save something of its own.
        var storage: HostedStorage?
        /// Where what it offers for its form goes.
        var lists: HostedLists?
        /// The next entries, soonest first; absent when the app may not see the calendar.
        var calendar: (@Sendable (Int) -> [Entry])?
        /// Leaves a notice with Lens (`HostedNotices.ask`); absent when the app may not.
        var notice: (@MainActor @Sendable (String) -> String)?
        /// What is switched on of `HostedSense`, and where it comes from.
        var senses: Set<HostedSense> = []
        var sources: HostedSources?
    }

    /// The longest an app may work at one go, and while it starts. Waiting for Lens is not counted.
    static let callSeconds = 0.5
    static let startSeconds = 1.0
    /// How long Lens waits for a call before it ends the app's process, and for the process to be
    /// there at all: iOS can take its time over the first one.
    static let openSeconds = 30.0
    static let stuckSeconds = 3.0
    /// The most an app may work in any half minute, and may keep Lens at work for it.
    static let shareSeconds = 2.0
    static let askingSeconds = 8.0
    static let shareWindow = 30.0
    static let leastTimer = 0.1
    static let mostTimers = 16
    static let logLinesAMinute = 20
    /// How often an app that has nothing to do is asked whether it is still there.
    static let checkSeconds = 20.0

    /// Any app can be stopped, since each is in a process that Lens can end.
    static var canStopRunaways: Bool { true }

    private struct Call {
        var name: String
        var value: Double = 0
        var text = ""
        var limit = HostedSandbox.callSeconds
        var message: HostedSenser.Message?
    }

    private let package: HostedPackage
    private let grants: Grants
    private let report: @Sendable (Event) -> Void
    private let network: HostedFetch?
    /// Drawing, measuring and the calendar are worked out here, one after the other.
    private let queue = DispatchQueue(label: "hosted app", qos: .utility)

    // All below is touched on the main thread only.
    @MainActor private var room: HostedRoom?
    @MainActor private var begun = false
    @MainActor private var ready = false
    @MainActor private var ended = false
    @MainActor private var paused = false
    @MainActor private var closing = false
    @MainActor private var trouble: String?
    /// Names the app looked for in `rapp` that are not there.
    @MainActor private var missing: [String] = []
    @MainActor private var waiting: [Call] = []
    @MainActor private var busy = false
    /// Counts what is waited for, so that a watch on something that came back is over.
    @MainActor private var turn = 0
    /// Calls of the app's that Lens is working on.
    @MainActor private var answering = 0
    @MainActor private var spent: [(at: Double, work: Double, asking: Double)] = []
    @MainActor private var timers: [Int: (wait: Double, work: DispatchWorkItem?)] = [:]
    /// Secrets it was handed. Once it has one, it is taken to have it for good.
    @MainActor private var secrets: Set<String> = []
    @MainActor private var logged: (minute: Int, lines: Int) = (0, 0)
    @MainActor private var senser: HostedSenser?
    /// It is working on a press of the wearer's, and has not used that to listen.
    @MainActor private var pressing = false
    private let earLock = NSLock()
    private var earOpen = false
    /// Whether the app has the microphone now: each of its screens then has Lens's mark (`HostedMark`).
    var isListening: Bool { earLock.withLock { earOpen } }
    private var moves = HostedMotion.none
    /// What the glasses are to look out for, for this app.
    var motion: HostedMotion { earLock.withLock { moves } }

    /// `wires` stands in for the network in tests.
    init(_ package: HostedPackage, grants: Grants = Grants(), wires: HostedWires = .init(), report: @escaping @Sendable (Event) -> Void) {
        (self.package, self.grants, self.report) = (package, grants, report)
        // Approved and in the manifest: with nothing in both there is no `fetch` at all.
        let named = package.named(grants.settings)
        let leave = HostedFetch.Leave(manifest: Set(package.hosts), approved: Set(package.hosts).intersection(grants.hosts), named: named, homes: grants.homes.filter { named.contains($0.key) })
        network = leave.isEmpty ? nil : HostedFetch(app: package.id, leave: leave, wires: wires) { report(.log($0)) }
        if grants.settings.holdsSecret || !grants.senses.isEmpty { network?.keepNamesOut() }
    }

    /// One that is let go without a word ends as well.
    deinit {
        network?.close()
        if let senser { DispatchQueue.main.async { senser.end() } }
        if let room { DispatchQueue.main.async { room.close() } }
    }

    /// In the order they are called, whoever calls.
    private func onMain(_ work: @escaping @MainActor @Sendable () -> Void) {
        DispatchQueue.main.async { MainActor.assumeIsolated(work) }
    }

    /// `onGlasses`: it is on their display, and only there is it told anything of `HostedSense`.
    func start(onGlasses: Bool = false) { onMain { self.begin(onGlasses) } }
    func turn(_ steps: Int) { onMain { self.ask(Call(name: "turn", value: Double(steps))) } }
    func press() { onMain { self.ask(Call(name: "press")) } }
    func moved(_ kind: HostedMotion.Kinds) { onMain { self.senser?.moved(kind) } }
    func moved(_ samples: HostedMotion.Samples) { onMain { self.senser?.moved(samples) } }
    func noMotion(_ why: String) { onMain { self.senser?.noMotion(why) } }

    /// Something the form on the phone asks for (`HostedErrand`).
    func errand(_ what: HostedErrand.What, _ key: String) {
        onMain { if let json = Self.json(["what": what.rawValue, "key": key]) { self.ask(Call(name: "errand", text: json)) } }
    }

    /// End it without a word to the app.
    func drop() { onMain { self.end(nil) } }

    /// The owner has filled in something else.
    func settings(_ new: HostedSettings) {
        onMain {
            self.secrets.formUnion(new.secrets)
            if new.holdsSecret { self.network?.keepNamesOut() }
            guard let json = Self.json(new.forApp) else { return }
            self.ask(Call(name: "settings", text: json))
        }
    }

    private static func json(_ value: [String: Any]) -> String? {
        (try? JSONSerialization.data(withJSONObject: value)).map { String(decoding: $0, as: UTF8.self) }
    }

    /// Off the display: its timers stand still until it is back, so it uses nothing.
    func pause() {
        onMain {
            guard !self.paused, !self.ended else { return }
            self.paused = true
            self.grants.storage?.flush()
            for id in self.timers.keys { self.timers[id]?.work?.cancel() }
            self.ask(Call(name: "pause"))
            self.senser?.leave()
        }
    }

    func resume() {
        onMain {
            guard self.paused, !self.ended else { return }
            self.paused = false
            for (id, timer) in self.timers { self.arm(id, timer.wait) }
            self.ask(Call(name: "resume"))
            self.senser?.back()
        }
    }

    func stop() {
        onMain {
            self.senser?.end()
            guard self.ready else { return self.end(nil) }
            self.ask(Call(name: "stop"))
        }
    }

    /// The process the app runs in, for the tests, which look whether it is gone.
    @MainActor var web: WKWebView? { room?.web }

    // MARK: On the main thread

    @MainActor private func begin(_ onGlasses: Bool) {
        guard !begun, !ended else { return }
        begun = true
        senser = HostedSenser(package, on: grants.senses, sources: grants.sources, front: onGlasses && !paused, give: { [weak self] in self?.take($0) }, motion: { [weak self] new in
            guard let self else { return }
            earLock.withLock { self.moves = new }
            report(.motion)
        }) { [weak self] open in
            guard let self else { return }
            earLock.withLock { self.earOpen = open }
            report(.listening)
        }
        secrets.formUnion(grants.settings.secrets)
        let meta: [String: Any] = [
            "id": package.id, "name": package.name, "version": package.version,
            "network": network != nil, "calendar": grants.calendar != nil, "notice": grants.notice != nil, "settings": grants.settings.forApp,
        ]
        guard let json = Self.json(meta) else { return end("Lens could not set the app up.") }
        let files = ["/worker.js": HostedPrelude.worker(meta: json), "/main.js": HostedPrelude.withoutImports(package.script)]
        turn += 1
        watch(turn, seconds: Self.openSeconds) { $0.end("Lens could not set the app up: iOS did not open a place for it to run.") }
        Task { [weak self] in
            do {
                let rules = try await HostedRoom.rules()
                guard let self, !ended else { return }
                room = HostedRoom(files: files, rules: rules, opened: { [weak self] in self?.opened() }, gone: { [weak self] in self?.gone() }) { [weak self] kind, text, number, reply in
                    guard let self else { return reply("!The app is over.") }
                    answer(kind, text, number, reply)
                }
            } catch { self?.end("Lens could not set the app up: it could not be closed off from the network.") }
        }
    }

    @MainActor private func opened() {
        guard !ready, !ended else { return }
        ready = true
        waiting.insert(Call(name: "start", limit: Self.startSeconds), at: 0)
        next()
        check()
    }

    /// iOS ended the process, which it does when one takes too much memory.
    @MainActor private func gone() { end("The app was stopped: iOS ended it, most often for taking too much memory.") }

    @MainActor private func ask(_ call: Call) {
        guard !ended else { return }
        waiting.append(call)
        next()
    }

    @MainActor private func take(_ message: HostedSenser.Message) {
        // Only the newest: one that waited behind it is old by now.
        if message.event { waiting.removeAll { $0.message?.event == true && $0.message?.sense == message.sense } }
        ask(Call(name: "sense", text: message.text, message: message))
    }

    /// Hand the app the next thing to do, when it is done with the last.
    @MainActor private func next() {
        guard ready, !busy, !ended, !waiting.isEmpty, let room else { return }
        var call = waiting.removeFirst()
        if call.name == "fire" {
            // Stopped, or off the display, since it was due.
            guard !paused, timers.removeValue(forKey: Int(call.value)) != nil else { return next() }
        }
        if let message = call.message, let sense = message.sense, paused || senser?.may(sense) != true {
            // Off the display, or no longer allowed, since it came.
            guard let instead = message.instead else { return next() }
            call.text = instead
        }
        busy = true
        pressing = call.name == "press"
        trouble = nil
        turn += 1
        watch(turn, seconds: Self.stuckSeconds) { $0.stuck() }
        room.work(call.name, call.value, call.text) { [weak self, call] done in self?.back(call, done) }
    }

    /// The app has done what it was handed, and all that came of it.
    @MainActor private func back(_ call: Call, _ done: HostedRoom.Done?) {
        guard !ended else { return }
        (busy, pressing) = (false, false)
        turn += 1
        guard let done else { return gone() }
        if done.work > call.limit { return end(Self.tooLong) }
        if let trouble = trouble ?? done.trouble {
            let parts = missing.isEmpty ? "" : " It uses parts of rapp that Lens does not have: \(missing.prefix(6).joined(separator: ", "))\(missing.count > 6 ? " and more" : "")."
            return end("\(Self.failed)\(trouble).\(parts)")
        }
        if closing || call.name == "stop" { return end(nil) }
        let now = ProcessInfo.processInfo.systemUptime
        spent.append((now, done.work, done.asking))
        spent.removeAll { $0.at < now - Self.shareWindow }
        if spent.reduce(0, { $0 + $1.work }) > Self.shareSeconds || spent.reduce(0, { $0 + $1.asking }) > Self.askingSeconds {
            return end("The app was stopped: it kept the phone too busy.")
        }
        next()
    }

    /// What follows this is in the app's own words.
    static let failed = "The app failed: "
    private static let tooLong = "The app was stopped: it did not come to an end."

    /// Say when something has been waited for too long. Quarter seconds are counted, not the clock,
    /// so that Lens being put to sleep meanwhile does not count against the app; and those in which
    /// the app waits for Lens count half.
    @MainActor private func watch(_ mine: Int, seconds: Double, _ late: @escaping @MainActor @Sendable (HostedSandbox) -> Void) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { [weak self] in
            MainActor.assumeIsolated {
                guard let self, self.turn == mine, !self.ended else { return }
                let left = seconds - (self.answering > 0 ? 0.125 : 0.25)
                if left > 0 { self.watch(mine, seconds: left, late) } else { late(self) }
            }
        }
    }

    /// The call does not come back. If the page around the app answers, it is the app that hangs;
    /// if not, iOS is not running either of them.
    @MainActor private func stuck() {
        watch(turn, seconds: 2) { $0.end("The app was stopped: iOS does not let it run now. Open Lens and start it again.") }
        let mine = turn
        room?.isThere { [weak self] in
            guard let self, turn == mine else { return }
            end(Self.tooLong)
        }
    }

    /// Nothing of an app's should run while Lens has asked for nothing. Should some of it do so all
    /// the same and hang, it is found out here.
    @MainActor private func check() {
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.checkSeconds) { [weak self] in
            MainActor.assumeIsolated {
                guard let self, !self.ended else { return }
                if !self.busy, !self.paused { self.ask(Call(name: "check")) }
                self.check()
            }
        }
    }

    @MainActor private func end(_ why: String?) {
        guard !ended else { return }
        ended = true
        for timer in timers.values { timer.work?.cancel() }
        (timers, waiting) = ([:], [])
        senser?.end()
        network?.close()
        grants.storage?.flush()
        room?.close()
        room = nil
        report(.ended(why))
    }

    // MARK: What an app may ask for

    /// "!" and words for a refusal, which the prelude throws in the app; else the answer.
    @MainActor private func answer(_ kind: String, _ text: String, _ number: Double, _ reply: @escaping @MainActor @Sendable (String) -> Void) {
        guard !ended else { return reply("!The app is over.") }
        switch kind {
        case "draw":
            let spare = grants.senses.contains(.listen)
            work(reply) {
                do { return ("", try Self.picture(text, spare: spare)) } catch let problem as HostedCanvas.Problem {
                    return ("!Not drawn: \(problem.words).", nil)
                } catch { return ("!Not drawn.", nil) }
            }
        case "measure": work(reply) { ("\(HostedText.width(String(text.prefix(1000)), size: number))", nil) }
        case "wrap": work(reply) { (Self.wrapped(text) ?? "!That text cannot be set.", nil) }
        case "store":
            guard let storage = grants.storage else { return reply("!Lens has no place for this app to save.") }
            work(reply) { [secrets] in
                do { return (try storage.answer(text, secrets: secrets), nil) } catch { return ("!Storage: \(error.localizedDescription).", nil) }
            }
        case "offer", "status":
            guard let lists = grants.lists else { return reply("!Lens has no form for this app.") }
            work(reply) { [secrets, package] in
                do {
                    if kind == "offer" { try lists.offer(text, package.fields, secrets: secrets) } else { try lists.say(text, package.sections, secrets: secrets) }
                    return ("", nil)
                } catch { return ("!Not taken: \(error.localizedDescription).", nil) }
            }
        case "calendar":
            guard let calendar = grants.calendar else { return reply("!The app may not see the calendar.") }
            let count = number.isFinite ? Int(min(max(number, 1), 10)) : 1
            work(reply) { ((try? JSONEncoder().encode(calendar(count))).map { String(decoding: $0, as: UTF8.self) } ?? "[]", nil) }
        default: reply(answer(kind, text, number))
        }
    }

    /// Work an answer out away from the main thread; the app waits for it, and Lens does not.
    @MainActor private func work(_ reply: @escaping @MainActor @Sendable (String) -> Void, _ find: @escaping @Sendable () -> (String, Data?)) {
        answering += 1
        queue.async { [weak self] in
            let (words, frame) = find()
            DispatchQueue.main.async {
                MainActor.assumeIsolated {
                    guard let self, !self.ended else { return }
                    self.answering -= 1
                    if let frame { self.report(.frame(frame)) }
                    reply(words)
                }
            }
        }
    }

    @MainActor private func answer(_ kind: String, _ text: String, _ number: Double) -> String {
        switch kind {
        case "log":
            let minute = Int(ProcessInfo.processInfo.systemUptime / 60)
            logged = logged.minute == minute ? (minute, logged.lines + 1) : (minute, 1)
            if logged.lines <= Self.logLinesAMinute {
                let words = GlassesWire.text(text, bytes: 300)
                report(secrets.isEmpty && grants.senses.isEmpty ? .log("app \(package.id): \(words)") : .console(words))
            }
            return ""
        case "timer":
            guard let id = Int(text), timers[id] != nil || timers.count < Self.mostTimers else { return "!Too many timers." }
            let wait = number.isFinite ? min(max(number / 1000, Self.leastTimer), 86400) : 86400
            arm(id, wait)
            return ""
        case "cancel":
            if let id = Int(text) { timers.removeValue(forKey: id)?.work?.cancel() }
            return ""
        case "fetch": return request(text)
        case "sense":
            let pressed = pressing
            if text.hasPrefix("start") { pressing = false }
            return senser?.ask(text, pressed: pressed) ?? "!The app is over."
        case "done":
            report(.answer(String(text.prefix(500)), number == 1))
            return ""
        case "notice": return grants.notice.map { $0(text) } ?? "!The app may not leave notices."
        case "close":
            closing = true
            return ""
        case "missing":
            if missing.count < 200, !missing.contains(text) { missing.append(GlassesWire.text(text, bytes: 40)) }
            return ""
        case "crash":
            trouble = trouble ?? String(text.prefix(200))
            return ""
        default: return "!Lens has no such call."
        }
    }

    @MainActor private func arm(_ id: Int, _ wait: Double) {
        timers[id]?.work?.cancel()
        let work = DispatchWorkItem { [weak self] in
            MainActor.assumeIsolated {
                guard let self, !self.paused, self.timers[id] != nil else { return }
                self.ask(Call(name: "fire", value: Double(id)))
            }
        }
        timers[id] = (wait, paused ? nil : work)
        if !paused { DispatchQueue.main.asyncAfter(deadline: .now() + wait, execute: work) }
    }

    private struct Ask: Decodable {
        var id: Int, url: String, method: String, headers: [String: String], body: String?
    }

    @MainActor private func request(_ text: String) -> String {
        guard let network else { return "!The app has no host it may reach." }
        guard let ask = try? JSONDecoder().decode(Ask.self, from: Data(text.utf8)) else { return "!That request cannot be read." }
        let request = HostedFetch.Request(url: ask.url, method: ask.method, headers: ask.headers, body: ask.body.map { Data($0.utf8) })
        Task { [weak self] in
            var reply: [String: Any]
            do {
                let answer = try await network.fetch(request)
                reply = ["status": answer.status, "headers": answer.headers, "body": String(decoding: answer.body, as: UTF8.self)]
            } catch let refusal as HostedNet.Refusal {
                reply = ["error": "Refused: \(refusal.words)."]
            } catch let problem as HostedCanvas.Problem {
                reply = ["error": "Refused: \(problem.words)."]
            } catch {
                reply = ["error": "The request failed: \(error.localizedDescription)"]
            }
            let json = (try? JSONSerialization.data(withJSONObject: reply)).map { String(decoding: $0, as: UTF8.self) } ?? "{\"error\":\"The answer cannot be read.\"}"
            guard let self else { return }
            self.ask(Call(name: "settle", value: Double(ask.id), text: json))
        }
        return ""
    }

    private struct Wrap: Decodable { var text: String, width: Double, size: Double, lines: Int }

    private static func wrapped(_ text: String) -> String? {
        guard let ask = try? JSONDecoder().decode(Wrap.self, from: Data(text.utf8)), ask.width.isFinite else { return nil }
        let lines = HostedText.wrap(String(ask.text.prefix(2000)), size: ask.size, width: ask.width, lines: min(max(ask.lines, 0), 20))
        return (try? JSONEncoder().encode(lines)).map { String(decoding: $0, as: UTF8.self) }
    }

    /// The commands of `iolocal.draw`, as the prelude lists them, as a screen for the glasses.
    /// `spare`: it has to leave room for the microphone's mark.
    static func picture(_ json: String, spare: Bool = false) throws -> Data {
        guard json.utf8.count <= 256 * 1024, let ops = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [[Any]] else {
            throw HostedCanvas.Problem(words: "the drawing cannot be read")
        }
        var canvas = HostedCanvas()
        for op in ops {
            func number(_ at: Int, _ otherwise: Double? = nil) throws -> Double {
                if op.indices.contains(at), let value = op[at] as? NSNumber { return value.doubleValue }
                guard let otherwise, !op.indices.contains(at) || op[at] is NSNull else {
                    throw HostedCanvas.Problem(words: "\(op.first ?? "a command") needs a number")
                }
                return otherwise
            }
            func string(_ at: Int) -> String { op.indices.contains(at) ? op[at] as? String ?? "" : "" }
            func tone(_ at: Int, _ otherwise: HostedCanvas.Tone = .text) throws -> HostedCanvas.Tone {
                switch string(at) {
                case "": otherwise
                case "trace": .trace
                case "quiet": .quiet
                case "text": .text
                case "peak": .peak
                default: throw HostedCanvas.Problem(words: "a tone is trace, quiet, text or peak")
                }
            }
            func align(_ at: Int) throws -> HostedCanvas.Align {
                switch string(at) {
                case "", "left": .left
                case "center": .center
                case "right": .right
                default: throw HostedCanvas.Problem(words: "align is left, center or right")
                }
            }
            switch op.first as? String {
            case "text": try canvas.text(string(1), x: number(2), y: number(3), size: number(4, 19), align: align(5), tone: tone(6))
            case "number": try canvas.number(string(1), x: number(2), y: number(3), height: number(4, 64), align: align(5), tone: tone(6, .peak))
            case "line": try canvas.line(number(1), number(2), number(3), number(4), width: number(5, 2), tone: tone(6))
            case "rect": try canvas.rect(number(1), number(2), number(3), number(4), radius: number(5, 0), width: number(6, 2), tone: tone(7))
            case "arc": try canvas.arc(number(1), number(2), number(3), start: number(4), sweep: number(5), width: number(6, 2), tone: tone(7))
            case "dot": try canvas.dot(number(1), number(2), number(3), tone: tone(4))
            case "icon": try canvas.icon(string(1), number(2), number(3), size: number(4, 40), tone: tone(5))
            case "bitmap":
                let pixels = (op.indices.contains(1) ? op[1] as? [NSNumber] : nil) ?? []
                let side = 1.0...Double(HostedCanvas.maxPicture)
                guard try side.contains(number(4)), try side.contains(number(5)) else { throw HostedCanvas.Problem(words: "a picture is at most 64 by 64") }
                try canvas.bitmap(x: number(2), y: number(3), w: Int(number(4)), h: Int(number(5)), bits: number(6, 1) == 2 ? 2 : 1, tone: tone(7, .peak),
                                  pixels: pixels.map { UInt8(clamping: $0.intValue) })
            case "clip": try canvas.clip((number(1), number(2), number(3), number(4)))
            case "unclip": try canvas.clip(nil)
            case "brackets": try canvas.brackets(number(1), number(2), number(3), number(4), tone: tone(5, .peak))
            default: throw HostedCanvas.Problem(words: "there is no such drawing command")
            }
        }
        let data = canvas.data
        if spare { try HostedMark.draw(on: &canvas) }
        return data
    }
}

/// The place one app runs in: a web view that is never shown, with a page of three files that Lens
/// itself hands over and one address for the app's calls, which Lens answers. Nothing else can be
/// loaded: a rule list blocks every other address, the page's and the worker's policies allow no
/// other, and the page can not be left. The app itself is in the worker, away from the page.
@MainActor
final class HostedRoom: NSObject {
    struct Done {
        /// Seconds the app worked, and seconds it waited for Lens.
        var work: Double, asking: Double
        var trouble: String?
    }
    typealias Answer = @MainActor (_ kind: String, _ text: String, _ number: Double, _ reply: @escaping @MainActor @Sendable (String) -> Void) -> Void

    static let scheme = "lens-app"
    private static let policy = "default-src 'none'; script-src 'self'; worker-src 'self'; connect-src 'self'"
    private static let ruleList = #"[{"trigger":{"url-filter":".*"},"action":{"type":"block"}},{"trigger":{"url-filter":"^lens-app://app/"},"action":{"type":"ignore-previous-rules"}}]"#
    /// The most an app may say in one call.
    private static let mostBytes = 1 << 20

    private(set) var web: WKWebView?
    private var files: [String: String]
    private let opened: @MainActor () -> Void
    private let gone: @MainActor () -> Void
    private let answer: Answer
    private var opening = true
    private var open: Set<ObjectIdentifier> = []

    /// Throws when the rule list cannot be made: then no app is started, not one without the block.
    static func rules() async throws -> WKContentRuleList {
        guard let store = WKContentRuleListStore.default(),
              let rules = try await store.compileContentRuleList(forIdentifier: "hosted-apps-block-all", encodedContentRuleList: ruleList) else { throw CocoaError(.featureUnsupported) }
        return rules
    }

    init(files: [String: String], rules: WKContentRuleList, opened: @escaping @MainActor () -> Void, gone: @escaping @MainActor () -> Void, answer: @escaping Answer) {
        self.files = files.merging(["/": "<!DOCTYPE html><meta charset=utf-8><script src=page.js></script>", "/page.js": HostedPrelude.page]) { mine, _ in mine }
        (self.opened, self.gone, self.answer) = (opened, gone, answer)
        super.init()
        let setup = WKWebViewConfiguration()
        setup.websiteDataStore = .nonPersistent()
        setup.preferences.javaScriptCanOpenWindowsAutomatically = false
        setup.userContentController.add(rules)
        // The setup keeps what it is given, so it is given something that does not keep this.
        setup.setURLSchemeHandler(Desk(self), forURLScheme: Self.scheme)
        let web = WKWebView(frame: .zero, configuration: setup)
        web.navigationDelegate = self
        self.web = web
        web.load(URLRequest(url: URL(string: Self.scheme + "://app/")!))
    }

    /// Have the app do something. `nil` when its process is gone.
    func work(_ name: String, _ value: Double, _ text: String, _ then: @escaping @MainActor (Done?) -> Void) {
        guard let web else { return then(nil) }
        web.callAsyncJavaScript("return await lensWork([name, value, text])", arguments: ["name": name, "value": value, "text": text], in: nil, in: .page) { result in
            guard case .success(let value) = result, let parts = value as? [Any], parts.count == 3, let work = parts[0] as? Double, let asking = parts[1] as? Double else { return then(nil) }
            then(Done(work: work / 1000, asking: asking / 1000, trouble: parts[2] as? String))
        }
    }

    /// Calls back when the page answers. The app has no hand in it: it is on another thread there.
    func isThere(_ then: @escaping @MainActor () -> Void) {
        web?.evaluateJavaScript("1") { value, _ in if value != nil { then() } }
    }

    /// Let the web view go, and with it the process, whatever runs there. The app's thread is told to
    /// break off as well, which is quicker where it works.
    func close() {
        guard let web else { return }
        web.evaluateJavaScript("worker.terminate()") { _, _ in }
        web.stopLoading()
        web.navigationDelegate = nil
        open = []
        self.web = nil
    }

    fileprivate func start(_ task: any WKURLSchemeTask) {
        let request = task.request
        guard let url = request.url, url.host() == "app" else { return task.didFailWithError(URLError(.unsupportedURL)) }
        open.insert(ObjectIdentifier(task))
        if url.path() == "/call" {
            let body = request.httpBody ?? Data()
            let parts = body.count > Self.mostBytes ? [] : body.split(separator: 10, maxSplits: 2, omittingEmptySubsequences: false).map { String(decoding: $0, as: UTF8.self) }
            guard parts.count == 3 else { return send("!That is too much at once.", "text/plain", to: task) }
            nonisolated(unsafe) let task = task
            answer(parts[0], parts[2], Double(parts[1]) ?? .nan) { [weak self] words in self?.send(words, "text/plain", to: task) }
        } else if let file = files[url.path()] {
            send(file, url.path() == "/" ? "text/html" : "text/javascript", to: task)
        } else {
            stop(task)
            task.didFailWithError(URLError(.fileDoesNotExist))
        }
    }

    /// Not to one that is over: that is a mistake WebKit does not forgive.
    private func send(_ text: String, _ type: String, to task: any WKURLSchemeTask) {
        guard open.remove(ObjectIdentifier(task)) != nil, web != nil, let url = task.request.url else { return }
        let data = Data(text.utf8)
        let headers = ["Content-Type": type + "; charset=utf-8", "Content-Length": "\(data.count)", "Content-Security-Policy": Self.policy, "X-Content-Type-Options": "nosniff", "Cache-Control": "no-store"]
        task.didReceive(HTTPURLResponse(url: url, statusCode: 200, httpVersion: "HTTP/1.1", headerFields: headers)!)
        task.didReceive(data)
        task.didFinish()
    }

    fileprivate func stop(_ task: any WKURLSchemeTask) { open.remove(ObjectIdentifier(task)) }

    private final class Desk: NSObject, WKURLSchemeHandler {
        private weak var room: HostedRoom?
        init(_ room: HostedRoom) { self.room = room }
        func webView(_ webView: WKWebView, start task: any WKURLSchemeTask) { room?.start(task) }
        func webView(_ webView: WKWebView, stop task: any WKURLSchemeTask) { room?.stop(task) }
    }
}

extension HostedRoom: WKNavigationDelegate {
    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void) {
        let first = opening && action.request.url?.absoluteString == Self.scheme + "://app/"
        opening = false
        decisionHandler(first ? .allow : .cancel)
    }

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) { opened() }
    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) { gone() }
}
