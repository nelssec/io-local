import SwiftUI
import WeatherKit

// MARK: Record

struct RecordView: View {
    @Environment(MeetingRecorder.self) private var recorder
    @State private var cards = ProactiveCards.shared
    @State private var pause = ListeningPause.shared
    @State private var timers = Timers.shared
    @AppStorage(RelayAddress.key) private var relayAddress = ""
    @AppStorage(BrainMode.key) private var brain = ""
    /// Lens works on this phone alone: meetings are kept and written up here (`PhoneMeetings`).
    private var alone: Bool { brain == BrainMode.phone.rawValue }

    var body: some View {
        FoldSplit {
            // Open: what is going on, the cards and the control, on the near side of the fold.
            NavigationStack {
                Screen {
                    status(open: true)
                    timersPanel
                    cardsPanel
                }
                .safeAreaInset(edge: .bottom, spacing: 0) { RecordControl() }
                .navigationTitle("Record")
            }
        } main: { open in
            NavigationStack {
                Screen {
                    if open {
                        heardPane
                    } else {
                        status(open: false)
                        timersPanel
                        cardsPanel
                    }
                }
                .task { await VoiceBook.shared.load() }
                .safeAreaInset(edge: .bottom, spacing: 0) { if !open { RecordControl() } }
                .navigationTitle(open ? "Heard" : "Record")
                .toolbar {
                    ToolbarItem(placement: .topBarTrailing) {
                        NavigationLink { AskView() } label: { Label("Ask", systemImage: "sparkles") }
                    }
                }
            }
        }
    }

    /// What Lens is doing now. Open, the write-up that is ready and what was heard are across
    /// the fold, so they are left out here.
    @ViewBuilder
    private func status(open: Bool) -> some View {
        if relayAddress.isEmpty, !alone { Panel { ProblemBanner(text: RelayAddress.missing) } }
        if let problem = recorder.problem, problem != RelayAddress.missing, problem != BrainMode.needsRelay {
            Panel { ProblemBanner(text: problem) }
        }
        switch recorder.phase {
        case .idle where alone, .starting where alone:
            if !open { PhoneMeetingLatest() }
            Panel {
                way("record.circle", "Meeting", "Recorded through your glasses, turned into text on this iPhone, and written up when you stop.")
                Rule()
                way("iphone", "On this phone",
                    "Say \u{201C}\(WakePhrase.shared.spoken)\u{201D} to ask something, set a timer or be reminded. The answer comes up on your glasses.")
            }
            Text("Sound is turned into text on this iPhone, and is deleted once its text is there. \(KeptWords.text) Where text goes: \(PhoneBrain.shared.setup.goes)")
                .font(.footnote).foregroundStyle(Theme.dim).padding(.horizontal, 6)
        case .idle, .starting:
            if !open { finishedLink }
            Panel {
                way("record.circle", "Meeting",
                    "Recorded, transcribed on your own computer and written up with its decisions and action items.")
                Rule()
                way("ear", "All day",
                    "A useful line on your glasses now and then, and what you promise to do goes to Reminders. Say \u{201C}\(WakePhrase.shared.spoken)\u{201D} to ask something.")
            }
            Text("Audio is not kept once your relay has turned it into text. While the relay cannot be reached, it waits on this iPhone or on the glasses. The text is kept on your own computer, which sends it to your AI provider.")
                .font(.footnote).foregroundStyle(Theme.dim).padding(.horizontal, 6)
        case .recording, .finishing:
            running(heardToo: !open)
        }
    }

    /// The meeting just written up, one tap away.
    @ViewBuilder
    private var finishedLink: some View {
        if let meeting = recorder.finished {
            NavigationLink {
                MeetingView(id: meeting.id, loaded: meeting)
            } label: {
                Panel { RowLabel(symbol: "doc.text", title: meeting.title, detail: "The write-up is ready") }
            }
            .buttonStyle(.plain)
        }
    }

