import SwiftUI
import UIKit

/// Which reminder lists and which calendars the glasses show, and what iOS does not allow. It stands in the dashboard
/// section of the settings.
struct DayListsRows: View {
    @State private var day = DayKeeper.shared
    @State private var feed = DashboardFeed.shared

    var body: some View {
        if let problem = feed.calendarProblem { AccessProblem(words: problem, access: day.calendar) { await feed.setCalendar(true) } }
        if feed.calendarEnabled, day.calendar == .full {
            NavigationLink("Calendars") { CalendarsPage() }
        }
        Toggle("Show Apple Reminders as my to-dos", isOn: Binding(
            get: { day.remindersOn },
            set: { on in Task { await day.setReminders(on) } }
        ))
        if day.remindersOn {
            if let problem = day.reminders.problem(.reminders) { AccessProblem(words: problem, access: day.reminders) { await day.askReminders() } }
            if let trouble = day.trouble { Label(trouble, systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(.orange) }
            if day.reminders == .full { NavigationLink("Reminder lists") { ReminderListsPage() } }
        }
    }
}

/// What is wrong, and the way to put it right from here.
private struct AccessProblem: View {
    let words: String
    let access: DayAccess
    let ask: () async -> Void

    var body: some View {
        Label(words, systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(.orange)
        if access == .notAsked {
            Button("Allow access") { Task { await ask() } }
        } else if access != .restricted, let settings = URL(string: UIApplication.openSettingsURLString) {
            Link("Open Settings", destination: settings)
        }
    }
}

/// The to-dos on the glasses, to add to and to work through from the phone.
struct TodosView: View {
    @State private var day = DayKeeper.shared
    @State private var board = TodoBoard.shared
    @State private var page = UUID()
    @State private var new = ""
    @State private var removing: TodoItem?
    @FocusState private var writing: Bool
    @Environment(\.scenePhase) private var scene

    var body: some View {
        List {
            if day.place != nil {
                list
            } else if day.remindersOn, let problem = day.reminders.problem(.reminders) {
                Label(day.reminders == .notAsked ? "Lens has not been given access to Reminders yet. It asks for it in Settings, under Show Apple Reminders as my to-dos." : problem,
                      systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(.orange)
            } else {
                Text("Your to-dos come from Apple Reminders or from your relay. Switch on Show Apple Reminders as my to-dos in Settings.")
            }
        }
        .onBackdrop()
        .navigationTitle("To-dos")
        .refreshable { await board.load() }
        .task(id: "\(day.remindersOn) \(day.reminders)") { await board.show(day.place, page: page) }
        .onDisappear { board.hide(page: page) }
        .onChange(of: scene) { _, now in if now == .active { board.touched() } }
        .confirmationDialog("This one repeats", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }), titleVisibility: .visible, presenting: removing) { item in
            Button("Remove all of it", role: .destructive) { Task { await board.remove(item) } }
        } message: { _ in Text("It will not come again. To be rid of this time only, mark it done.") }
    }

    @ViewBuilder
    private var list: some View {
        Section {
            TextField("Add a to-do", text: $new).focused($writing).submitLabel(.done).onSubmit(add)
            if let problem = board.problem { Label(problem, systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(.orange) }
        }
        Section {
            if board.loaded, board.open.isEmpty { Text("Nothing to do.").foregroundStyle(Theme.dim) }
            ForEach(board.open) { item in
                Button { Task { await board.finish(item) } } label: { TodoRow(item: item, done: false) }
                    .accessibilityHint("Marks it done")
                    .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                        Button("Remove", role: item.repeats ? nil : .destructive) {
                            if item.repeats { removing = item } else { Task { await board.remove(item) } }
                        }.tint(.red)
                    }
            }
        } footer: {
            Text("Tap one when it is done. Swipe left to remove it. Your glasses show the first \(GlassesWire.List.todo.capacity), and what you tick off there goes from here too.")
        }
        if !board.done.isEmpty {
            Section("Done just now") {
                ForEach(board.done) { item in
                    Button { Task { await board.putBack(item) } } label: { TodoRow(item: item, done: true) }
                        .accessibilityHint("Puts it back on the list")
                }
            }
        }
    }

