import Observation
import SwiftUI

/// The answers about the past given lately, asked on the Memory tab, typed elsewhere or called out to the glasses, so that each can be
/// checked against what was said. They are only in memory, and gone when Lens ends or when text is deleted.
@MainActor
@Observable
final class MemoryDesk {
    static let shared = MemoryDesk()

    private(set) var answers: [PastAnswer] = []
    private(set) var asking = false
    private(set) var problem: String?
    /// Goes up when text was deleted, for the pages that show some.
    private(set) var version = 0

    func add(_ one: PastAnswer) { answers = Array(([one] + answers.filter { $0.question != one.question }).prefix(5)) }

    /// The one that was given in these words.
    func answer(saying short: String) -> PastAnswer? { answers.first { $0.short == short && !$0.passages.isEmpty } }

    func ask(_ question: String) async {
        guard !asking else { return }
        (asking, problem) = (true, nil)
        defer { asking = false }
        // It comes in by `add`, as every other.
        do { _ = try await PhoneBrain.shared.memory.answer(question) } catch { problem = error.localizedDescription }
    }

    func clear() { answers = [] }

    /// Deletes these lines, and lets go of whatever may have been made of them. Returns why it could not, or nil.
    func delete(_ lines: [KeptText.Line]) async -> String? {
        let ids = lines.map(\.id)
        return await delete({ try $0.delete(ids) }) { try await AheadOnPhone.forget(lines.map(\.at)) }
    }

    /// The same for a whole day, with the moments marked on it.
    func delete(day: Date) async -> String? {
        let start = MemoryDates.calendar.startOfDay(for: day), end = MemoryDates.calendar.date(byAdding: .day, value: 1, to: start) ?? start
        return await delete({ try $0.delete(from: start, to: end) }) {
            try MomentsRunner.shared.store.removeAll(from: start, to: end)
            try await AheadOnPhone.forget([day])
        }
    }

    func deleteAll() async -> String? {
        await delete({ try $0.deleteAll() }) {
            try MomentsRunner.shared.store.removeAll()
            try await AheadOnPhone.forget()
        }
    }

    private func delete(_ work: @escaping @Sendable (KeptText) throws -> Void, with others: () async throws -> Void) async -> String? {
        do {
            let text = try KeptRunner.shared.text()
            try await Task.detached { try work(text) }.value
            await deleted()
            try await others()
            return nil
        } catch { return error.localizedDescription }
    }

    /// The wearer says of a line that it was real, or was not: of the whole stretch it is in. Returns why it could not be noted, or nil.
    func correct(_ line: KeptText.Line, among lines: [KeptText.Line]) async -> String? {
        guard let at = lines.firstIndex(of: line) else { return nil }
        let ids = Set(lines[MediaRun.around(at, lines.map { ($0.at, $0.mark.isMedia) })].map(\.id)), media = !line.mark.isMedia
        do {
            try await fromText { try $0.setMedia(media, ids, MediaHere.ear) }
            PhoneMeetings.shared.takeLate()
            // An answer may rest on what does not count any more.
            await deleted()
            return nil
        } catch { return error.localizedDescription }
    }

    func deleted() async {
        answers = []
        version += 1
        AskTalk.shared.forget()
        await PhoneBrain.shared.mind.forgetAnswer()
    }
}

/// Reads from the text on this phone, away from the main thread.
private func fromText<T: Sendable>(_ work: @escaping @Sendable (KeptText) throws -> T) async throws -> T {
    let text = try await KeptRunner.shared.text()
    return try await Task.detached { try work(text) }.value
}

enum PhoneMemoryMarks {
    /// How many lines are kept of each of these days, as the calendar takes them. Days with none are left out.
    static func of(_ days: [Date]) async -> [String: MemoryDay] {
        let calendar = MemoryDates.calendar, starts = days.map { calendar.startOfDay(for: $0) }
        guard let last = starts.last, let end = calendar.date(byAdding: .day, value: 1, to: last), let counts = try? await fromText({ try $0.counts(starts + [end]) }) else { return [:] }
        return Dictionary(zip(days, counts).filter { $0.1 > 0 }.map { day, count in
            let key = MemoryDates.key(day)
            return (key, MemoryDay(day: key, sessions: 0, heard: count, headline: "\(count) line\(count == 1 ? "" : "s") kept", tasks: 0, written: true))
        }) { $1 }
    }
}