    /// The far side of an open phone: what has been heard, newest first so the latest is in
    /// sight without scrolling, and the notes made of a meeting so far.
    @ViewBuilder
    private var heardPane: some View {
        let live = recorder.phase == .recording || recorder.phase == .finishing
        if !live { if alone { PhoneMeetingLatest() } else { finishedLink } }
        if live, !recorder.heard.isEmpty {
            Panel {
                Text("Heard so far").font(Theme.label).foregroundStyle(Theme.dim)
                ForEach(Array(recorder.heard.enumerated().reversed()), id: \.offset) { index, line in
                    Text(line)
                        .font(.callout)
                        .foregroundStyle(index == recorder.heard.count - 1 ? .white : Theme.dim)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.top, 10)
                }
            }
            if !recorder.ambient, recorder.notes.count > 1 {
                GroupName("Notes so far")
                Panel {
                    // The latest is beside the clock; these are the ones before it.
                    ForEach(Array(recorder.notes.dropLast().reversed().enumerated()), id: \.offset) { index, note in
                        if index > 0 { Rule() }
                        Text(note.text).fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        } else {
            Panel {
                Text("Heard so far").font(Theme.label).foregroundStyle(Theme.dim)
                Text(live ? "Nothing yet. Words appear here as they are made out."
                          : "What is said appears here while a meeting records or Lens listens.")
                    .font(.callout).foregroundStyle(Theme.dim).padding(.top, 6)
            }
        }
    }

    private func way(_ symbol: String, _ title: String, _ words: String) -> some View {
        HStack(alignment: .top, spacing: 14) {
            Image(systemName: symbol).font(.title3).foregroundStyle(Theme.signal).frame(width: 28)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 4) {
                Text(title).font(Theme.heading)
                Text(words).font(.callout).foregroundStyle(Theme.dim)
            }
        }
        .accessibilityElement(children: .combine)
    }

    /// The timers running, each with the time left and a way to cancel it. Not there when none is.
    @ViewBuilder
    private var timersPanel: some View {
        if !timers.items.isEmpty {
            GroupName("Timers")
            Panel {
                ForEach(timers.items) { timer in
                    if timer.id != timers.items.first?.id { Rule() }
                    HStack(spacing: 12) {
                        Image(systemName: "timer").font(.title3).foregroundStyle(Theme.signal).frame(width: 28)
                            .accessibilityHidden(true)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(timerInterval: Date()...max(Date(), timer.end), countsDown: true)
                                .font(Theme.readout(.title3))
                            Text(timer.name).font(.footnote).foregroundStyle(Theme.dim)
                        }
                        Spacer()
                        Button("Cancel") { timers.cancel(timer.id) }
                            .buttonStyle(.borderless)
                            .accessibilityLabel("Cancel the \(timer.name) timer")
                    }
                }
            }
        }
    }