    private func add() {
        let words = new.trimmingCharacters(in: .whitespaces)
        guard !words.isEmpty else { return }
        new = ""
        writing = true
        Task { if !(await board.add(words)), new.isEmpty { new = words } }
    }
}

private struct TodoRow: View {
    let item: TodoItem
    let done: Bool

    var body: some View {
        HStack(spacing: 12) {
            Image(systemName: done ? "checkmark.circle.fill" : "circle").foregroundStyle(done ? Theme.signal : Theme.dim).accessibilityHidden(true)
            Text(item.title).strikethrough(done).foregroundStyle(done ? Theme.dim : .white)
            Spacer()
            if done {
                Text("Undo").foregroundStyle(Theme.signal)
            } else if !item.due.isEmpty {
                Text(item.due).font(.footnote).foregroundStyle(Theme.dim)
            }
        }
        .contentShape(Rectangle())
    }
}

private struct ReminderListsPage: View {
    @State private var day = DayKeeper.shared

    var body: some View {
        Form {
            Section {
                ForEach(day.lists) { list in
                    Toggle(isOn: Binding(get: { day.shows(list) }, set: { day.show(list, $0) })) { Named(item: list) }
                }
            } header: {
                Text("On the glasses")
            } footer: {
                Text("What has a date comes first, the soonest at the top, up to two weeks ahead. Tick one off on the glasses and it is completed in Reminders. Without the phone near, the glasses keep the list and your ticks, also when they are switched off, and tell the phone later.")
            }
            Section {
                Picker("New ones go to", selection: Binding(get: { day.newList }, set: { if let list = $0 { day.setNew(list) } })) {
                    if day.newList == nil { Text("None").tag(DayPick.Item?.none) }
                    ForEach(day.lists) { Text($0.name).tag(Optional($0)) }
                }
            } footer: {
                Text("What you tell your glasses to remind you of is added to this list.")
            }
            QuickItemsSection()
        }
        .onBackdrop()
        .navigationTitle("Reminder lists")
    }
}

/// What the "Add" row on the glasses offers, with or without the phone.
private struct QuickItemsSection: View {
    @State private var day = DayKeeper.shared
    @State private var new = ""

    var body: some View {
        Section {
            ForEach(day.quick.titles, id: \.self) { Text($0) }
                .onDelete { at in
                    var titles = day.quick.titles
                    titles.remove(atOffsets: at)
                    day.setQuick(titles)
                }
                .onMove { from, to in
                    var titles = day.quick.titles
                    titles.move(fromOffsets: from, toOffset: to)
                    day.setQuick(titles)
                }
            if day.quick.titles.count < QuickTodos.most {
                HStack {
                    TextField("Milk", text: $new).onSubmit(add)
                    Button("Add", action: add).disabled(QuickTodos.plain(new).isEmpty)
                }
            }
        } header: {
            Text("Quick items")
        } footer: {
            Text("Up to \(QuickTodos.most) short things, \(QuickTodos.bytes) letters each. Choose Add at the end of the to-dos on your glasses to add one, even with no phone near. Remind me later is always there too: say what it is about right after you press it. If Lens has the words, they become the name. Otherwise it is called by its time.")
        }
    }

    private func add() {
        guard !QuickTodos.plain(new).isEmpty else { return }
        day.setQuick(day.quick.titles + [new])
        new = ""
    }
}

private struct CalendarsPage: View {
    @State private var day = DayKeeper.shared

    var body: some View {
        Form {
            Section {
                ForEach(day.calendars) { one in
                    Toggle(isOn: Binding(get: { day.shows(calendar: one) }, set: { day.show(calendar: one, $0) })) { Named(item: one) }
                }
            } footer: {
                Text("A calendar you add later is shown until you switch it off. What was cancelled, and what you declined, is not shown.")
            }
        }
        .onBackdrop()
        .navigationTitle("Calendars")
    }
}

private struct Named: View {
    let item: DayPick.Item

    var body: some View {
        VStack(alignment: .leading) {
            Text(item.name)
            if !item.account.isEmpty { Text(item.account).font(.footnote).foregroundStyle(Theme.dim) }
        }
    }
}