// MARK: - Search and ask

/// At the top of the Memory tab without a relay: a field to search and to ask, what was found, and what is kept at all.
struct PhoneMemorySearch: View {
    @State private var typed = ""
    @State private var found: [KeptText.Passage] = []
    @State private var full = false
    @State private var searched = ""
    @State private var problem: String?
    @State private var keeps = PhoneBrain.shared.setup.kept.keepsText == true
    @FocusState private var focused: Bool
    @State private var desk = MemoryDesk.shared

    private var question: String { typed.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        if !keeps { keeping }
        Panel {
            HStack(spacing: 10) {
                Image(systemName: "magnifyingglass").foregroundStyle(Theme.dim).accessibilityHidden(true)
                TextField("Search, or ask what was said", text: $typed)
                    .focused($focused).submitLabel(.search).onSubmit { focused = false }
                    .foregroundStyle(.white).frame(minHeight: 44)
                if !typed.isEmpty {
                    Button { typed = "" } label: { Image(systemName: "xmark.circle.fill").frame(width: 44, height: 44) }
                        .foregroundStyle(Theme.dim).accessibilityLabel("Clear")
                }
            }
            if !question.isEmpty {
                Button {
                    focused = false
                    Task { await desk.ask(question) }
                } label: {
                    if desk.asking { ProgressView().tint(Theme.signal).accessibilityLabel("Asking") } else { Text("Ask") }
                }
                .buttonStyle(QuietButton()).disabled(desk.asking).padding(.top, 10)
            }
            Text("Search stays on this iPhone. When you ask, the question and the passages found for it go: \(PhoneBrain.shared.setup.goes)")
                .font(.footnote).foregroundStyle(Theme.dim).padding(.top, 10)
        }
        .task(id: "\(typed) \(desk.version)") { await search() }
        .onAppear { keeps = PhoneBrain.shared.setup.kept.keepsText == true }
        if let problem = desk.problem ?? problem { ProblemBanner(text: problem) }
        if !desk.answers.isEmpty {
            HStack {
                GroupName(desk.answers.count == 1 ? "Last answer" : "Last answers")
                Spacer()
                Button("Clear") { desk.clear() }.font(.footnote).foregroundStyle(Theme.signal).padding(.top, 10)
            }
            ForEach(desk.answers.prefix(question.isEmpty ? 3 : 1)) { one in
                NavigationLink { PastAnswerView(answer: one) } label: { PastAnswerCard(answer: one) }.buttonStyle(.plain)
            }
        }
        if !question.isEmpty, searched == question {
            GroupName(found.isEmpty ? "Nothing found" : "Found")
            if found.isEmpty {
                Panel { Text("Nothing that is kept on this iPhone fits \u{201C}\(question)\u{201D}.").font(.footnote).foregroundStyle(Theme.dim) }
            } else {
                Panel {
                    ForEach(Array(found.prefix(20).enumerated()), id: \.element.id) { index, passage in
                        if index > 0 { Rule() }
                        PassageRow(passage: passage)
                    }
                }
                if full || found.count > 20 { Text("There is more. Add a word or a day, such as \u{201C}on Tuesday\u{201D}.").font(.footnote).foregroundStyle(Theme.dim).padding(.leading, 6) }
            }
        }
    }

    /// What is not here, said before anybody looks for it, and the switch. It is never switched on by Lens.
    private var keeping: some View {
        Panel {
            Text("Live talk is not kept").font(Theme.label).foregroundStyle(.white)
            Text("Only the text of what your glasses heard while this iPhone was away can be looked back on here. The text of a meeting you record is kept with the meeting until you delete it. With this on, the text of everything heard from now on is kept on this iPhone until you delete it. It is in no iPhone backup; it is in a Lens backup file if you make one.")
                .font(.footnote).foregroundStyle(Theme.dim).padding(.top, 4)
            Toggle("Keep the text of everything heard", isOn: Binding(get: { keeps }, set: { on in
                PhoneBrain.shared.setup.kept.keepsText = on ? true : nil
                keeps = on
            }))
            .tint(Theme.signal).padding(.top, 12)
        }
    }

