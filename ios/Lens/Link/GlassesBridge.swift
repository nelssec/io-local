import Foundation

// MARK: What the bridge needs from the rest of the app

struct GlanceFeed: Decodable, Sendable {
    struct Todo: Decodable, Sendable {
        var title: String
        var due: String?
        /// The same in a word or two: "overdue 2h", "3:00 PM", "tmrw".
        var dueShort: String?
        /// Of Apple Reminders: which one it is, and its tag (`ReminderBook.tag`). The relay's have neither.
        var reminder: String?
        var tag: UInt32?
    }
    /// A timed calendar entry today.
    struct Entry: Decodable, Sendable {
        var title: String
        var start: String
        var end: String
        /// When to set off to be there on time, where the drive is known.
        var leaveBy: String?
    }
    struct Rain: Decodable, Sendable {
        var at: String
        var bars: String
    }
    var agenda: [Entry]?
    var rain: Rain?
    var sunset: String?
    /// The town the weather is for.
    var place: String?
    var nextReminder: String?
    var nextEvent: String?
    var weather: String?
    var recentTitle: String?
    var recentSummary: String?
    var recentAt: String?
    var recording: Bool?
    /// The desktop would like the glasses' own log read and sent to it.
    var wantLog: Bool?
    var title: String?
    var ambient: Bool?
    var started: String?
    var todos: [Todo]?
    var todoCount: Int?
    var meetingsToday: Int?
    var lastAt: String?
    var lastQuestion: String?
    var lastAnswer: String?
    var note: String?
    var noteAt: String?
    var heard: String?
    /// Whether the relay has the program that runs coding agents, not whether any runs now. Nil from a
    /// relay that does not say yet: the glasses are then told nothing and keep what they were told.
    var hasAgents: Bool?
    /// The agents and the latest meetings, from a relay that gives all of it in one answer; it has
    /// a `mark` then. A list it could not get is missing.
    var agentList: [AgentInfo]?
    var recentMeetings: [RecentMeeting]?
    var mark: String?
    /// Nothing is different from what was given under this mark.
    var same: Bool?
    /// When the phone looked at the weather, and when it last sent its calendar.
    struct Told: Decodable, Sendable {
        var weather: String?
        var calendar: String?
    }
    var told: Told?
}

struct AgentInfo: Decodable, Sendable, Equatable {
    var pane: String
    var status: String?
    var title: String?
    var folder: String?
    var agent: String?
    /// The name of the computer it runs on. An older relay does not say it of every agent.
    var server: String?

    var name: String { [title, folder, agent].compactMap { $0 }.first { !$0.isEmpty } ?? "agent" }
}

struct RecentMeeting: Decodable, Sendable {
    var title: String
    var when: String?
    var summary: String?
    var actions: String?
}

/// What an agent is waiting on the wearer for, as the desktop read it from its terminal. Every
/// part may be missing: a desktop that says less is still understood.
struct AgentNeeds: Decodable, Sendable, Equatable {
    /// The command or question itself.
    var text: String?
    /// The answers that can be given: some of `yes`, `no`, `stop`, `continue`.
    var options: [String]?
    var kind: String?
    /// Names this asking. It goes back with the answer, and the desktop refuses an answer whose
    /// mark is no longer the one on the agent's screen.
    var mark: String?
}

extension AgentNeeds {
    private enum Keys: String, CodingKey { case text, options, kind, mark, id }

    /// Each part by itself, so one the desktop words differently or leaves out costs only that
    /// part. The mark has been called `id` as well.
    init(from decoder: any Decoder) throws {
        let parts = try decoder.container(keyedBy: Keys.self)
        text = try? parts.decodeIfPresent(String.self, forKey: .text)
        options = try? parts.decodeIfPresent([String].self, forKey: .options)
        kind = try? parts.decodeIfPresent(String.self, forKey: .kind)
        mark = (try? parts.decodeIfPresent(String.self, forKey: .mark)) ?? (try? parts.decodeIfPresent(String.self, forKey: .id))
    }
}

/// What an agent last said and, when it is waiting on the wearer, what for.
struct AgentSummary: Sendable, Equatable {
    var text: String
    var needs: AgentNeeds?
}

/// The desktop, as the glasses need it.
protocol GlassesBackend: Sendable {
    func glance() async throws -> GlanceFeed
    func agents() async throws -> [AgentInfo]
    func recent() async throws -> [RecentMeeting]
    func todoDone(title: String) async throws
    /// The same for one of either list, and for one known only by its tag, which was ticked off while the
    /// phone was away. `known` is the one of that tag on the glasses' list, if it is on it.
    func todoDone(_ todo: GlanceFeed.Todo) async throws
    func todoLate(tag: UInt32, known: GlanceFeed.Todo?) async throws
    /// Make a to-do of one added on the glasses. They forget it once this returns. Told of the same one again it is still one.
    func todoAdd(tag: UInt32, at: Int, made: Date) async throws
    /// What the phone has itself of the day; nil when all of it is the relay's to say.
    func lists() async -> DayLists?
    /// The data cards of the dashboards, after fetching what is due (`DataCards`); nil where there are none.
    func cards() async -> DataCards.Wire?
    /// A short account of what the agent in `pane` last said.
    func agentSummary(pane: String) async throws -> AgentSummary
    /// Answer what the agent is waiting on: `choice` is one of `GlassesWire.answers`, `mark` the
    /// one that came with what it asked. Throws what the desktop said if that has changed.
    func agentAnswer(pane: String, choice: String, mark: String) async throws
    /// The agent's terminal window as text.
    func agentOutput(pane: String) async throws -> String
    func agentPrompt(pane: String, text: String) async throws
    /// `after` is the conversation it goes on, oldest first; empty when it begins one.
    func ask(_ question: String, after: [AskTurn]) async throws -> String
    /// Keep a moment marked on the glasses. They forget it once this returns, so it has to be on the disk by then.
    /// Told of the same `id` again, or of the same time, it is still one mark.
    func mark(id: String, at: Date) async throws
    /// The ready replies to a message, and sending one: what became of it, in words for the glasses.
    func replies() async -> [String]
    func reply(_ reply: WaitingReply) async -> String
}

extension GlassesBackend {
    func todoDone(_ todo: GlanceFeed.Todo) async throws { try await todoDone(title: todo.title) }
    func todoLate(tag: UInt32, known: GlanceFeed.Todo?) async throws {
        // On no list any more: somebody was before.
        if let known { try await todoDone(known) }
    }
    func todoAdd(tag: UInt32, at: Int, made: Date) async throws { throw RNLink.Failure("Nothing can be added here.") }
    func lists() async -> DayLists? { nil }
    func replies() async -> [String] { [] }
    func reply(_ reply: WaitingReply) async -> String { "Not sent." }
    func cards() async -> DataCards.Wire? { nil }
}

