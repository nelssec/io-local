import Foundation

struct Segment: Codable, Sendable, Hashable {
    let seq: Int
    let at: String
    let text: String
    /// Who said it, when the desktop knew the voice. Older relays leave it out.
    var speaker: String?
    /// It was taken for television, radio or a recording (true), or the wearer said it was real (false).
    var media: Bool?
}

/// A voice the desktop can tell apart: a named person, or one heard often enough to be worth naming.
struct Voice: Codable, Sendable, Identifiable, Hashable {
    let id: String
    var name: String
    var known: Bool
    var me: Bool
    var clips: Int
    var seconds: Double
    var lastHeard: String?

    var lastHeardDate: Date? {
        lastHeard.flatMap { ISO8601DateFormatter.relay.date(from: $0) ?? ISO8601DateFormatter().date(from: $0) }
    }
}

struct VoiceList: Codable, Sendable {
    /// False when the voice models are not installed on the desktop.
    let ready: Bool
    let voices: [Voice]
}

struct VoiceEnrolment: Codable, Sendable {
    let voice: Voice
    /// Seconds of speech the desktop found in the sample.
    let seconds: Double
}

struct Note: Codable, Sendable, Hashable {
    let at: String
    let text: String
}

struct Meeting: Codable, Sendable, Identifiable, Hashable {
    let id: String
    var title: String
    let started: String
    var ended: String?
    var segments: [Segment]
    var notes: [Note]
    var summary: String
    /// "ambient" for a stretch of all-day listening, and the id of the one a write-up was cut from.
    var kind: String?
    var heardBy: String?
    /// The write-up with where each line is from. Older relays, and meetings written up before, leave it out.
    var writeUp: WriteUp?

    var transcript: String { segments.map(\.text).joined(separator: "\n") }
}

struct MeetingRow: Codable, Sendable, Identifiable, Hashable {
    let id: String
    let title: String
    let started: String
    let ended: String?
    let segments: Int
    let hasSummary: Bool
    /// "ambient" for a stretch of all-day listening; older relays leave it out.
    var kind: String?

    var isListening: Bool { kind == "ambient" }
    var startedDate: Date? { ISO8601DateFormatter.relay.date(from: started) }
}

struct GlassesSettings: Codable, Sendable, Hashable {
    var captionsEnabled: Bool
    var translationEnabled: Bool
    var headUpAngle: Int

    init(captionsEnabled: Bool = true, translationEnabled: Bool = true, headUpAngle: Int = 20) {
        self.captionsEnabled = captionsEnabled
        self.translationEnabled = translationEnabled
        self.headUpAngle = headUpAngle
    }
}

struct GlassesSettingsSync: Codable, Sendable {
    let state: String
    let detail: String
}

struct GlassesSettingsState: Codable, Sendable {
    let settings: GlassesSettings
    let revision: Int
    let sync: GlassesSettingsSync
}

struct GlassesSettingsUpdate: Encodable, Sendable {
    let settings: GlassesSettings
}

struct ChunkResult: Codable, Sendable {
    let text: String
    let segments: Int
    let note: Note?
    /// Lines the desktop wants shown on the glasses, such as "the agent finished".
    let pushes: [String]?
    /// Commitments the desktop heard, to add to Apple Reminders.
    let reminders: [ReminderItem]?
    /// Timers asked for by "Hey Claude" since the last piece.
    let timers: [Relay.TimerSaid]?
}

extension ISO8601DateFormatter {
    nonisolated(unsafe) static let relay: ISO8601DateFormatter = {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        return formatter
    }()
}

/// Client for the relay on the desktop. There is no key: `tailscale serve` tells the relay which Tailscale
/// account is calling, and the relay only answers its owner.
struct Relay: Sendable {
    /// With two addresses, one of them: which is called is chosen for each request (`RelayRoute`).
    let base: URL

    /// The relay at the address typed on this phone, or nil while there is none, or Lens is set to work without it.
    static var current: Relay? { BrainMode.isPhone ? nil : RelayAddress.saved().map(Relay.init(base:)) }

    private static let session: URLSession = {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 60
        config.timeoutIntervalForResource = 600
        config.waitsForConnectivity = false
        config.httpCookieAcceptPolicy = .never
        config.urlCache = nil
        return URLSession(configuration: config)
    }()

    func request(_ path: String, query: [URLQueryItem] = [], method: String = "GET") throws -> URLRequest {
        guard var components = URLComponents(url: base, resolvingAgainstBaseURL: false) else { throw RelayError.badURL }
        components.path = path
        if !query.isEmpty { components.queryItems = query }
        guard let url = components.url else { throw RelayError.badURL }
        var request = URLRequest(url: url)
        request.httpMethod = method
        request.setValue("application/json", forHTTPHeaderField: "Accept")
        return request
    }