    /// Cards that come up by themselves: the switch, and the last one, so it can be seen working
    /// without the glasses on.
    @ViewBuilder
    private var cardsPanel: some View {
        GroupName("Cards")
        Panel {
            Toggle(isOn: Binding(get: { cards.on }, set: { on in if on { cards.switchOn() } else { cards.on = false } })) {
                RowLabel(symbol: "ear", title: "Listen all day",
                         detail: alone ? "Your wake phrase is listened for, and what else is said is let go. On until you switch it off; Pause stops it for a while." : "What is said is kept for your memory, and an answer, a correction or something to do comes up on your glasses. On until you switch it off; Pause stops it for a while.", leads: false)
            }
            Rule()
            if !alone {
                NamedOnlySwitch()
                Rule()
            }
            MediaSwitch()
            Rule()
            WithGlassesSwitch()
            Rule()
            pauseRow
            if cards.on {
                if let problem = cards.problem {
                    Rule()
                    ProblemBanner(text: problem)
                }
                Rule()
                if let card = cards.latest {
                    HStack(spacing: 6) {
                        Text(Self.name(card.kind))
                        Text(card.at, format: .dateTime.hour().minute())
                    }
                    .font(Theme.readout(.footnote))
                    .foregroundStyle(Theme.signal)
                    Text(card.text).padding(.top, 4)
                } else {
                    Text(alone && !PhoneBrain.shared.setup.kept.cards ? "Cards that come up by themselves are off. They are in Settings, This phone." : "No card yet. Most of what is said needs none.").font(.callout).foregroundStyle(Theme.dim)
                }
                Group {
                    if pause.until != nil {
                        Text("Paused. Nothing heard is kept.")
                    } else if relayAddress.isEmpty, !alone {
                        Text("Not listening. It needs the relay.")
                    } else if !cards.listening {
                        Text(cards.problem != nil
                             ? "Not listening."
                             : "Waiting for the microphone. A question or translation on the glasses has it.")
                    } else if let heard = cards.lastHeard {
                        Text("Listening. Last heard something at \(heard, format: .dateTime.hour().minute().second()).")
                    } else {
                        Text("Listening. Carries on with the phone locked.")
                    }
                }
                .font(.footnote)
                .foregroundStyle(Theme.dim)
                .padding(.top, 8)
            }
        }
    }

    /// A pause for a private moment: nothing heard is kept until it ends. Also on the glasses'
    /// menu, and as a shortcut for the Action button.
    @ViewBuilder
    private var pauseRow: some View {
        if let until = pause.until {
            RowLabel(symbol: "pause.circle", title: "Paused until \(until.formatted(date: .omitted, time: .shortened))",
                     detail: "Nothing heard is kept or sent. A meeting you record yourself carries on.\(waits)", leads: false)
            Button("Resume now") { pause.resume() }
                .buttonStyle(QuietButton())
                .padding(.top, 12)
        } else {
            RowLabel(symbol: "pause.circle", title: "A private moment",
                     detail: "Nothing heard is kept or sent until the pause ends. A meeting you record yourself carries on.\(waits)", leads: false)
            Button("Pause for 30 minutes") { pause.pause(minutes: 30) }
                .buttonStyle(QuietButton())
                .padding(.top, 12)
        }
    }

    private var waits: String { alone ? "" : " Sentences heard before the pause that still wait for the relay stay on this iPhone." }

    private static func name(_ kind: GlassesWire.LiveKind) -> String {
        switch kind {
        case .task: "To do"
        case .reminder: "Remember"
        case .card, .heard, .more, .called, .asked: "Card"
        }
    }

    /// While it records: how long for, and what it has made of it so far.
    @ViewBuilder
    private func running(heardToo: Bool) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Label(recorder.ambient ? "Listening" : "Recording", systemImage: "waveform")
                .font(Theme.label)
                .foregroundStyle(Theme.alarm)
            if let started = recorder.startedAt {
                Text(started, style: .timer)
                    .font(.system(size: 68, weight: .light, design: .monospaced))
                    .minimumScaleFactor(0.5)
                    .lineLimit(1)
            }
            Text(recorder.ambient
                 ? "Carries on with the phone locked. Quiet stretches are not sent."
                 : alone ? "Recorded through the glasses' microphone. Carries on with the phone locked. It is turned into text on this iPhone, a stretch at a time."
                 : "Recorded through the glasses' microphone. Carries on with the phone locked. Words appear about every 15 seconds.")
                .font(.footnote)
                .foregroundStyle(Theme.dim)
            if recorder.waitingUploads > 0 {
                Text("\(recorder.waitingUploads) waiting to send").font(Theme.readout(.footnote)).foregroundStyle(Theme.dim)
            }
        }
        .padding(.horizontal, 6)
        .padding(.bottom, 6)
        if let note = recorder.notes.last {
            Panel {
                Text(recorder.ambient ? "Latest line" : "Latest note").font(Theme.label).foregroundStyle(Theme.signal)
                Text(note.text).padding(.top, 6)
            }
        }
        if heardToo, !recorder.heard.isEmpty {
            Panel {
                Text("Heard so far").font(Theme.label).foregroundStyle(Theme.dim)
                Text(recorder.heard.suffix(6).joined(separator: "\n"))
                    .font(.callout)
                    .foregroundStyle(Theme.dim)
                    .padding(.top, 6)
            }
        }
    }
}