    private func search() async {
        guard !question.isEmpty else { (found, searched) = ([], ""); return }
        // Each letter calls the search before it off.
        try? await Task.sleep(for: .milliseconds(200))
        guard !Task.isCancelled else { return }
        let (typed, memory) = (question, PhoneBrain.shared.memory)
        do {
            let made = try await fromText { try memory.search(typed, in: $0) }
            guard !Task.isCancelled else { return }
            (found, full, searched, problem) = (made.passages, made.part, typed, nil)
        } catch { problem = error.localizedDescription }
    }
}

/// When a line was said, as a heading.
@MainActor private func whenSaid(_ line: KeptText.Line, day: Bool = true) -> String {
    (line.sure ? "" : "About ") + line.at.formatted(day ? .dateTime.weekday().month().day().hour().minute() : .dateTime.hour().minute())
}

/// A passage in a few lines, which opens the day at that place.
private struct PassageRow: View {
    let passage: KeptText.Passage
    @State private var problem: String?

    var body: some View {
        if let best = passage.best {
            NavigationLink { KeptDayView(day: best.at, mark: best.id) } label: {
                VStack(alignment: .leading, spacing: 4) {
                    Text(whenSaid(best)).font(Theme.readout(.caption)).foregroundStyle(Theme.signal)
                    ForEach(passage.lines.prefix(8)) { line in
                        Text(line.text).foregroundStyle(passage.hits.contains(line.id) ? .white : Theme.dim).lineLimit(3)
                    }
                    if let problem { Text(problem).font(.footnote).foregroundStyle(Theme.alarm) }
                }
                .multilineTextAlignment(.leading).frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .contextMenu {
                Button("Delete this passage", systemImage: "trash", role: .destructive) {
                    Task { problem = await MemoryDesk.shared.delete(passage.lines) }
                }
            }
        }
    }
}

// MARK: - An answer

private struct PastAnswerCard: View {
    let answer: PastAnswer

    var body: some View {
        Panel {
            Text(answer.question).font(.footnote).foregroundStyle(Theme.dim)
            Text(answer.text.isEmpty ? answer.passages.isEmpty || answer.why == PhoneMemory.notThere ? "Not in what is kept." : "Here is what was said." : answer.text)
                .font(.body.weight(.semibold)).foregroundStyle(.white).padding(.top, 4)
            if let line = answer.lines.first ?? (answer.why == PhoneMemory.notThere ? nil : answer.passages.first?.best) {
                Text("\(whenSaid(line)): \u{201C}\(line.text)\u{201D}").font(.footnote).foregroundStyle(Theme.signal).lineLimit(2).padding(.top, 6)
            }
            Text(answer.passages.isEmpty ? answer.why : "Tap to see where this was said").font(.footnote).foregroundStyle(Theme.dim).padding(.top, 6)
        }
        .multilineTextAlignment(.leading)
    }
}

/// An answer with each line it rests on. A tap on one opens the day there.
struct PastAnswerView: View {
    let answer: PastAnswer