/// What is heard, as the glasses' apps need it: a prompt, a translation, a pause.
protocol GlassesVoice: Sendable {
    /// Listen until the speaker pauses or `stop()` is called, and return what was said, or "" when no
    /// words could be made of it. Throws `SpokenPrompt.Nobody` when nobody spoke. One that is still
    /// going on is called off by the next.
    func listen(_ told: @escaping @Sendable (Hearing) -> Void) async throws -> String
    /// Whether the glasses are listening all day, now.
    func listens() async -> Bool
    /// End `listen()` now; it returns what was said so far.
    func stop() async
    /// End `listen()` now; it throws `CancellationError`.
    func cancel() async
    /// Translate speech until `stopTranslating()`; `line` gets each thing to show.
    func startTranslating(line: @escaping @Sendable (TranslatedLine) -> Void) async throws
    func stopTranslating() async
    /// Keep and send nothing that is heard for this many minutes; 0 ends that now. The bridge is
    /// told the outcome with `.pause(until:)`, as it is when the pause is set on the phone.
    func pauseListening(minutes: Int) async
}

// MARK: The bridge

/// Keeps the dashboard on the glasses up to date and does what the wearer asks from it.
///
/// Everything that touches the glasses happens in `run()`, one event at a time, so rows of a list
/// are never interleaved with anything else. Slow work (the desktop, the microphone) runs beside it
/// and comes back as an event.
actor GlassesBridge {
    enum Event: Sendable {
        case action(GlassesWire.Action)
        /// Time went by: look for news if it is worth a request (`RefreshPace`).
        case refresh
        /// Fetch from the desktop now and send what changed.
        case fetch
        case fetched(Snapshot)
        /// What the phone has itself, ahead of the relay's answer.
        case lists(DayLists?)
        /// The data cards as they are now. Sent when one was fetched since, or was set up differently.
        case cards(DataCards.Wire)
        /// The to-do with this tag is dealt with, or could not be.
        case ticked(UInt32, done: Bool)
        /// The to-do the glasses added at this time of theirs is in Reminders, or could not be put there.
        case added(Int, done: Bool)
        case agentSummary(pane: String, summary: AgentSummary)
        case agentOutput(String)
        /// The driving screen: a new frame from the navigator, or `.off` when the route ends.
        case nav(NavFrame)
        /// The apps whose phone notifications the glasses show (see `NotifyApps.rows`).
        case notify([String])
        case heard(String, token: Int)
        /// What a search for a place found (`NearText`).
        case near(String, token: Int)
        /// How listening for what `heard` will bring is getting on.
        case hearing(Hearing, token: Int)
        case answer(question: String, answer: String, token: Int)
        /// No answer comes to the question sent under this token, and why, where that is worth saying.
        case unanswered(String?, token: Int)
        case translation(TranslatedLine)
        /// Time to show the words of a translation that were held back (`LinePace`).
        case translationDue
        /// Show a line on the glasses for a few seconds, then fetch again.
        case note(String)
        case voiceIdle(token: Int)
        /// The wearer did not cancel in time: send what was heard.
        case sendUnlessCancelled(token: Int)
        case clearNote(token: Int)
        /// One line for the glasses' Live page: something just heard, or a card that came up by itself.
        /// `onGlasses` is called when the glasses have it.
        case live(kind: GlassesWire.LiveKind, text: String, onGlasses: (@Sendable () -> Void)? = nil)
        /// Until when the phone keeps and sends nothing it hears, or nil when it is listening.
        case pause(until: Date?)
        /// Tell the glasses the time again: the phone's clock or its time zone was changed, or an hour went by.
        case clock
        /// The timers running on the phone, whenever one starts, ends or is cancelled.
        case timers([GlassesWire.Timer])
        /// The desktop took an answer to what the agent in `pane` asked under `mark`.
        case answeredAgent(pane: String, mark: String)
        /// The desktop does not answer (`away`), and whether Lens keeps what is said meanwhile. The
        /// wearer has been told of it by whoever says this.
        case relay(away: Bool, kept: Bool)
        /// What became of the reply chosen from the menu with this number.
        case replied(tag: Int, String)
    }

    struct Snapshot: Sendable {
        var glance: GlanceFeed?
        var agents: [AgentInfo]?
        var recent: [RecentMeeting]?
        var problem: String?
    }

    private enum Target: Sendable {
        case ask
        case agent(AgentInfo)
        /// A place to look for, from the Navigation page.
        case place
    }

    static let quickReplies = ["Yes", "Continue", "No", "Stop"]

    private let session: GlassesSession
    private let backend: any GlassesBackend
    private let voice: any GlassesVoice
    private let now: @Sendable () -> Date
    private let noteTime: Duration
    /// How long after an answer is sent before the agent's screen is read again.
    private let answerSettle: Duration
    /// How long what was heard stays on the glasses before it is sent by itself. `nil` waits for a press.
    private var sendAfter: Duration?
    private static let sendingNotice = "Sending in a moment - turn to cancel"
    private static let talkNotice = "Turn: discard"
    /// On a page that is a conversation what was heard is only shown for this long: enough to see
    /// that it was misheard.
    private let talkAfter: Duration
    /// The longest an answer is waited for with the display on.
    private let answerTime: Duration
    private let talk: AskTalk
    private let sink: AsyncStream<Event>.Continuation
    private let events: AsyncStream<Event>

    /// What the glasses currently hold, so only changes are sent.
    private var sent: [String: String] = [:]
    private var rows: [String: [String]] = [:]
    private var revs: [String: Int] = [:]
    /// The to-dos exactly as they were given, in the order of the rows on the glasses.
    private var todos: [GlanceFeed.Todo] = []
    private var lists: DayLists?
    private var struck = StruckTodos()
    /// Those added on the glasses that are being put in Reminders.
    private var adding: Set<Int> = []
    /// How often the lists were asked for, and whether something changed since the last asking.
    private var asked = 0
    /// The state of the data cards that the glasses were sent.
    private var cardsSent: String?
    private var askAgain = false
    private var agents: [AgentInfo] = []
    private var summaries: [String: String] = [:]
    private var nav = NavFrame.off
    private var notifyApps: [String] = []
    private var target: Target?
    private var draft = ""
    private var voiceToken = 0
    private var noteToken = 0
    /// What was said is being listened for under `voiceToken`.
    private var gathering = false
    /// How the question being asked came about.
    private var how = AskTalk.How.once
    /// The question sent and not yet answered.
    private var waiting: Int?
    private var questions = 0
    /// The feed still has the answer from before the one just shown: the one given at `staleAt`.
    private var stale = false
    private var staleAt: String?
    private var stopAsked: ContinuousClock.Instant?
    private var translating = false
    private var linePace = LinePace()
    private var fetching = false
    /// The number of the next line for the Live page.
    private var liveSeq = 0
    private var pauseUntil: Date?
    private var timers: [GlassesWire.Timer] = []
    /// What each agent is waiting on, by pane, with the number the glasses know it by.
    private var needs: [String: (asked: AgentNeeds, tag: Int)] = [:]
    private var needsTag = 0
    /// The mark of what each agent was last answered, so the same asking is not offered twice.
    private var answered: [String: String] = [:]
    /// The agent the wearer has open.
    private var openPane: String?
    private var pace = RefreshPace()
    /// What the desktop last gave, for the top line while it does not answer.
    private var lastGlance: GlanceFeed?
    /// The desktop does not answer, and the wearer was told; what is said meanwhile is kept, or is not.
    private var away = false
    private var losing = false
    /// The glasses' microphone is open for all-day listening, as last looked at.
    private var listens = false
    /// When the glasses were last told how old things are.
    private var freshAt: Date?
    /// The reply menu that is open on the glasses: its number, and what it offers.
    private var replyMenu: (tag: Int, replies: [String])?
    private let phone: @Sendable () async -> PhoneState?
    private var told: PhoneState.Told?
    /// Told which page that lives on the position the glasses have in front, and of a press there (`Travel.page`).
    private let mapPage: @Sendable (Int, Int) -> Void
    /// Looks for a place close by, and says what the glasses are to show (`NearbyPlaces`).
    private let findPlaces: @Sendable (String) async -> String

    init(
        session: GlassesSession, backend: any GlassesBackend, voice: any GlassesVoice,
        noteTime: Duration = .seconds(6), sendAfter: Duration? = .seconds(3), answerSettle: Duration = .seconds(2),
        talk: AskTalk = AskTalk(), talkAfter: Duration = .milliseconds(1500), answerTime: Duration = .seconds(60),
        now: @escaping @Sendable () -> Date = { Date() },
        phone: @escaping @Sendable () async -> PhoneState? = { await PhoneState.now() },
        mapPage: @escaping @Sendable (Int, Int) -> Void = { _, _ in },
        findPlaces: @escaping @Sendable (String) async -> String = { NearText.nothing($0) }
    ) {
        self.findPlaces = findPlaces
        self.mapPage = mapPage
        self.phone = phone
        self.session = session
        self.backend = backend
        self.voice = voice
        self.noteTime = noteTime
        self.answerSettle = answerSettle
        self.sendAfter = sendAfter
        (self.talk, self.talkAfter, self.answerTime) = (talk, talkAfter, answerTime)
        self.now = now
        (events, sink) = AsyncStream.makeStream(of: Event.self)
    }

    func setSendAfter(_ time: Duration?) {
        sendAfter = time
    }

    nonisolated func post(_ event: Event) {
        sink.yield(event)
    }

    /// Sign in, set the glasses up, then serve them until the link drops. Throws why it ended.
    /// `ready` is called once the glasses have accepted the sign-in.
    func run(battery: Int = 100, charging: Bool = false, ready: @Sendable () async -> Void = {}) async throws {
        try await session.signIn()
        try await session.setClock(now())
        try await session.setPhoneState(battery: battery, charging: charging)
        told = .init(state: .init(battery: battery, charging: charging), at: now(), clock: now(), offset: TimeZone.current.secondsFromGMT(for: now()))
        pace.use(.now)
        try await greet()
        await ready()
        let actions = session.actions
        let forward = Task { [sink] in
            for await action in actions { sink.yield(.action(action)) }
            sink.finish()
        }
        defer { forward.cancel() }
        post(.fetch)
        for await event in events {
            try await handle(event)
        }
        LinkJournal.note("the link to the glasses ended\(translating ? " while translating" : "")")
        await voice.cancel()
        await voice.stopTranslating()
        throw RNLink.Failure("The glasses disconnected.")
    }

    /// Put the glasses in a known state: nothing half-said left over from before.
    private func greet() async throws {
        sent.removeAll()
        cardsSent = nil
        lookAtCards()
        rows.removeAll()
        stale = false
        try await put(.quickReplies, Self.quickReplies.joined(separator: GlassesWire.separator), raw: true)
        try await put(.voice, GlassesWire.Voice.idle.rawValue)
        try await put(.draft, "")
        try await put(.status, "")
        try await sendPause()
        try await sendTimers()
        try await sendNav()
        // Always sent again: glasses that restarted have forgotten it, and it is what makes
        // them ask the phone to secure the link.
        try await put(.notifyApp, notifyApps, force: true)
    }

    /// Beside the rest: an address may take its time to answer. One look at a time is `DataCards`' to see to.
    private func lookAtCards() {
        Task { [backend, sink] in if let cards = await backend.cards() { sink.yield(.cards(cards)) } }
    }

    private var paused: Bool { pauseUntil.map { $0 > now() } ?? false }

    private func sendPause() async throws {
        try await put(.pause, GlassesWire.pause(until: pauseUntil, now: now()), raw: true)
    }

    /// Told whole each time: the glasses drop a timer that is no longer named. They count down
    /// from what is left as this is sent, so it is worked out now and not when the timer began.
    private func sendTimers() async throws {
        try await session.put(.timers, GlassesWire.timers(timers, now: now()))
    }

    /// The pose goes first so the map never turns under an old position; the words last, because
    /// they are what switches the driving screen on.
    private func sendNav() async throws {
        if nav.text.isEmpty {
            try await put(.nav, "", raw: true)
            return
        }
        if let bends = nav.bends {
            try await put(.navAhead, bends, raw: true)
            try await put(.nav, nav.text, raw: true)
            return
        }
        if IdleMap.isMap(nav) {
            // Without a position the words say why, and the streets stay on the glasses for when there is one.
            if !nav.pose.isEmpty {
                try await put(.navRoute, "", raw: true)
                try await put(.navMarks, nav.marks, raw: true)
                try await put(.navRoad, nav.roads, meanwhile: (.navPose, nav.pose))
            }
            try await put(.navPose, nav.pose, raw: true)
            try await put(.nav, nav.text, raw: true)
            return
        }
        try await put(.navPose, nav.pose, raw: true)
        try await put(.navRoute, nav.route, raw: true)
        try await put(.navMarks, nav.marks, raw: true)
        try await put(.navRoad, nav.roads)
        try await put(.nav, nav.text, raw: true)
    }

    // MARK: Sending only what changed

    private func put(_ field: GlassesWire.Field, _ value: String, along: TranslatedLine.Along = .finished, raw: Bool = false, always: Bool = false) async throws {
        let value = raw ? value : GlassesWire.text(value, bytes: field.capacity)
        // The same words, finished now, are something else to the glasses.
        let whole = along == .finished ? value : "\(along.rawValue)\(GlassesWire.separator)\(value)"
        guard always || sent[field.rawValue] != whole else { return }
        try await session.put(field, value, along: along)
        sent[field.rawValue] = whole
    }

    private func nextRev(_ list: GlassesWire.List) -> Int {
        let rev = (revs[list.rawValue] ?? 0) % 255 + 1
        revs[list.rawValue] = rev
        return rev
    }

    /// Replace a list on the glasses if it differs from what they hold. Returns whether it was sent.
    /// `meanwhile` goes after the first of several rows: the glasses draw no map until the last is there, so
    /// new streets and the place on them come up together.
    @discardableResult
    private func put(
        _ list: GlassesWire.List, _ wanted: [String], force: Bool = false, meanwhile: (GlassesWire.Field, String)? = nil
    ) async throws -> Bool {
        let wanted = Array(wanted.prefix(list.capacity))
        guard force || rows[list.rawValue] != wanted else { return false }
        let rev = nextRev(list)
        if wanted.isEmpty {
            try await session.put(row: list.rawValue, index: 0, count: 0, rev: rev, "")
        }
        for (index, row) in wanted.enumerated() {
            try await session.put(row: list.rawValue, index: index, count: wanted.count, rev: rev, row)
            if index == 0, wanted.count > 1, let meanwhile { try await put(meanwhile.0, meanwhile.1, raw: true) }
        }
        rows[list.rawValue] = wanted
        return true
    }

    private func row(_ parts: [(String, Int)]) -> String {
        parts.map { GlassesWire.text($0.0, bytes: $0.1) }.joined(separator: GlassesWire.separator)
    }

    private func note(_ text: String) async throws {
        try await put(.status, text)
        noteToken += 1
        let token = noteToken, time = noteTime
        Task { [sink] in
            try? await Task.sleep(for: time)
            sink.yield(.clearNote(token: token))
        }
    }

    private func clearSendingNotice() async throws {
        if [Self.sendingNotice, Self.talkNotice].contains(sent[GlassesWire.Field.status.rawValue]) { try await put(.status, "") }
    }

    private func setVoice(_ voice: GlassesWire.Voice) async throws {
        try await put(.voice, voice.rawValue)
    }

    /// Where the answer is. Not said over something else that has begun since.
    private func setReply(_ voice: GlassesWire.Voice) async throws {
        if sent[GlassesWire.Field.voice.rawValue] == GlassesWire.Voice.asking.rawValue { try await setVoice(voice) }
    }

    // MARK: Events

    private func handle(_ event: Event) async throws {
        switch event {
        case .action(let action):
            try await act(action)
        case .clock:
            try await session.setClock(now())
            told?.clock = now()
            told?.offset = TimeZone.current.secondsFromGMT(for: now())
        case .refresh:
            try await tellPhone()
            // What nobody goes on with is not kept.
            _ = talk.turns(at: now())
            listens = await voice.listens()
            if let lastGlance { try await put(.mode, mode(lastGlance)) }
            lookAtCards()
            if pace.due(.now) { post(.fetch) }
        case .fetch:
            guard !fetching else {
                askAgain = true
                return
            }
            fetching = true
            askAgain = false
            asked += 1
            pace.ask(.now)
            Task { [backend, sink] in
                // The phone's own first: the relay may take its time, or not be there.
                sink.yield(.lists(await backend.lists()))
                var snapshot = Snapshot()
                do {
                    snapshot.glance = try await backend.glance()
                } catch {
                    snapshot.problem = "Can't reach your relay."
                }
                if let all = snapshot.glance, all.mark != nil {
                    // One answer had all of it.
                    snapshot.agents = all.agentList
                    snapshot.recent = all.recentMeetings
                } else if snapshot.problem == nil {
                    // Agents come from Herdr and meetings from disk; either can be missing without the rest failing.
                    snapshot.agents = try? await backend.agents()
                    snapshot.recent = try? await backend.recent()
                }
                sink.yield(.fetched(snapshot))
            }
        case .fetched(let snapshot):
            fetching = false
            try await show(snapshot)
            if askAgain { post(.fetch) }
        case .lists(let lists):
            self.lists = lists
            try await show(lists)
        case .cards(let cards):
            guard cards.state != cardsSent else { return }
            try await put(.dataCards, cards.text, raw: true, always: true)
            cardsSent = cards.state
        case .ticked(let tag, let done):
            if done { struck.dealtWith(tag, asked: asked) } else { struck.failed(tag) }
            post(done ? .fetch : .note("Couldn't mark that done. It is back on the list."))
        case .added(let at, let done):
            adding.remove(at)
            // Otherwise the glasses keep it, and tell of it again with the next list or the next connection.
            guard done else { return LinkJournal.note("a to-do added on the glasses could not be put in Reminders yet") }
            try await session.put(.todoAdded, String(at))
            post(.fetch)
        case .agentSummary(let pane, let summary):
            summaries[pane] = summary.text
            // Only something that can be named in the answer, and has not been answered already.
            if let asked = summary.needs, let mark = asked.mark, !mark.isEmpty, !(asked.text ?? "").isEmpty, answered[pane] != mark {
                needsTag = (needsTag + 1) % 64
                needs[pane] = (asked, needsTag)
            } else {
                needs[pane] = nil
            }
            try await sendSummary(pane)
        case .answeredAgent(let pane, let mark):
            answered[pane] = mark
        case .pause(let until):
            pauseUntil = until
            try await sendPause()
            // The top line says what Lens is doing, and that has just changed.
            post(.fetch)
        case .relay(let away, let kept):
            self.away = away
            losing = away && !kept
            if let lastGlance { try await put(.mode, mode(lastGlance)) }
            // Back again: what there is of news now.
            if !away { post(.fetch) }
        case .replied(let tag, let words):
            try await session.put(.replied, GlassesWire.replied(tag: tag, words))
        case .timers(let running):
            timers = running
            try await sendTimers()
        case .nav(let frame):
            nav = frame
            try await sendNav()
        case .notify(let apps):
            notifyApps = apps
            try await put(.notifyApp, apps)
        case .agentOutput(let text):
            let lines = GlassesWire.lines(text)
            try await put(.agentOutput, lines.isEmpty ? ["Nothing in its window."] : lines, force: true)
        case .hearing(let hearing, let token):
            guard token == voiceToken else { return }
            if hearing == .over { gathering = false }
            try await setVoice(hearing == .open ? .listening : .thinking)
        case .heard(let text, let token):
            guard token == voiceToken else { return }
            gathering = false
            if case .place? = target { return try await lookFor(NearText.wanted(text), token: token) }
            draft = GlassesWire.text(text, bytes: GlassesWire.Field.draft.capacity)
            if draft.isEmpty {
                target = nil
                try await note("Couldn't make out the words. Press to try again.")
            }
            try await put(.draft, draft)
            try await setVoice(.idle)
            // In a conversation it always goes by itself; otherwise only if that is how it is set.
            var talking = false
            if case .ask = target { talking = how != .once && (sendAfter != nil || !talk.turns(at: now()).isEmpty) }
            if !draft.isEmpty, let sendAfter = talking ? talkAfter : sendAfter {
                // No press needed: it goes by itself unless the crown is turned first.
                noteToken += 1
                try await put(.status, talking ? Self.talkNotice : Self.sendingNotice)
                Task { [sink] in
                    try? await Task.sleep(for: sendAfter)
                    sink.yield(.sendUnlessCancelled(token: token))
                }
            }
        case .near(let text, let token):
            // Another search, or anything else said since, goes first.
            guard token == voiceToken else { return }
            try await put(.navNear, text, raw: true)
        case .sendUnlessCancelled(let token):
            guard token == voiceToken, !draft.isEmpty else { return }
            try await act(GlassesWire.Action(kind: .sendDraft, index: 0, rev: 0, arg: 0))
        case .voiceIdle(let token):
            guard token == voiceToken else { return }
            gathering = false
            target = nil
            try await setVoice(.idle)
        case .answer(let question, let answer, let token):
            guard token == waiting else { return }
            waiting = nil
            talk.add(AskTurn(question: question, answer: answer), at: now())
            (stale, staleAt) = (true, lastGlance?.lastAt)
            try await put(.lastQuestion, question)
            try await put(.lastAnswer, answer)
            try await put(.status, "")
            try await setReply(.answered)
        case .unanswered(let why, let token):
            guard token == waiting else { return }
            waiting = nil
            stale = false
            try await setReply(.idle)
            if let why { post(.note(why)) }
        case .translation(let line):
            guard translating else { return }
            let next = linePace.take(line, at: .now)
            if let line = next.show { try await show(line) }
            if let wait = next.wait {
                Task { [sink] in
                    try? await Task.sleep(for: wait)
                    sink.yield(.translationDue)
                }
            }
        case .translationDue:
            guard translating, let line = linePace.due(at: .now) else { return }
            try await show(line)
        case .note(let text):
            try await note(text)
            post(.fetch)
        case .clearNote(let token):
            guard token == noteToken else { return }
            try await put(.status, "")
        case .live(let kind, let text, let onGlasses):
            try await sendLive(kind, text)
            onGlasses?()
        }
    }

    private func show(_ line: TranslatedLine) async throws {
        if let english = line.english { try await put(.translation, english, along: line.englishIs) }
        if let heard = line.heard { try await put(.heard, heard, along: line.heardIs) }
        linePace.shown(at: .now)
        line.onGlasses?()
    }

    /// Add to the Live page. Only the new line goes over the link: the glasses keep the last few
    /// minutes themselves, which is what lets them rewind without asking the phone.
    private func sendLive(_ kind: GlassesWire.LiveKind, _ text: String) async throws {
        let time = Calendar.current.dateComponents([.hour, .minute, .second], from: now())
        let seconds = (time.hour ?? 0) * 3600 + (time.minute ?? 0) * 60 + (time.second ?? 0)
        let boxed = kind == .called || kind == .asked
        for (index, words) in (boxed ? [GlassesWire.text(text, bytes: GlassesWire.liveBytes)] : GlassesWire.liveLines(text, kind: kind)).enumerated() {
            let kind = GlassesWire.liveKind(kind, line: index)
            try await session.put(.live, GlassesWire.live(seq: liveSeq, kind: kind, seconds: seconds, words: words))
            liveSeq = (liveSeq + 1) % 256
        }
    }

    private func show(_ snapshot: Snapshot) async throws {
        if let problem = snapshot.problem {
            // The top line's time goes on, or it stops saying that Lens listens when words are lost.
            if let lastGlance { try await put(.mode, mode(lastGlance)) }
            // Said once, not at every try.
            if !away {
                away = true
                try await note(problem)
            }
            // The phone's own lists are read all the same, and are as they are now.
            return try await tellAges(nil, agents: false)
        }
        away = false
        losing = false
        if let given = snapshot.glance {
            lastGlance = given
            let glance = lists?.over(given) ?? given
            let current = snapshot.agents ?? agents
            listens = await voice.listens()
            try await put(.mode, mode(glance))
            try await put(.tally, tally(glance))
            try await put(.highlight, highlight(glance))
            try await put(.agents, agentLine(current))
            // Sent when it changes and once after each connection, as every field here is.
            if let has = glance.hasAgents { try await put(.hasAgents, has ? "1" : "0", raw: true) }
            try await put(.weather, GlassesWire.weather(glance.weather ?? ""), raw: true)
            try await showEvents(glance.nextEvent, glance.agenda)
            try await put(.rain, glance.rain.flatMap { rain in GlassesWire.minute(rain.at).map { "\($0) \(rain.bars)" } } ?? "", raw: true)
            try await put(.place, (glance.weather ?? "").isEmpty ? "" : glance.place ?? "")
            try await put(.sun, GlassesWire.minute(glance.sunset ?? "").map(String.init) ?? "", raw: true)
            if !translating {
                try await put(.heard, glance.recording == true ? (glance.heard ?? "") : "")
            }
            // Asked for before the last answer was given, it has the one before that.
            if waiting == nil, !stale || given.lastAt != staleAt {
                stale = false
                try await put(.lastQuestion, glance.lastQuestion ?? "")
                try await put(.lastAnswer, glance.lastAnswer ?? "")
            }
            try await showTodos(glance.nextReminder, glance.todos)
        }
        if let recent = snapshot.recent {
            let list = Array(recent.prefix(GlassesWire.List.meeting.capacity))
            if try await put(.meeting, list.map { row([($0.when ?? "", 24), ($0.title, 64), ($0.summary ?? "", 240)]) }) {
                let rev = revs[GlassesWire.List.meeting.rawValue] ?? 0
                for (index, meeting) in list.enumerated() {
                    let actions = GlassesWire.text(meeting.actions ?? "", bytes: 240)
                    if !actions.isEmpty {
                        try await session.put(row: "meetingActions", index: index, count: list.count, rev: rev, actions)
                    }
                }
            }
        }
        if let list = snapshot.agents.map({ Array($0.prefix(GlassesWire.List.agent.capacity)) }) {
            // An agent that stopped or started waiting is no longer asking what it asked before.
            for agent in list where agents.first(where: { $0.pane == agent.pane })?.status != agent.status {
                needs[agent.pane] = nil
                if agent.pane == openPane, agents.contains(where: { $0.pane == agent.pane }) { readSummary(agent) }
            }
            agents = list
            if try await put(.agent, list.map { row([($0.status ?? "", 12), ($0.name, 48), ($0.server ?? "", GlassesWire.serverBytes)]) }) {
                // The glasses drop what an agent said when its row changes hands; send what is known again.
                for agent in list where summaries[agent.pane] != nil {
                    try await sendSummary(agent.pane)
                }
            }
        }
        if let glance = snapshot.glance { try await tellAges(glance, agents: snapshot.agents != nil) }
    }

    /// Tells the glasses how old each thing on them is, so that they can mark what may no longer be
    /// so. Of what the desktop knows only after it has answered: when it does not, they count on. The calendar and the
    /// to-dos are the phone's own where it gives them (`DayLists`), and then as new as this look, or as old as they were.
    private func tellAges(_ glance: GlanceFeed?, agents: Bool) async throws {
        if let freshAt, abs(now().timeIntervalSince(freshAt)) < 240 { return }
        guard glance != nil || lists?.agenda != nil || lists?.todos != nil else { return }
        let minutes = { (stamp: String?) -> Int in
            guard let stamp, !stamp.isEmpty else { return 0 }
            let age = self.age(stamp)
            return age.isFinite ? min(max(0, Int(age / 60)), 60_000) : 0
        }
        try await put(.fresh, GlassesWire.fresh(
            weather: (glance?.weather ?? "").isEmpty ? nil : minutes(glance?.told?.weather),
            calendar: lists?.agenda != nil ? (lists?.staleCalendar == "" ? 0 : nil) : glance.map { minutes($0.told?.calendar) },
            todos: lists?.todos != nil ? (lists?.staleTodos == "" ? 0 : nil) : glance == nil ? nil : 0, agents: agents ? 0 : nil, battery: told.map { max(0, Int(now().timeIntervalSince($0.at) / 60)) }), raw: true, always: true)
        freshAt = now()
    }

    /// The phone's battery and clock, again when they have moved.
    private func tellPhone() async throws {
        guard var told else { return }
        let time = now(), offset = TimeZone.current.secondsFromGMT(for: time)
        if told.wantsClock(at: time, offset: offset) {
            try await session.setClock(time)
            (told.clock, told.offset) = (time, offset)
        }
        if let state = await phone(), told.wantsState(state, at: time) {
            try await session.setPhoneState(battery: state.battery, charging: state.charging)
            (told.state, told.at) = (state, time)
        }
        self.told = told
    }

    /// The phone's own part of the day, before or without the relay's.
    private func show(_ lists: DayLists?) async throws {
        try await put(.stale, GlassesWire.stale(calendar: lists?.staleCalendar ?? "", todos: lists?.staleTodos ?? ""), raw: true)
        if let agenda = lists?.agenda { try await showEvents(lists?.nextEvent, agenda) }
        try await put(.eventPlace, GlassesWire.place(lists?.place), raw: true)
        try await put(.todoQuick, lists?.quick?.wire ?? "", raw: true)
        if let todos = lists?.todos { try await showTodos(lists?.nextReminder, todos) }
    }

    private func showEvents(_ next: String?, _ agenda: [GlanceFeed.Entry]?) async throws {
        try await put(.nextEvent, next ?? "")
        try await put(.agenda, GlassesWire.agenda(agenda ?? []), raw: true)
    }

    private func showTodos(_ next: String?, _ all: [GlanceFeed.Todo]?) async throws {
        let list = Array(struck.strip(all ?? [], asked: asked).prefix(GlassesWire.List.todo.capacity))
        try await put(.nextReminder, next ?? "")
        try await put(.todo, list.map(row))
        todos = list
    }

    /// One known by the tag of another cannot be told from it, so neither is given one.
    private func row(_ todo: GlanceFeed.Todo) -> String {
        row([(todo.title, 80), (todo.dueShort ?? todo.due ?? "", 24)]) + GlassesWire.separator + String(format: "%06x", todo.known)
    }

    private func sendSummary(_ pane: String) async throws {
        guard let index = agents.firstIndex(where: { $0.pane == pane }), let text = summaries[pane] else { return }
        let rev = revs[GlassesWire.List.agent.rawValue] ?? 0
        try await session.put(row: "agentReply", index: index, count: agents.count, rev: rev, GlassesWire.text(text, bytes: 300))
        // Sent every time, empty when it is waiting on nothing: the glasses start its page afresh.
        let asked = needs[pane].map { GlassesWire.needs(tag: $0.tag, options: $0.asked.options ?? [], words: $0.asked.text ?? "") } ?? ""
        // (On older firmware the agent's page is as it was, and answers go as prompts.)
        try await session.put(row: GlassesWire.agentNeeds, index: index, count: agents.count, rev: rev, asked)
    }

    /// Ask the desktop what the agent last said and what it is waiting on.
    private func readSummary(_ agent: AgentInfo) {
        Task { [backend, sink] in
            let summary = (try? await backend.agentSummary(pane: agent.pane)) ?? AgentSummary(text: "Couldn't read what it said.")
            sink.yield(.agentSummary(pane: agent.pane, summary: summary))
        }
    }

    // MARK: What the wearer did

    private func act(_ action: GlassesWire.Action) async throws {
        // Said every 20 seconds, and nothing the dashboard needs news for.
        if action.kind == .map { return mapPage(action.arg, action.index) }
        if action.kind != .refresh {
            LinkJournal.note("the glasses asked: \(action.kind.rawValue) \(action.arg)\(translating ? " (translating)" : "")")
        }
        pace.use(.now)
        switch action.kind {
        case .refresh:
            // The app on the glasses was opened, perhaps after a restart: assume they hold nothing.
            let wasTranslating = translating
            // But for what they save: that is told again only at a connection.
            let hasAgents = sent[GlassesWire.Field.hasAgents.rawValue]
            try await greet()
            sent[GlassesWire.Field.hasAgents.rawValue] = hasAgents
            for list in [GlassesWire.List.todo, .meeting, .agent] { rows[list.rawValue] = nil }
            if wasTranslating { try await setVoice(.translating) }
            freshAt = nil
            post(.fetch)

        case .map: break

        case .todoDone:
            guard action.rev == revs[GlassesWire.List.todo.rawValue], todos.indices.contains(action.index) else {
                // Aimed at a list the glasses no longer have. Send the current one and let them press again.
                return try await resendTodos()
            }
            let todo = todos.remove(at: action.index)
            struck.strike(todo.known)
            // The glasses took the row off already and wait for a fresh list before acting again.
            try await put(.todo, todos.map(row), force: true)
            Task { [backend, sink] in
                do {
                    try await backend.todoDone(todo)
                    sink.yield(.ticked(todo.known, done: true))
                } catch {
                    sink.yield(.ticked(todo.known, done: false))
                }
            }

        case .todoLate:
            let tag = action.tag
            let known = todos.first { $0.known == tag }
            todos.removeAll { $0.known == tag }
            struck.strike(tag)
            // The list is the answer they wait for before they tell of the next one.
            try await put(.todo, todos.map(row), force: true)
            Task { [backend, sink] in
                do {
                    try await backend.todoLate(tag: tag, known: known)
                    sink.yield(.ticked(tag, done: true))
                } catch {
                    sink.yield(.ticked(tag, done: false))
                }
            }

        case .todoAdd:
            guard let mark = GlassesMark(action), adding.insert(mark.at).inserted else { return }
            let tag = action.tag, made = mark.made(received: now())
            Task { [backend, sink] in
                do {
                    try await backend.todoAdd(tag: tag, at: mark.at, made: made)
                    sink.yield(.added(mark.at, done: true))
                } catch {
                    sink.yield(.added(mark.at, done: false))
                }
            }

        case .agentOpen:
            guard let agent = agent(action) else { return }
            openPane = agent.pane
            // What it was waiting on when last looked at may not be what it is waiting on now:
            // nothing is offered to answer until the desktop has read its screen again.
            needs[agent.pane] = nil
            if summaries[agent.pane] != nil { try await sendSummary(agent.pane) }
            readSummary(agent)
            // Its whole window too, for the Output screen. The glasses show the last one until this lands.
            try await put(.agentOutput, [], force: true)
            Task { [backend, sink] in
                sink.yield(.agentOutput((try? await backend.agentOutput(pane: agent.pane)) ?? "Couldn't read its window."))
            }

        case .agentReply:
            guard let agent = agent(action), Self.quickReplies.indices.contains(action.arg) else { return }
            prompt(agent, Self.quickReplies[action.arg])

        case .approve:
            guard let agent = agent(action) else { return }
            let tag = action.arg >> 2
            let choice = GlassesWire.answers[action.arg & 3]
            // The answer is to what the glasses were showing, and to nothing else.
            guard let held = needs[agent.pane], held.tag == tag, let mark = held.asked.mark,
                  (held.asked.options ?? []).contains(choice) else {
                try await note("That has changed. Read it again.")
                return readSummary(agent)
            }
            // One answer to one asking: a second press finds nothing to answer.
            needs[agent.pane] = nil
            Task { [backend, sink, answerSettle] in
                do {
                    try await backend.agentAnswer(pane: agent.pane, choice: choice, mark: mark)
                    sink.yield(.answeredAgent(pane: agent.pane, mark: mark))
                    sink.yield(.note("Sent \(choice) to \(agent.name)."))
                    // A moment for the agent to move on before its screen is read again.
                    try? await Task.sleep(for: answerSettle)
                } catch {
                    // The desktop says why: what was asked changed, or it could not tell which key answers it.
                    if let words = RelayCall.problem(error) { sink.yield(.note(words)) }
                }
                // Either way, what it is waiting on now.
                let summary = (try? await backend.agentSummary(pane: agent.pane)) ?? AgentSummary(text: "Couldn't read what it said.")
                sink.yield(.agentSummary(pane: agent.pane, summary: summary))
            }

        case .mark:
            guard let mark = GlassesMark(action) else { return }
            do {
                try await backend.mark(id: "glasses-\(mark.at)", at: mark.made(received: now()))
            } catch {
                // The glasses keep it, and tell of it again with the next mark or the next connection.
                return LinkJournal.note("a marked moment could not be kept on this phone yet")
            }
            try await session.put(.marked, String(mark.at))

        case .replyOpen:
            let replies = await backend.replies()
            replyMenu = (action.arg, replies)
            if replies.isEmpty {
                try await session.put(.replied, GlassesWire.replied(tag: action.arg, "There are no ready replies. Add some in Lens."))
            } else {
                try await session.put(.replies, GlassesWire.replies(tag: action.arg, replies))
            }

        case .reply:
            // One reply to one menu, and only what was on it.
            guard let menu = replyMenu, menu.tag == action.arg, menu.replies.indices.contains(action.index), let sender = action.sender else {
                return try await session.put(.replied, GlassesWire.replied(tag: action.arg, "Not sent. Choose it again."))
            }
            replyMenu = nil
            let reply = WaitingReply(to: sender, text: menu.replies[action.index])
            Task { [backend, sink] in sink.yield(.replied(tag: action.arg, await backend.reply(reply))) }

        case .pause:
            let minutes = action.arg
            Task { [voice] in await voice.pauseListening(minutes: minutes) }

        case .listen:
            let how = action.arg == 0 ? AskTalk.How(rawValue: action.index) ?? .spoken : .once
            // Pressed twice before the glasses had heard that it listens: it does.
            if gathering, how != .afresh { return }
            if action.arg == 0 {
                target = .ask
                waiting = nil
            } else if action.arg == 2 {
                target = .place
                try await put(.navNear, "", raw: true)
            } else if let agent = agent(action) {
                target = .agent(agent)
            } else {
                return
            }
            self.how = how
            if how == .afresh { talk.forget() }
            if translating {
                // Leaving Translate asks once, which is not enough to stop it (below). This is.
                translating = false
                stopAsked = nil
                await voice.stopTranslating()
            }
            draft = ""
            try await put(.draft, "")
            // Nothing from before is left in the way of what comes now.
            noteToken += 1
            try await put(.status, "")
            voiceToken += 1
            gathering = true
            let token = voiceToken
            try await setVoice(how == .once ? .listening : .starting)
            Task { [voice, sink] in
                do {
                    sink.yield(.heard(try await voice.listen { sink.yield(.hearing($0, token: token)) }, token: token))
                } catch is CancellationError {
                    sink.yield(.voiceIdle(token: token))
                } catch is SpokenPrompt.Nobody where how == .follow {
                    // The wearer had nothing more to say: the answer stays, and nothing is made of it.
                    sink.yield(.voiceIdle(token: token))
                } catch {
                    sink.yield(.voiceIdle(token: token))
                    if let words = RelayCall.problem(error) { sink.yield(.note(words)) }
                }
            }

        case .stopListening:
            guard sent[GlassesWire.Field.voice.rawValue] == GlassesWire.Voice.listening.rawValue else { return }
            try await setVoice(.thinking)
            Task { [voice] in await voice.stop() }

        case .discardDraft:
            voiceToken += 1
            gathering = false
            // With nothing being said, it is the answer that is no longer wanted.
            if target == nil, waiting != nil {
                waiting = nil
                // The page has the answer before it again.
                post(.fetch)
            }
            draft = ""
            target = nil
            Task { [voice] in await voice.cancel() }
            try await put(.draft, "")
            try await clearSendingNotice()
            try await setVoice(translating ? .translating : .idle)

        case .sendDraft:
            guard !draft.isEmpty, let target else {
                return try await put(.draft, "")
            }
            let text = draft
            draft = ""
            self.target = nil
            // A timer still waiting to send this now finds nothing to send.
            voiceToken += 1
            try await put(.draft, "")
            try await clearSendingNotice()
            switch target {
            case .agent(let agent):
                prompt(agent, text)
            case .place: break
            case .ask:
                questions += 1
                let token = questions
                waiting = token
                let turns = talk.turns(at: now())
                if how == .once {
                    try await put(.status, "Thinking...")
                } else {
                    try await put(.lastQuestion, text)
                    try await put(.lastAnswer, "")
                    try await setVoice(.asking)
                }
                Task { [backend, sink] in
                    do {
                        let answer = try await backend.ask(text, after: turns)
                        sink.yield(answer.isEmpty ? .unanswered("No answer came. Press to ask again.", token: token) : .answer(question: text, answer: answer, token: token))
                    } catch {
                        sink.yield(.unanswered(RelayCall.problem(error), token: token))
                    }
                }
                Task { [sink, answerTime] in
                    try? await Task.sleep(for: answerTime)
                    sink.yield(.unanswered("No answer came. Press to ask again.", token: token))
                }
            }

        case .translate:
            if action.arg == 1, !translating {
                do {
                    linePace.forget()
                    try await voice.startTranslating { [sink] line in sink.yield(.translation(line)) }
                    translating = true
                    try await put(.translation, "")
                    try await setVoice(.translating)
                } catch {
                    try await note(error.localizedDescription)
                }
            } else if action.arg == 0, translating {
                // The glasses also ask this when they take a jolt for a tap on the temple, which
                // pressing the crown itself can cause. So stopping takes two asks close together:
                // a second press. One alone is ignored and translation carries on.
                let now = ContinuousClock.now
                guard let asked = stopAsked, now - asked < .seconds(4) else {
                    stopAsked = now
                    LinkJournal.note("one ask to stop translating: ignored unless repeated")
                    return
                }
                stopAsked = nil
                translating = false
                await voice.stopTranslating()
                try await setVoice(.idle)
                post(.fetch)
            }
        }
    }

    /// Nothing is asked first: a wrong word costs a look at the list, and no more.
    private func lookFor(_ wanted: String, token: Int) async throws {
        target = nil
        try await put(.navNear, wanted.isEmpty ? NearText.unheard : NearText.looking(wanted), raw: true)
        try await setVoice(.idle)
        guard !wanted.isEmpty else { return }
        Task { [findPlaces, sink] in sink.yield(.near(await findPlaces(wanted), token: token)) }
    }

    private func agent(_ action: GlassesWire.Action) -> AgentInfo? {
        guard action.rev == revs[GlassesWire.List.agent.rawValue], agents.indices.contains(action.index) else { return nil }
        return agents[action.index]
    }

    private func resendTodos() async throws {
        try await put(.todo, rows[GlassesWire.List.todo.rawValue] ?? [], force: true)
    }

    private func prompt(_ agent: AgentInfo, _ text: String) {
        Task { [backend, sink] in
            do {
                try await backend.agentPrompt(pane: agent.pane, text: text)
                sink.yield(.note("Sent to \(agent.name)."))
            } catch {
                if let words = RelayCall.problem(error) { sink.yield(.note(words)) }
            }
        }
    }

    // MARK: The dashboard's lines

    private func age(_ stamp: String?) -> TimeInterval {
        guard let stamp, !stamp.isEmpty else { return .infinity }
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        guard let date = formatter.date(from: stamp) ?? ISO8601DateFormatter().date(from: stamp) else { return .infinity }
        return now().timeIntervalSince(date)
    }

    private func span(_ seconds: TimeInterval) -> String {
        let minutes = seconds.isFinite ? max(0, Int(seconds / 60)) : 0
        return minutes < 60 ? "\(minutes)m" : "\(minutes / 60)h \(minutes % 60)m"
    }

    private func mode(_ glance: GlanceFeed) -> String {
        // Not "listening" while what is said is lost: the desktop is away and Lens cannot keep it.
        guard !losing else { return "" }
        // The feed knows of a day kept at the relay and of a meeting. With no relay, or before one has begun the
        // day, Lens listens all the same, and the glasses' microphone mark goes by this line.
        guard glance.recording == true else { return listens && !paused ? "LISTENING" : "" }
        let time = span(age(glance.started))
        // Paused, the glasses say so themselves; a meeting recorded by hand goes on and is still named.
        if glance.ambient == true || glance.title == "Listening" { return paused ? "" : "LISTENING \(time)" }
        return "REC \(time) - \(GlassesWire.text(glance.title ?? "Meeting", bytes: 24))"
    }

    private func tally(_ glance: GlanceFeed) -> String {
        let count = glance.todoCount ?? glance.todos?.count ?? 0
        let met = glance.meetingsToday ?? 0
        return "\(count) to-do\(count == 1 ? "" : "s") - \(met) meeting\(met == 1 ? "" : "s") written up today"
    }

    /// The newest thing worth reading, while it is new: a note from the meeting in progress, a meeting
    /// just written up, or an answer just given.
    private func highlight(_ glance: GlanceFeed) -> String {
        if glance.recording == true, let note = glance.note, !note.isEmpty, age(glance.noteAt) < 300 { return note }
        if let title = glance.recentTitle, !title.isEmpty, age(glance.recentAt) < 600 {
            return "Written up: \(title). \(glance.recentSummary ?? "")"
        }
        if let answer = glance.lastAnswer, !answer.isEmpty, age(glance.lastAt) < 600 { return answer }
        return ""
    }

    private func agentLine(_ agents: [AgentInfo]) -> String {
        func count(_ status: String) -> Int { agents.filter { $0.status == status }.count }
        let waiting = agents.filter { $0.status == "blocked" }
        return [
            waiting.count == 1 ? "Needs you: \(waiting[0].name)" : waiting.isEmpty ? "" : "\(waiting.count) agents need you",
            count("done") > 0 ? "\(count("done")) done" : "",
            count("working") > 0 ? "\(count("working")) working" : "",
        ].filter { !$0.isEmpty }.joined(separator: " - ")
    }
}