    func send<T: Decodable & Sendable>(_ request: URLRequest, body: Data? = nil, timeout: TimeInterval = 60) async throws -> T {
        var request = request
        request.timeoutInterval = timeout
        let (data, response) = try await RelayCall.data(for: request, body: body, in: Self.session)
        guard let http = response as? HTTPURLResponse else { throw RelayError.unreachable }
        guard (200..<300).contains(http.statusCode) else {
            let message = (try? JSONDecoder().decode([String: String].self, from: data))?["error"] ?? ""
            throw RelayError.server(http.statusCode, message)
        }
        do {
            return try JSONDecoder().decode(T.self, from: data)
        } catch {
            throw RelayError.decoding
        }
    }

    private func json(_ path: String, _ payload: [String: String]) throws -> (URLRequest, Data) {
        var request = try request(path, method: "POST")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        return (request, try JSONEncoder().encode(payload))
    }

    /// What it says of itself.
    func health() async throws -> RelayAddress.Health { try await send(request("/api/health"), timeout: 10) }

    func glassesSettings() async throws -> GlassesSettingsState {
        try await send(request("/api/glasses/settings"), timeout: 20)
    }

    func updateGlassesSettings(_ settings: GlassesSettings) async throws -> GlassesSettingsState {
        var request = try request("/api/glasses/settings", method: "PUT")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let body = try JSONEncoder().encode(GlassesSettingsUpdate(settings: settings))
        return try await send(request, body: body, timeout: 20)
    }

    func ask(_ question: String, talk: [AskTurn]?) async throws -> String {
        struct Said: Encodable { let question: String; let talk: [AskTurn]? }
        var request = try request("/api/ask", method: "POST")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let body = try JSONEncoder().encode(Said(question: question, talk: talk))
        let reply: Asked = try await send(request, body: body, timeout: 120)
        // "Remind me to ...": the desktop kept it as a to-do; it goes into Reminders here, the
        // way one caught by the cards does.
        if let item = reply.captured {
            Task { @MainActor in
                if await RemindersBridge.shared.add(item) { await RemindersBridge.shared.sync() }
            }
        }
        // "Set a timer for ten minutes": the desktop worked out what was asked; the timer runs here.
        if let timer = reply.timer, let instead = await Timers.shared.take(timer) { return instead }
        return reply.answer ?? ""
    }

    /// A timer the desktop heard asked for: one to start, `seconds` long from `at`, or with
    /// `cancel` one to stop: the one called `label`, every one with `all`, or the only one.
    struct TimerSaid: Codable, Sendable {
        var seconds: Int?
        var label: String?
        var cancel: Bool?
        var all: Bool?
        var at: String?
        /// Not a timer but an alarm: to set, take away or put off.
        var alarm: WakeAlarmSaid?
    }

    /// What `/api/ask` says. Only the answer is always there.
    private struct Asked: Decodable, Sendable {
        let answer: String?
        /// Where it came from: `general`, `memory`, `web` or `capture`.
        let from: String?
        /// When a remembered answer was said, ISO 8601, or empty.
        let when: String?
        /// A to-do the question had the desktop add.
        let captured: ReminderItem?
        /// A timer the question asked for.
        let timer: TimerSaid?
        enum Keys: String, CodingKey { case answer, from, when, captured, timer }
        init(from decoder: any Decoder) throws {
            let parts = try decoder.container(keyedBy: Keys.self)
            answer = try? parts.decodeIfPresent(String.self, forKey: .answer)
            from = try? parts.decodeIfPresent(String.self, forKey: .from)
            when = try? parts.decodeIfPresent(String.self, forKey: .when)
            captured = try? parts.decodeIfPresent(ReminderItem.self, forKey: .captured)
            timer = try? parts.decodeIfPresent(TimerSaid.self, forKey: .timer)
        }
    }

    private struct Marked: Decodable, Sendable { let marks: [MarkedMoment] }
    private struct MarkTaken: Decodable, Sendable { let mark: MarkedMoment }

    /// A moment marked on the glasses. Sent again it is still one mark.
    func mark(id: String, at: Date) async throws {
        let (request, body) = try json("/api/marks", ["id": id, "at": ISO8601DateFormatter.relay.string(from: at)])
        let _: MarkTaken = try await send(request, body: body, timeout: 20)
    }