    var body: some View {
        List {
            Section {
                if !answer.text.isEmpty { Text(answer.text).font(Theme.heading).textSelection(.enabled) }
                if !answer.why.isEmpty { Text(answer.why).foregroundStyle(Theme.dim) }
                if answer.part { Text("There was more than could be looked at. Name a day, or another word, to narrow it.").font(.footnote).foregroundStyle(Theme.dim) }
            } header: {
                Text(answer.question).textCase(nil)
            } footer: {
                switch answer.by {
                case .account: Text("Written by your AI provider from the passages below, and from nothing else. It can misread them: the lines are what counts.")
                case .phone: Text("Written by Apple's model on this iPhone from the passages below. It is a small one and can leave things out, so look at the lines too.")
                case nil: EmptyView()
                }
            }
            if !answer.items.isEmpty {
                Section {
                    ForEach(answer.items) { item in
                        link(item.line) {
                            VStack(alignment: .leading, spacing: 3) {
                                Text(item.what)
                                Text([item.who.isEmpty ? "Not known who" : item.who, item.byWhen].filter { !$0.isEmpty }.joined(separator: " \u{b7} ")).font(.footnote).foregroundStyle(Theme.signal)
                                Text("\(whenSaid(item.line)): \u{201C}\(item.line.text)\u{201D}").font(.footnote).foregroundStyle(Theme.dim)
                            }
                        }
                    }
                } header: { Text("Promised or agreed") } footer: {
                    Text("Days such as \u{201C}tomorrow\u{201D} count from when it was said.")
                }
            }
            if !answer.lines.isEmpty {
                Section("Where it was said") { ForEach(answer.lines) { line in link(line) { said(line) } } }
            }
            Section(answer.lines.isEmpty ? "What was found" : "Everything that was looked at") {
                ForEach(answer.passages) { passage in PassageRow(passage: passage) }
            }
        }
        .onBackdrop()
        .navigationTitle("What was said")
        .navigationBarTitleDisplayMode(.inline)
    }

    private func said(_ line: KeptText.Line) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(whenSaid(line)).font(Theme.readout(.caption)).foregroundStyle(Theme.signal)
            Text(line.text)
        }
    }

    private func link(_ line: KeptText.Line, @ViewBuilder _ label: () -> some View) -> some View {
        NavigationLink(destination: { KeptDayView(day: line.at, mark: line.id) }, label: label)
    }
}

// MARK: - Days

/// Under the calendar without a relay: the conversations of a day, or the days of a week or a month.
struct PhoneMemoryDays: View {
    /// One day, or all those of the week or month shown.
    let days: [Date]
    let marks: [String: MemoryDay]
    let open: (Date) -> Void
    @State private var talks: [KeptText.Passage] = []
    @State private var loaded = false
    @State private var asking = false
    @State private var problem: String?
    @State private var desk = MemoryDesk.shared

    var body: some View {
        if let problem { ProblemBanner(text: problem) }
        if days.count == 1 { oneDay } else { several }
    }

    @ViewBuilder
    private var oneDay: some View {
        let day = days[0]
        VStack(alignment: .leading, spacing: 14) {
            if talks.isEmpty {
                if loaded { none }
            } else {
                GroupName("What was said")
                Panel {
                    ForEach(Array(talks.enumerated()), id: \.element.id) { index, talk in
                        if index > 0 { Rule() }
                        NavigationLink { KeptDayView(day: day, mark: talk.id) } label: {
                            RowLabel(title: talk.lines.prefix(3).map(\.text).joined(separator: " ").prefix(120).description,
                                     detail: "\(talk.lines.first.map { whenSaid($0, day: false) } ?? "") \u{b7} \(talk.lines.count) line\(talk.lines.count == 1 ? "" : "s")")
                        }
                        .buttonStyle(.plain)
                    }
                }
                Button("Delete this day", role: .destructive) { asking = true }.buttonStyle(QuietButton(colour: Theme.alarm))
            }
        }
        .task(id: "\(MemoryDates.key(day)) \(desk.version) \(KeptRunner.shared.state.line)") {
            let start = MemoryDates.calendar.startOfDay(for: day), end = MemoryDates.calendar.date(byAdding: .day, value: 1, to: start) ?? start
            do {
                talks = try await fromText { try $0.conversations([start..<end], media: true) }
                problem = nil
            } catch { (talks, problem) = ([], error.localizedDescription) }
            loaded = true
        }
        .deleteDay(day, $asking) { problem = $0 }
    }

    @ViewBuilder
    private var several: some View {
        let kept = days.filter { marks[MemoryDates.key($0)] != nil }
        if kept.isEmpty { none } else {
            GroupName("Day by day")
            Panel {
                ForEach(Array(kept.reversed().enumerated()), id: \.element) { index, day in
                    if index > 0 { Rule() }
                    Button { open(day) } label: { RowLabel(title: day.formatted(.dateTime.weekday(.wide).month().day()), detail: marks[MemoryDates.key(day)]?.headline ?? "") }.buttonStyle(.plain)
                }
            }
        }
    }