/// One round control where a thumb reaches, whatever is on the screen above it. It is its own
/// view so that it starts to beat again wherever it is put when the phone is folded or opened.
private struct RecordControl: View {
    @Environment(MeetingRecorder.self) private var recorder
    @Environment(\.accessibilityReduceMotion) private var still
    @State private var beat = false
    @State private var cards = ProactiveCards.shared
    @AppStorage(RelayAddress.key) private var relayAddress = ""

    var body: some View {
        // All-day listening is not a meeting: the round control starts one over it.
        let on = recorder.phase == .recording && !recorder.ambient
        let busy = recorder.phase == .starting || recorder.phase == .finishing
        return VStack(spacing: 14) {
            Button {
                Task { if on { await recorder.stop() } else { await recorder.start() } }
            } label: {
                ZStack {
                    Circle().strokeBorder((on ? Theme.alarm : Theme.signal).opacity(0.35), lineWidth: 2)
                        .frame(width: 124, height: 124)
                        .scaleEffect(on && beat ? 1.12 : 1)
                        .opacity(on && beat ? 0.2 : 1)
                    Circle().fill(on ? Theme.alarm : Theme.signal).frame(width: 96, height: 96)
                        .shadow(color: (on ? Theme.alarm : Theme.signal).opacity(0.45), radius: 22)
                    if busy {
                        ProgressView().tint(.black)
                    } else {
                        Image(systemName: on ? "stop.fill" : "mic.fill").font(.system(size: 34, weight: .semibold)).foregroundStyle(.black)
                    }
                }
            }
            .buttonStyle(.plain)
            .disabled(busy)
            .accessibilityLabel(on ? "Stop and write up" : "Start meeting")
            Text(busy ? (recorder.phase == .starting ? "Starting" : (recorder.ambient ? "One moment" : "Writing up the meeting"))
                      : (on ? "Stop and write up" : "Start meeting"))
                .font(Theme.heading)
                .accessibilityHidden(true)
            Text(recorder.listeningID != nil ? "Listening all day"
                 : (cards.on ? (BrainMode.isPhone ? "Listening all day" : on ? "Listening comes back after the meeting" : (relayAddress.isEmpty ? "Listening needs the relay" : "Listening is starting")) : "Listening is off"))
                .font(Theme.readout(.footnote))
                .foregroundStyle(recorder.listeningID != nil ? Theme.signal : Theme.dim)
        }
        .padding(.horizontal, 18)
        .padding(.top, 18)
        .padding(.bottom, 10)
        .frame(maxWidth: .infinity)
        // Docked: nothing shows through behind the control. What scrolls fades out just above it.
        .background(Theme.ink.ignoresSafeArea(edges: .bottom))
        .overlay(alignment: .top) {
            LinearGradient(colors: [Theme.ink.opacity(0), Theme.ink], startPoint: .top, endPoint: .bottom)
                .frame(height: 28)
                .offset(y: -28)
                .allowsHitTesting(false)
                .accessibilityHidden(true)
        }
        .onChange(of: on, initial: true) { _, now in
            guard now, !still else {
                beat = false
                return
            }
            withAnimation(.easeInOut(duration: 1.4).repeatForever(autoreverses: true)) { beat = true }
        }
    }
}

// MARK: Ask

struct AskView: View {
    @State private var question = ""
    @State private var answer = ""
    @State private var problem: String?
    @State private var busy = false
    @FocusState private var focused: Bool