    /// The moments marked on a day (`2026-12-24`), with what was being said at each. None from a relay before there were any.
    func marked(on day: String) async throws -> [MarkedMoment] {
        do {
            let reply: Marked = try await send(request("/api/marks/\(day)"), timeout: 20)
            return reply.marks
        } catch RelayError.server(404, _) { return [] }
    }

    func unmark(_ id: String) async throws {
        let _: [String: Bool] = try await send(request("/api/marks/\(id)", method: "DELETE"), timeout: 20)
    }

    /// The days of a month (`2026-12`) that have anything recorded, and the to-dos open now.
    func memoryMonth(_ month: String) async throws -> MemoryMonth {
        try await send(request("/api/memory/month/\(month)"), timeout: 20)
    }

    /// A day (`day/2026-12-24`) or a span (`span/2026-12-21/2026-12-27`) written up. The first asking
    /// has Claude write it, which can take a minute or two for a long span.
    func memory(_ which: String) async throws -> MemoryReply {
        try await send(request("/api/memory/\(which)"), timeout: 600)
    }

    /// The morning's few lines for a day (`2026-12-24`). The first asking has Claude write them,
    /// and yesterday's write-up first if there is none yet, which can take a minute or two.
    func briefing(_ day: String) async throws -> Ahead.Briefing {
        try await send(request("/api/briefing/\(day)"), timeout: 300)
    }

    private struct Nudges: Decodable, Sendable { let nudges: [Ahead.Nudge] }

    /// What the wearer said they would do, a day old or more and not ticked off: three at most.
    func nudges() async throws -> [Ahead.Nudge] {
        let reply: Nudges = try await send(request("/api/nudges"), timeout: 40)
        return reply.nudges
    }

    /// `action` is "done", "later" or "drop". Answers with what is open after it.
    func answerNudge(_ id: String, _ action: String) async throws -> [Ahead.Nudge] {
        let (request, body) = try json("/api/nudges/\(id)", ["action": action])
        let reply: Nudges = try await send(request, body: body, timeout: 40)
        return reply.nudges
    }

    /// A few lines for a meeting about to start, from what the desktop kept about it and the
    /// people in it. Empty when it kept nothing.
    func prep(title: String, start: Date, people: [String]) async throws -> [String] {
        struct Asked: Encodable, Sendable { let title: String; let start: String; let people: [String] }
        var request = try request("/api/prep", method: "POST")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let body = try JSONEncoder().encode(Asked(title: title, start: ISO8601DateFormatter.relay.string(from: start), people: people))
        let reply: [String: [String]] = try await send(request, body: body, timeout: 60)
        return reply["lines"] ?? []
    }

    func meetings() async throws -> [MeetingRow] {
        let reply: [String: [MeetingRow]] = try await send(request("/api/meetings"), timeout: 20)
        return reply["meetings"] ?? []
    }

    func meeting(_ id: String) async throws -> Meeting {
        try await send(request("/api/meetings/\(id)"), timeout: 20)
    }

    func startMeeting(title: String, ambient: Bool = false) async throws -> Meeting {
        let (request, body) = try json("/api/meetings", ambient ? ["title": title, "kind": "ambient"] : ["title": title])
        return try await send(request, body: body, timeout: 20)
    }

    /// One piece of a meeting, as a WAV file of what the glasses heard, with when it began. Sent
    /// twice, it is in the transcript once.
    func upload(_ audio: Data, to id: String, seq: Int, notes: Bool, at: Date? = nil) async throws -> ChunkResult {
        var query = [URLQueryItem(name: "seq", value: String(seq)), URLQueryItem(name: "notes", value: notes ? "1" : "0"),
                     URLQueryItem(name: "clip", value: "\(id)-\(seq)")]
        if let at { query.append(URLQueryItem(name: "at", value: ISO8601DateFormatter.relay.string(from: at))) }
        var request = try request("/api/meetings/\(id)/audio", query: query, method: "POST")
        request.setValue("audio/wav", forHTTPHeaderField: "Content-Type")
        return try await send(request, body: PackedSound.packed(audio), timeout: 300)
    }

    /// Sound the glasses kept while the phone was away, as a WAV file, with when it was recorded.
    /// The desktop puts it into the day's transcript where it belongs in time and does nothing
    /// else about it: no card, no answer, no reminder.
    /// `own` says where in it the wearer was speaking, by the glasses (`GlassesAudio.ownQuery`).
    /// `clip` is Lens's name for a sentence that may have reached the desktop already.
    func uploadLate(_ audio: Data, to id: String, at: Date, known: Bool = false, own: String? = nil, clip: String? = nil) async throws -> ChunkResult {
        var query = [URLQueryItem(name: "at", value: ISO8601DateFormatter.relay.string(from: at)),
                     URLQueryItem(name: "late", value: "1"), URLQueryItem(name: "notes", value: "0")]
        if let clip { query.append(URLQueryItem(name: "clip", value: clip)) }
        if known { query.append(URLQueryItem(name: "known", value: "1")) }
        query += GlassesAudio.ownItems(own)
        query += await MediaHere.query(audio)
        var request = try request("/api/meetings/\(id)/audio", query: query, method: "POST")
        request.setValue("audio/wav", forHTTPHeaderField: "Content-Type")
        return try await send(request, body: PackedSound.packed(audio), timeout: 300)
    }