    private var none: some View {
        Panel {
            Text("Nothing is kept").font(Theme.label).foregroundStyle(.white)
            Text("Days with a dot have text.").font(.footnote).foregroundStyle(Theme.dim).padding(.top, 6)
        }
    }
}

private extension View {
    /// Asks, and deletes the text of a day.
    func deleteDay(_ day: Date, _ asking: Binding<Bool>, _ done: @escaping (String?) -> Void) -> some View {
        confirmationDialog("Delete the text of \(day.formatted(.dateTime.weekday(.wide).month().day()))?", isPresented: asking, titleVisibility: .visible) {
            Button("Delete", role: .destructive) {
                Task { done(await MemoryDesk.shared.delete(day: day)) }
            }
        } message: { Text("The moments you marked that day go with it, and what was written up of it for the briefing and the evening summary. It cannot be brought back.") }
    }
}

/// Everything kept of a day, by conversation, opened at one line.
struct KeptDayView: View {
    let day: Date
    var mark: Int64?
    @State private var talks: [KeptText.Passage] = []
    @State private var loaded = false
    @State private var shown = false
    @State private var asking = false
    @State private var problem: String?
    @State private var desk = MemoryDesk.shared

    var body: some View {
        ScrollViewReader { scroll in
            List {
                if let problem { ProblemBanner(text: problem) }
                if loaded, talks.isEmpty { Text("Nothing is kept of this day.").foregroundStyle(Theme.dim) }
                ForEach(talks) { talk in
                    Section {
                        ForEach(talk.lines) { line in
                            VStack(alignment: .leading, spacing: 4) {
                                Text(whenSaid(line, day: false) + (line.own == true ? " \u{b7} you" : "") + (line.late ? " \u{b7} while the phone was away" : "")).font(.footnote).foregroundStyle(line.id == mark ? Theme.signal : Theme.dim)
                                MediaLineText(text: line.text, media: line.mark.isMedia) { correct(line) }
                            }
                            .id(line.id)
                            .listRowBackground(line.id == mark ? Theme.deep.opacity(0.55) : Theme.surface)
                            .swipeActions { Button("Delete", role: .destructive) { delete([line]) } }
                        }
                    } header: {
                        HStack {
                            Text(talk.span.lowerBound.formatted(date: .omitted, time: .shortened) + " to " + talk.span.upperBound.formatted(date: .omitted, time: .shortened)).textCase(nil)
                            Spacer()
                            Menu {
                                Button("Delete this conversation", systemImage: "trash", role: .destructive) { delete(talk.lines) }
                            } label: { Image(systemName: "ellipsis.circle").frame(width: 44, height: 32) }
                            .accessibilityLabel("This conversation")
                        }
                    }
                }
            }
            .onBackdrop()
            .task(id: desk.version) {
                await load()
                guard !shown, let mark else { return }
                shown = true
                // The rows are there a moment after the lines are.
                try? await Task.sleep(for: .milliseconds(100))
                scroll.scrollTo(mark, anchor: .center)
            }
        }
        .navigationTitle(day.formatted(.dateTime.weekday(.wide).month().day()))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if !talks.isEmpty { Button("Delete this day", systemImage: "trash", role: .destructive) { asking = true } }
        }
        .deleteDay(day, $asking) { problem = $0 }
    }

    private func delete(_ lines: [KeptText.Line]) { Task { problem = await desk.delete(lines) } }
    private func correct(_ line: KeptText.Line) { Task { problem = await desk.correct(line, among: talks.flatMap(\.lines)) } }

    private func load() async {
        let start = MemoryDates.calendar.startOfDay(for: day), end = MemoryDates.calendar.date(byAdding: .day, value: 1, to: start) ?? start
        do { talks = try await fromText { try $0.conversations([start..<end], media: true) } } catch { problem = error.localizedDescription }
        loaded = true
    }
}