    var body: some View {
        Group {
            Form {
                Section {
                    TextField("Ask anything", text: $question, axis: .vertical)
                        .lineLimit(1...5)
                        .focused($focused)
                        .submitLabel(.send)
                        .onSubmit(send)
                    Button(action: send) {
                        if busy { ProgressView().accessibilityLabel("Asking") } else { Text("Ask") }
                    }
                    .disabled(busy || question.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
                if !answer.isEmpty {
                    Section("Answer") {
                        Text(answer).textSelection(.enabled)
                        if let past = MemoryDesk.shared.answer(saying: answer) { NavigationLink("Where this was said") { PastAnswerView(answer: past) } }
                    }
                }
                if let problem {
                    Section { ProblemBanner(text: problem) }
                }
            }
            .onBackdrop()
            .navigationTitle("Ask")
            .navigationBarTitleDisplayMode(.inline)
        }
    }

    private func send() {
        let text = question.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, !busy else { return }
        focused = false
        busy = true
        problem = nil
        Task {
            defer { busy = false }
            do {
                guard let brain = Brain.current else { throw RelayError.badURL }
                answer = try await brain.ask(text)
            } catch {
                problem = RelayCall.problem(error)
            }
        }
    }
}

// MARK: Meetings

struct MeetingsView: View {
    @State private var rows: [MeetingRow] = []
    @State private var problem: String?
    @State private var loaded = false

    var body: some View {
        NavigationStack {
            List {
                if let problem {
                    ProblemBanner(text: problem)
                }
                let meetings = rows.filter { !$0.isListening }
                let listening = rows.filter(\.isListening)
                if !meetings.isEmpty {
                    Section { list(meetings) }
                }
                if !listening.isEmpty {
                    // What all-day listening heard is kept apart, so the meetings are not lost among it.
                    Section("All-day listening") { list(listening) }
                }
            }
            .overlay {
                if loaded, rows.isEmpty, problem == nil || problem == RelayAddress.missing {
                    ContentUnavailableView("No meetings yet", systemImage: "list.bullet.rectangle",
                                           description: Text("Meetings you record appear here, each with its write-up and what was said."))
                }
            }
            .onBackdrop()
            .navigationTitle("Meetings")
            .refreshable { await Task { await load() }.value }
            .task { await load() }
        }
    }

    private func list(_ shown: [MeetingRow]) -> some View {
        ForEach(shown) { row in
            NavigationLink {
                MeetingView(id: row.id, loaded: nil)
            } label: {
                VStack(alignment: .leading, spacing: 3) {
                    Text(row.isListening ? (row.startedDate?.formatted(date: .complete, time: .omitted) ?? row.title) : row.title)
                        .font(row.isListening ? .body : .body.weight(.semibold))
                    Text(subtitle(row)).font(Theme.readout(.caption)).foregroundStyle(Theme.dim)
                }
                .padding(.vertical, 4)
            }
            .listRowBackground(Theme.surface)
        }
        .onDelete { offsets in delete(offsets.map { shown[$0] }) }
    }

    private func subtitle(_ row: MeetingRow) -> String {
        if row.isListening {
            let time = row.startedDate?.formatted(date: .omitted, time: .shortened) ?? row.started
            return row.ended == nil ? "From \(time), still listening" : "From \(time)"
        }
        let when = row.startedDate?.formatted(date: .abbreviated, time: .shortened) ?? row.started
        return row.ended == nil ? "\(when), recording" : when
    }

    private func load() async {
        (problem, loaded) = (nil, false)
        do {
            guard let relay = Relay.current else { throw RelayError.badURL }
            rows = try await relay.meetings()
        } catch {
            // Called off: nothing is known, so nothing is said, "No meetings yet" neither.
            guard let words = RelayCall.problem(error) else { return }
            problem = words
        }
        loaded = true
    }

    private func delete(_ doomed: [MeetingRow]) {
        rows.removeAll { doomed.contains($0) }
        Task {
            for row in doomed { try? await Relay.current?.delete(row.id) }
            await load()
        }
    }
}

struct MeetingView: View {
    let id: String
    @State var loaded: Meeting?
    @State private var problem: String?
    @State private var showTranscript = false

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                if let problem {
                    ProblemBanner(text: problem)
                }
                if let meeting = loaded {
                    if let writeUp = meeting.writeUp, !writeUp.isEmpty {
                        WriteUpView(writeUp: writeUp, segments: meeting.segments)
                        // The relay puts the marked moments at the end of the text, and nowhere else.
                        if let marked = meeting.summary.range(of: "\n## Marked\n") { SummaryText(markdown: String(meeting.summary[marked.lowerBound...])) }
                    } else if meeting.summary.isEmpty {
                        Text(meeting.segments.isEmpty ? "Nothing was heard in this meeting." : "No write-up yet.")
                            .foregroundStyle(.secondary)
                    } else {
                        SummaryText(markdown: meeting.summary)
                    }
                    if !meeting.segments.isEmpty {
                        DisclosureGroup("Transcript", isExpanded: $showTranscript) {
                            Group {
                                if meeting.kind == "ambient" || meeting.heardBy != nil {
                                    HeardTranscript(meeting: meeting) { loaded = $0 }
                                } else {
                                    TranscriptText(segments: meeting.segments)
                                }
                            }
                            .padding(.top, 8)
                        }
                    }
                } else if problem == nil {
                    ProgressView().frame(maxWidth: .infinity)
                }
            }
            .padding()
        }
        .background(Backdrop())
        .navigationTitle(loaded?.title ?? "Meeting")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if let meeting = loaded, !meeting.summary.isEmpty {
                ShareLink(item: meeting.summary)
            }
        }
        .task {
            guard loaded == nil else { return }
            problem = nil
            do {
                guard let relay = Relay.current else { throw RelayError.badURL }
                loaded = try await relay.meeting(id)
            } catch {
                problem = RelayCall.problem(error)
            }
        }
    }
}