    /// Ends the meeting and has the relay write the summary. Can take a minute or two for a long meeting.
    /// `at` is when it ended, for one whose last pieces went only afterwards.
    func finish(_ id: String, at: Date? = nil) async throws -> Meeting {
        let query = at.map { [URLQueryItem(name: "at", value: ISO8601DateFormatter.relay.string(from: $0))] } ?? []
        return try await send(request("/api/meetings/\(id)/finish", query: query, method: "POST"), body: Data(), timeout: 600)
    }

    func vocabulary() async throws -> [String] {
        let reply: [String: [String]] = try await send(request("/api/vocabulary"), timeout: 20)
        return reply["terms"] ?? []
    }

    func saveVocabulary(_ terms: [String]) async throws -> [String] {
        var request = try request("/api/vocabulary", method: "PUT")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let reply: [String: [String]] = try await send(request, body: try JSONEncoder().encode(["terms": terms]), timeout: 20)
        return reply["terms"] ?? []
    }

    func saveReminders(_ items: [ReminderItem]) async throws {
        var request = try request("/api/reminders", method: "PUT")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let _: [String: Int] = try await send(request, body: try JSONEncoder().encode(["items": items]), timeout: 20)
    }

    /// Replaces the phone's dashboard feed on the desktop. Returns how many calendar entries were kept.
    func saveDashboard(_ feed: DashboardFeedBody) async throws -> Int {
        var request = try request("/api/dashboard", method: "PUT")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let reply: [String: Int] = try await send(request, body: try JSONEncoder().encode(feed), timeout: 20)
        return reply["events"] ?? 0
    }

    // MARK: For the glasses

    private func pane(_ pane: String, _ action: String) -> String {
        // The request builder percent-encodes the path; encoding here as well sent "%253A" for ":".
        "/api/agents/\(pane)/\(action)"
    }

    /// The dashboard, the agents and the latest meetings in one answer, or word that nothing in it is
    /// different. An older relay gives the dashboard alone, without a mark.
    func glance() async throws -> GlanceFeed {
        let from = base.absoluteString, both = [URLQueryItem(name: "with", value: "agents,recent")]
        let mark = GlanceMemory.shared.mark(from: from).map { [URLQueryItem(name: "mark", value: $0)] } ?? []
        let answer: GlanceFeed = try await send(request("/api/glance", query: both + mark), timeout: 20)
        if let feed = GlanceMemory.shared.take(answer, from: from) { return feed }
        let whole: GlanceFeed = try await send(request("/api/glance", query: both), timeout: 20)
        return GlanceMemory.shared.take(whole, from: from) ?? whole
    }

    /// Whether the relay has Herdr, whether that runs, whether it has Orca, and how many agents are in
    /// both. Numbers only. An older relay says nothing of Orca.
    struct AgentsState: Decodable, Sendable, Equatable {
        let herdr: Bool
        let orca: Bool?
        let running: Bool
        let agents: Int
        let needsYou: Int
        let working: Int
    }

    func agentsState() async throws -> AgentsState { try await send(request("/api/agents/state"), timeout: 20) }

    /// An Orca whose agents the relay shows: the one on its own computer, or one it is paired with.
    struct OrcaServer: Decodable, Sendable, Equatable, Identifiable {
        let id: String
        let name: String
        let local: Bool
        let online: Bool
        let agents: Int
        let needsYou: Int
        let working: Int
    }

    struct OrcaServers: Decodable, Sendable, Equatable {
        let orca: Bool
        let servers: [OrcaServer]
    }

    func orcaServers() async throws -> OrcaServers { try await send(request("/api/agents/servers"), timeout: 30) }

    /// Pairs the relay's Orca with another one. `link` lets whoever has it in, so it is not kept here.
    func addOrcaServer(name: String, link: String) async throws -> OrcaServers {
        let (request, body) = try json("/api/agents/servers", ["name": name, "link": link])
        return try await send(request, body: body, timeout: 75)
    }

    func removeOrcaServer(_ id: String) async throws -> OrcaServers {
        try await send(request("/api/agents/servers/\(id)", method: "DELETE"), timeout: 75)
    }

    func agents() async throws -> [AgentInfo] {
        struct Reply: Decodable, Sendable { let agents: [AgentInfo] }
        let reply: Reply = try await send(request("/api/agents"), timeout: 20)
        return reply.agents
    }

    func recent() async throws -> [RecentMeeting] {
        let reply: [String: [RecentMeeting]] = try await send(request("/api/recent"), timeout: 20)
        return reply["meetings"] ?? []
    }

    /// Its own to-dos, and those ticked off there lately, which an older relay does not tell.
    func todos() async throws -> (open: [RelayTodos.Todo], done: [RelayTodos.Todo]) {
        struct Row: Decodable, Sendable {
            let title: String
            let due: String?
            let at: String
            let id: String?
            var todo: RelayTodos.Todo? { RemindersBridge.date(at).map { .init(title: title, due: due, at: $0, id: id) } }
        }
        struct Reply: Decodable, Sendable {
            let todos: [Row]
            let done: [Row]?
        }
        let reply: Reply = try await send(request("/api/todos"), timeout: 20)
        return (reply.todos.compactMap(\.todo), (reply.done ?? []).compactMap(\.todo))
    }

    /// Put one on its list, or back on it.
    func addTodo(_ title: String, due: String?) async throws {
        struct Reply: Decodable, Sendable {
            struct Todo: Decodable, Sendable { let title: String }
            let todo: Todo
        }
        let (request, body) = try json("/api/todos", ["title": title, "due": due ?? ""])
        let _: Reply = try await send(request, body: body, timeout: 20)
    }

    /// Take one off without its being done. Nothing but an id of the relay's own goes into the address: `/api/todos` alone clears the list.
    func removeTodo(_ id: String) async throws {
        guard id.utf8.count == 16, id.allSatisfy(\.isHexDigit) else { throw RelayError.server(404, "") }
        let _: [String: Int] = try await send(request("/api/todos/\(id)", method: "DELETE"), timeout: 20)
    }

    func todoDone(_ title: String) async throws {
        let (request, body) = try json("/api/todos/done", ["title": title])
        let _: [String: Int] = try await send(request, body: body, timeout: 20)
    }

    /// A short account of what the agent last said. The desktop writes it, which can take a while.
    /// When the agent is waiting on the wearer, `needs` is what for, as the desktop read it from the
    /// agent's screen. A desktop that does not send it is one whose agents are answered there.
    func agentSummary(_ pane: String) async throws -> AgentSummary {
        struct Reply: Decodable, Sendable {
            let summary: String?
            let needs: AgentNeeds?
            enum Keys: String, CodingKey { case summary, needs }
            // A `needs` of a shape this app does not know is none, not a summary that cannot be read.
            init(from decoder: any Decoder) throws {
                let parts = try decoder.container(keyedBy: Keys.self)
                summary = try? parts.decodeIfPresent(String.self, forKey: .summary)
                needs = try? parts.decodeIfPresent(AgentNeeds.self, forKey: .needs)
            }
        }
        let reply: Reply = try await send(request(self.pane(pane, "reply")), timeout: 90)
        return AgentSummary(text: reply.summary ?? "", needs: reply.needs)
    }

    /// Answer what the agent is waiting on. `mark` names what was asked; the desktop answers 409
    /// with the reason when the agent's screen no longer shows that, and nothing is sent to it.
    func agentAnswer(_ pane: String, choice: String, mark: String) async throws {
        // The desktop calls the mark the prompt's `id`, and reads it back as `prompt`.
        let (request, body) = try json(self.pane(pane, "reply"), ["choice": choice, "prompt": mark])
        let _: Accepted = try await send(request, body: body, timeout: 30)
    }

    /// Whatever the desktop says once it has taken something: nothing in it is needed.
    private struct Accepted: Decodable, Sendable {}

    struct RoadLine: Decodable, Sendable {
        let kind: Int
        /// Whole metres east and north of the position asked about.
        let points: [[Int]]
    }

    /// Street lines around a position, from the road data on the desktop.
    func roads(lat: Double, lon: Double, radius: Int) async throws -> [RoadLine] {
        struct Reply: Decodable, Sendable { let roads: [RoadLine] }
        let query = [
            URLQueryItem(name: "lat", value: String(format: "%.6f", lat)),
            URLQueryItem(name: "lon", value: String(format: "%.6f", lon)),
            URLQueryItem(name: "radius", value: String(radius)),
        ]
        let reply: Reply = try await send(request("/api/roads", query: query), timeout: 15)
        return reply.roads
    }