/// The transcript, with who spoke above their lines where the desktop knew the voice. A name is
/// said once for a run of lines, not on every one.
struct TranscriptText: View {
    struct Turn: Identifiable {
        let id: Int
        let speaker: String
        var text: String
    }

    let turns: [Turn]
    private let named: Bool

    init(segments: [Segment]) {
        var turns: [Turn] = []
        for segment in segments {
            let speaker = segment.speaker ?? ""
            if let last = turns.last, last.speaker == speaker {
                turns[turns.count - 1].text += "\n" + segment.text
            } else {
                turns.append(Turn(id: turns.count, speaker: speaker, text: segment.text))
            }
        }
        self.turns = turns
        named = turns.contains { !$0.speaker.isEmpty }
    }

    var body: some View {
        LazyVStack(alignment: .leading, spacing: named ? 12 : 0) {
            ForEach(turns) { turn in
                VStack(alignment: .leading, spacing: 2) {
                    if !turn.speaker.isEmpty {
                        Text(turn.speaker).font(Theme.label).foregroundStyle(Theme.signal)
                    }
                    Text(turn.text).font(.callout).textSelection(.enabled)
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityElement(children: .combine)
            }
        }
    }
}

/// Shows the write-up's headings and bullets without a markdown library.
struct SummaryText: View {
    let markdown: String

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(Array(markdown.split(separator: "\n", omittingEmptySubsequences: true).enumerated()), id: \.offset) { _, raw in
                let line = String(raw)
                if line.hasPrefix("#") {
                    Text(line.drop { $0 == "#" || $0 == " " })
                        .font(.headline)
                        .padding(.top, 8)
                } else {
                    Text(inline(line)).textSelection(.enabled)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    private func inline(_ line: String) -> AttributedString {
        let text = line.hasPrefix("- ") || line.hasPrefix("* ") ? "• " + line.dropFirst(2) : line
        return (try? AttributedString(markdown: text, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace)))
            ?? AttributedString(text)
    }
}

// MARK: Settings

struct SettingsView: View {
    @Environment(MeetingRecorder.self) private var recorder
    @Environment(DashboardFeed.self) private var feed
    @State private var terms = ""
    @State private var termsStatus = ""
    @State private var weatherLegal: URL?
    @State private var ahead = Ahead.shared
    @AppStorage(BrainMode.key) private var brain = ""
    @AppStorage(RelayAddress.key) private var relayAddress = ""
    private var alone: Bool { brain == BrainMode.phone.rawValue }
    /// Launching with `-openVoices YES` in a debug build opens Voices, for simulator screenshots.
    @State private var showVoices: Bool = {
        #if DEBUG
        UserDefaults.standard.bool(forKey: "openVoices")
        #else
        false
        #endif
    }()