    /// The agent's terminal window as text.
    func agentOutput(_ pane: String) async throws -> String {
        struct Reply: Decodable, Sendable { let text: String? }
        let reply: Reply = try await send(request(self.pane(pane, "output")), timeout: 30)
        return reply.text ?? ""
    }

    func agentPrompt(_ pane: String, _ text: String) async throws {
        let (request, body) = try json(self.pane(pane, "prompt"), ["text": text])
        let _: [String: Bool] = try await send(request, body: body, timeout: 30)
    }

    /// This phone's own journal of the link and the microphone, kept on the desktop.
    func savePhoneLog(_ log: Data) async throws {
        var request = try request("/api/phone-log", method: "POST")
        request.setValue("text/plain", forHTTPHeaderField: "Content-Type")
        let _: [String: Int] = try await send(request, body: log, timeout: 10)
    }

    func saveGlassesLog(_ log: Data) async throws -> Int {
        var request = try request("/api/glasses-log", method: "POST")
        request.setValue("text/plain", forHTTPHeaderField: "Content-Type")
        let reply: [String: Int] = try await send(request, body: log, timeout: 60)
        return reply["bytes"] ?? 0
    }

    func transcribe(_ audio: Data, type: String = "audio/mp4") async throws -> String {
        var request = try request("/api/transcribe", method: "POST")
        request.setValue(type, forHTTPHeaderField: "Content-Type")
        let reply: [String: String] = try await send(request, body: audio, timeout: 120)
        return reply["text"] ?? ""
    }

    struct Translation: Decodable, Sendable {
        /// One screen of the glasses' Translate page: `top` bright, `under` dim beneath it.
        struct Card: Decodable, Sendable {
            let top: String
            let under: String
        }

        let heard: String
        let english: String
        /// Asked how to say it: which language the sentence was in ("en" is the wearer's own),
        /// and for the wearer's own its rendering as written, how to say it, what it means, and
        /// the screens the glasses show of it. All absent from a desktop that does not know how.
        var spoken: String?
        var native: String?
        var say: String?
        var gloss: String?
        var cards: [Card]?
        /// With the pair left to the desktop: the conversation's other language by name, once it
        /// is known; `hint` when the wearer spoke first and it is not; `command` when the wearer
        /// named it aloud; `theirs` for somebody else's English, shown as heard.
        var pair: String?
        var hint: String?
        var command: Bool?
        var theirs: Bool?
        /// The words alone, with the translation still being made: the number to ask for it by.
        var pending: String?
        /// How long it took there, in milliseconds.
        var ms: Took?
        struct Took: Decodable, Sendable {
            var heard: Int?
            var translated: Int?
        }
    }

    /// A finished sentence is answered twice by a relay that can: its words, for `heard`, and then the
    /// whole. An older one does not know `early` and answers once.
    func translate(_ audio: Data, _ how: Translating, heard: @escaping @Sendable (String) -> Void) async throws -> Translation {
        let (from, partial, say, session, own) = (how.from, how.partial, how.say, how.session, how.own)
        var query = [URLQueryItem(name: "from", value: from)]
        if !partial {
            query.append(URLQueryItem(name: "early", value: "1"))
            if let waited = how.waited { query.append(URLQueryItem(name: "waited", value: "\(waited)")) }
            if let shown = how.shown { query.append(URLQueryItem(name: "shown", value: "\(shown)")) }
        }
        if partial { query.append(URLQueryItem(name: "partial", value: "1")) }
        if say { query.append(URLQueryItem(name: "say", value: "1")) }
        if from == "auto", let session {
            query.append(URLQueryItem(name: "two", value: "1"))
            query.append(URLQueryItem(name: "session", value: session))
        }
        // Not the pickup's marks: who says which half of a conversation is settled as it was.
        query += GlassesAudio.ownItems(own).prefix(1)
        var request = try request("/api/translate", query: query, method: "POST")
        request.setValue("audio/wav", forHTTPHeaderField: "Content-Type")
        // A draft is replaced within the second, so one that has not come by then is not waited for.
        let first: Translation = try await send(request, body: audio, timeout: partial ? 4 : 30)
        guard let pending = first.pending else { return first }
        heard(first.heard)
        return try await send(self.request("/api/translate/rest/\(pending)"), timeout: 30)
    }

    /// What the desktop made of one sentence while cards are on. `kind` is "card", "task" or
    /// "reminder" when there is a card. `pending` names work still going on, a look-up on the web
    /// or a reminder being written, whose result `proactiveLater` fetches.
    struct Proactive: Decodable, Sendable {
        var heard: String?
        var card: String?
        var kind: String?
        var pending: String?
        /// With `pending`: the talk it is about is still going on, and ends in so many ms if nobody speaks. There is
        /// nothing to fetch before.
        var askIn: Int?
        /// The ids of the card, `pushes`, `reminders` and `timers`, in that order (`HandedOver`).
        var ids: [String]?
        /// The sentence went into the all-day transcript, so its audio need not be sent again.
        var kept: Bool?
        var pushes: [String]?
        var reminders: [ReminderItem]?
        /// Timers asked for by "Hey Claude" since the last sentence.
        var timers: [TimerSaid]?
        /// Who said it, or "" when the desktop did not know the voice.
        var speaker: String?
        /// Left out on purpose: only named voices are wanted and this was not one.
        var ignored: Bool?
        /// The wake phrase was in it. An older relay says so only in `pushes`.
        var call: Call?

        struct Call: Decodable, Sendable {
            /// What was asked, or "" when nothing came after the phrase yet.
            var question: String
            /// The line in `pushes` that says the same.
            var said: String
        }
    }

    /// One finished sentence, for a card if it calls for one. `meeting` is the all-day listening
    /// session under way, which then keeps the sentence as part of the day. `known` has the
    /// desktop leave out anything not said by a named voice.
    /// `own` says where in it the wearer was speaking, by the glasses (`GlassesAudio.ownQuery`).
    func proactive(_ audio: Data, meeting: String?, known: Bool = false, own: String? = nil) async throws -> Proactive {
        try await proactive(audio, meeting: meeting, known: known, own: own, clip: nil)
    }

    /// The same with Lens's name for the sentence, so that it is kept once if it has to go again.
    /// `waited` is how long after the last sound the sentence was taken for finished, and `box` how long the last box for the
    /// wake phrase took, both in milliseconds and for the relay's log only.
    func proactive(_ audio: Data, meeting: String?, known: Bool, own: String?, clip: String?, waited: Int? = nil, box: Int? = nil) async throws -> Proactive {
        var query = meeting.map { [URLQueryItem(name: "meeting", value: $0)] } ?? []
        if let clip { query.append(URLQueryItem(name: "clip", value: clip)) }
        if known { query.append(URLQueryItem(name: "known", value: "1")) }
        if let waited { query.append(URLQueryItem(name: "waited", value: "\(waited)")) }
        if let box { query.append(URLQueryItem(name: "box", value: "\(box)")) }
        query += GlassesAudio.ownItems(own)
        query += await MediaHere.query(audio)
        return try await handed(PackedSound.packed(audio), timeout: 20) { got in
            var request = try request("/api/proactive", query: query + [got], method: "POST")
            request.setValue("audio/wav", forHTTPHeaderField: "Content-Type")
            return request
        }
    }

    /// Whether a sentence still being said begins with the wake phrase, and whether it is worth asking again a little later.
    struct Opening: Decodable, Sendable {
        let called: Bool
        let more: Bool
    }

    func opening(_ audio: Data, paused: Bool) async throws -> Opening {
        var request = try request("/api/wake", query: paused ? [URLQueryItem(name: "quiet", value: "1")] : [], method: "POST")
        request.setValue("audio/wav", forHTTPHeaderField: "Content-Type")
        // The whole sentence is on its way by then, and says the same.
        return try await send(request, body: PackedSound.packed(audio), timeout: 3)
    }

    /// A request whose reply hands things over: it says what Lens has had, and only what is new comes out of it.
    private func handed(_ body: Data? = nil, timeout: TimeInterval, _ request: (URLQueryItem) throws -> URLRequest) async throws -> Proactive {
        let got = await HandedOver.shared.toSay
        var reply: Proactive = try await send(request(HandedOver.query(got)), body: body, timeout: timeout)
        await HandedOver.shared.said(got)
        await HandedOver.shared.fresh(reply.ids, card: &reply.card, pushes: &reply.pushes, reminders: &reply.reminders, timers: &reply.timers)
        return reply
    }

    /// The rest of a sentence's reply, once the desktop has it. It waits there, not here.
    func proactiveLater(_ id: String) async throws -> Proactive {
        try await handed(timeout: 40) { try request("/api/proactive/later/\(id)", query: [$0]) }
    }

    /// Listening was paused: the desktop makes no card of the talk under way. `id` is any number it gave.
    func stopTurn(_ id: String) async throws {
        let _: [String: Bool] = try await send(request("/api/proactive/later/\(id)", method: "DELETE"), timeout: 5)
    }

    // MARK: Voices