    var body: some View {
        FoldSplit {
            // Open: what Lens is connected to and what it sends, on the near side of the fold.
            NavigationStack {
                Form {
                    desktopSection
                    dashboardSection
                }
                .onBackdrop()
                .navigationTitle("Settings")
            }
        } main: { open in
            NavigationStack {
                Form {
                    if !open { desktopSection }
                    if !alone { meetingsSection }
                    WakePhraseSection()
                    if !open { dashboardSection }
                    if alone { AheadPhoneSection() } else {
                        broughtSection
                        peopleSection
                    }
                    termsSection
                    shortcutsSection
                    privacySection
                }
                .onBackdrop()
                .navigationTitle(open ? "Choices" : "Settings")
                .navigationDestination(isPresented: $showVoices) { VoicesView() }
                // Again when Lens is set to work with the other: each has its own list.
                .task(id: alone) {
                    if let loaded = try? await Brain.current?.vocabulary() { terms = loaded.joined(separator: "\n") }
                    weatherLegal = try? await WeatherService.shared.attribution.legalPageURL
                }
            }
        }
    }

    @ViewBuilder
    private var desktopSection: some View {
        Section {
            NavigationLink { BrainModeView() } label: { LabeledContent("What thinks for Lens", value: alone ? "This phone" : "My own relay") }
            if alone { NavigationLink("This phone") { PhoneSetupView() } }
        } footer: {
            if alone { Text("Your AI key, languages, cards and what it costs are under This phone.") }
        }
        if !alone { relaySection }
    }

    @ViewBuilder
    private var relaySection: some View {
        Section {
            if !relayAddress.isEmpty { RelayStandingRow() }
            RelayAddressFields()
            NavigationLink("Coding agents") { AgentsView() }
        } header: {
            Text("Relay")
        } footer: {
            Text("The relay is the program on your own computer that Lens talks to. One address is enough: a Tailscale name works at home and away, while Tailscale is on. With two, both must lead to the same relay. Lens uses the one at home while it answers, and the other one when it does not. Both need a secure connection (https) that this iPhone trusts. Coding agents says how to get yours on the glasses.")
        }
    }

    @ViewBuilder
    private var meetingsSection: some View {
        @Bindable var recorder = recorder
        Section {
            Toggle("Live notes during meetings", isOn: $recorder.liveNotes)
            Toggle("Send notes as notifications", isOn: $recorder.notifyNotes)
        } header: {
            Text("Meetings")
        } footer: {
            Text("The glasses show phone notifications, so notes sent as notifications appear on them too if All other apps is on under Glasses > Phone notifications.")
        }
    }