    /// The voices the desktop knows, named people first.
    func voices() async throws -> VoiceList {
        try await send(request("/api/voices"), timeout: 20)
    }

    /// Teach the desktop a voice from 10 to 40 seconds of it, as a 16 kHz mono WAV file. With
    /// `id` the sample is added to a voice it already has.
    func enrolVoice(_ audio: Data, name: String, me: Bool, id: String? = nil) async throws -> VoiceEnrolment {
        var query = [URLQueryItem(name: "name", value: name)]
        if me { query.append(URLQueryItem(name: "me", value: "1")) }
        if let id { query.append(URLQueryItem(name: "id", value: id)) }
        var request = try request("/api/voices/enrol", query: query, method: "POST")
        request.setValue("audio/wav", forHTTPHeaderField: "Content-Type")
        return try await send(request, body: audio, timeout: 120)
    }

    private struct VoiceChange: Encodable, Sendable {
        var name: String?
        var me: Bool?
        var mergeInto: String?
    }

    /// Rename a voice, say whose it is, or fold it into another person's.
    func updateVoice(_ id: String, name: String? = nil, me: Bool? = nil, mergeInto: String? = nil) async throws -> Voice {
        struct Reply: Decodable, Sendable { let voice: Voice }
        var request = try request("/api/voices/\(id)", method: "PUT")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let body = try JSONEncoder().encode(VoiceChange(name: name, me: me, mergeInto: mergeInto))
        let reply: Reply = try await send(request, body: body, timeout: 20)
        return reply.voice
    }

    func deleteVoice(_ id: String) async throws {
        let _: [String: Bool] = try await send(request("/api/voices/\(id)", method: "DELETE"), timeout: 20)
    }

    struct FirmwarePackageInfo: Decodable, Sendable {
        struct Member: Decodable, Sendable {
            let name: String
            let size: Int
            let sha256: String
        }
        let name: String
        let sha256: String
        let size: Int
        let version: String
        let members: [Member]
    }

    /// The audited firmware package on the desktop: what it is and the files in it.
    func firmwarePackage() async throws -> FirmwarePackageInfo {
        try await send(request("/api/glasses/firmware/package"), timeout: 60)
    }

    /// One file of the firmware package, as bytes.
    /// The io-local build on the desktop that glasses already running io-local can be given.
    struct IoLocalUpdate: Decodable, Sendable, Equatable {
        let version: String
        let size: Int
        let sha256: String
        let crc32: UInt32
    }

    func ioLocalUpdate() async throws -> IoLocalUpdate {
        try await send(try request("/api/glasses/firmware/update"))
    }

    func ioLocalPayload() async throws -> Data {
        var request = try request("/api/glasses/firmware/update/payload")
        request.timeoutInterval = 120
        let (data, response) = try await RelayCall.data(for: request, in: Self.session)
        guard let http = response as? HTTPURLResponse, http.statusCode == 200 else {
            throw RelayError.server((response as? HTTPURLResponse)?.statusCode ?? 0, "Your relay did not hand over the update.")
        }
        return data
    }

    /// The hosted apps the owner has built on the desktop.
    func hostedApps() async throws -> [HostedApps.OnDesktop] {
        let answer: [String: [HostedApps.OnDesktop]] = try await send(try request("/api/hosted-apps"), timeout: 20)
        return answer["apps"] ?? []
    }

    func hostedApp(_ name: String) async throws -> Data {
        let (data, response) = try await RelayCall.data(for: try request("/api/hosted-apps/\(name)"), in: Self.session)
        guard let http = response as? HTTPURLResponse, http.statusCode == 200 else {
            throw RelayError.server((response as? HTTPURLResponse)?.statusCode ?? 0, "Your relay did not hand over \(name).")
        }
        return data
    }

    func firmwareMember(_ name: String) async throws -> Data {
        var request = try request("/api/glasses/firmware/package/\(name)")
        request.timeoutInterval = 300
        let (data, response) = try await RelayCall.data(for: request, in: Self.session)
        guard let http = response as? HTTPURLResponse, http.statusCode == 200 else {
            throw RelayError.server((response as? HTTPURLResponse)?.statusCode ?? 0, "Your relay did not hand over \(name).")
        }
        return data
    }

    /// Has the desktop drop its own Bluetooth connection to the glasses, so this phone can have it.
    func releaseGlasses() async throws {
        let _: [String: Bool] = try await send(request("/api/glasses/release", method: "POST"), body: Data(), timeout: 10)
    }

    func delete(_ id: String) async throws {
        let _: [String: Bool] = try await send(request("/api/meetings/\(id)", method: "DELETE"), timeout: 20)
    }
}