    @ViewBuilder
    private var dashboardSection: some View {
        Section {
            Toggle("Show my calendar on the glasses", isOn: Binding(
                get: { feed.calendarEnabled },
                set: { on in Task { await feed.setCalendar(on) } }
            ))
            DayListsRows()
            Toggle("Show the weather on the glasses", isOn: Binding(
                get: { feed.weatherEnabled },
                set: { on in Task { await feed.setWeather(on) } }
            ))
            Toggle("Show when to leave for the next event", isOn: Binding(
                get: { feed.travelEnabled },
                set: { on in Task { await feed.setTravel(on) } }
            ))
            Button(alone ? "Bring up to date" : "Send now") { Task { await feed.send(force: true) } }
            Text(feed.status).font(.callout)
            if let weatherLegal {
                Link("Weather data from Apple Weather", destination: weatherLegal)
                    .font(.footnote)
            }
        } header: {
            Text("Dashboard")
        } footer: {
            Text(alone ? "Your calendar, your reminders and the weather go from this phone to the glasses. The name of your town and the weather go along with a question to your AI provider, if you set one. Your calendar and your reminders do not. Your location goes to Apple Weather and Apple Maps. It updates while Lens is open or connected to the glasses." : "Lens sends this phone's battery level and what you switch on here to your relay, so the glasses can show it: your next calendar entries, the open reminders of the lists you choose, and the weather with the name of your town. The weather and the town can go along with a question to your AI provider. Your calendar and your reminders do not. Your location goes to Apple Weather and Apple Maps, and during a route to your relay for the streets around you. It updates while Lens is open or recording.")
        }
    }

    @ViewBuilder
    private var broughtSection: some View {
        Section {
            Toggle("Morning briefing", isOn: $ahead.briefingOn)
            Toggle("A nudge about what is still open", isOn: $ahead.nudgesOn)
            Toggle("A card before a meeting", isOn: $ahead.prepOn)
        } header: {
            Text("Brought up for you")
        } footer: {
            Text("The briefing is what is necessary today, shown once when the glasses first connect after 5 in the morning. The nudge is one thing a day you said you would do and have not ticked off. The card comes ten minutes before a calendar entry your relay has something kept about, and needs the calendar switched on above.")
        }
    }

    @ViewBuilder
    private var peopleSection: some View {
        Section {
            Button {
                showVoices = true
            } label: {
                HStack {
                    Text("Voices").foregroundStyle(.white)
                    Spacer()
                    Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(Theme.dim)
                        .accessibilityHidden(true)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityAddTraits(.isLink)
        } header: {
            Text("People")
        } footer: {
            Text("Teach Lens your voice and name the people it hears, so transcripts say who spoke. Voiceprints stay on your own computer.")
        }
    }

    @ViewBuilder
    private var termsSection: some View {
        Section {
            TextEditor(text: $terms)
                .frame(minHeight: 110)
                .autocorrectionDisabled()
            Button("Save names and terms") { Task { await saveTerms() } }
            if !termsStatus.isEmpty { Text(termsStatus).font(.callout) }
        } header: {
            Text("Names and terms")
        } footer: {
            Text(alone ? "One per line: people, products, project names. Speech-to-text listens for them. They go to your AI provider with translations, cards, meetings and the text of the day." : "One per line: people, products, project names. Speech-to-text and the write-up use this list to spell them correctly.")
        }
    }

    @ViewBuilder
    private var shortcutsSection: some View {
        Section("Shortcuts") {
            Text("“Start Meeting Notes”, “Stop Meeting Notes”, “Start Listening”, “Pause Listening”, “Resume Listening”, “Drive To” and “Ask Lens” are in the Shortcuts app. Assign one to the Action button in Settings > Action Button > Shortcut.")
                .font(.callout)
        }
    }

    @ViewBuilder
    private var privacySection: some View {
        Section("Privacy") {
            NavigationLink("What listening does") { ListeningReadView() }
            NavigationLink("Privacy") { PrivacyView() }
        }
    }

    private func saveTerms() async {
        let list = terms.split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        do {
            guard let brain = Brain.current else { throw RelayError.badURL }
            let saved = try await brain.saveVocabulary(list)
            terms = saved.joined(separator: "\n")
            termsStatus = "Saved \(saved.count)."
        } catch {
            termsStatus = RelayCall.problem(error) ?? ""
        }
    }
}
