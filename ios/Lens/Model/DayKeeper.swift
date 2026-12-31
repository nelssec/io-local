import EventKit
import Foundation
import Observation

/// Apple Reminders and the calendar for the glasses, in both modes: which lists and calendars the wearer chose, what is in them
/// now, and a tick on the glasses completed in Reminders. The rules are in `OnPhone/Day`, which has the tests; this is what
/// EventKit needs. Nothing of it leaves the phone from here but to the glasses, and to the relay what `reconcile` says.
@MainActor
@Observable
final class DayKeeper {
    static let shared = DayKeeper()

    private static let onKey = "dayReminders"
    private static let listsKey = "dayReminderLists"
    private static let newKey = "dayReminderNew"
    private static let hiddenKey = "dayCalendarsHidden"
    private static let quickKey = "dayQuickTodos"
    private static let readKey = "dayRemindersRead"

    /// What is read is good for this long without word of a change. iOS sends that word only while Lens runs.
    private static let fresh: TimeInterval = 45

    /// For the page: what iOS allows, and what else is wrong.
    private(set) var reminders = DayAccess.notAsked
    private(set) var calendar = DayAccess.notAsked
    private(set) var trouble: String?
    /// All there are, for choosing.
    private(set) var lists: [DayPick.Item] = []
    private(set) var calendars: [DayPick.Item] = []

    private let store = EKEventStore()
    @ObservationIgnored private var book = ReminderBook()
    @ObservationIgnored private var readAt = Date.distantPast
    /// Goes up with every change, so that a reading begun before one does not pass for a new one.
    @ObservationIgnored private var change = 0
    @ObservationIgnored private var reading: Task<Bool, Never>?
    @ObservationIgnored private var old = false
    @ObservationIgnored private var planned: (entries: [DayPlan.Entry], at: Date)?
    @ObservationIgnored private var started = false
    @ObservationIgnored private var settling = false
    @ObservationIgnored private var settledAt = Date.distantPast
    @ObservationIgnored private var word: Task<Void, Never>?

    private init() { look() }

    // MARK: What the wearer chose

    /// Whether Apple Reminders are the to-dos on the glasses. Without a relay they are the only ones there can be, and it is on
    /// until switched off; with one it is off until switched on, and the relay's list goes on as it was.
    var remindersOn: Bool {
        access(keyPath: \.remindersOn)
        return UserDefaults.standard.object(forKey: Self.onKey) as? Bool ?? BrainMode.isPhone
    }

    /// Switching on asks iOS the first time. It stays on when iOS says no: then the page and the glasses say what is missing.
    func setReminders(_ on: Bool) async {
        withMutation(keyPath: \.remindersOn) { UserDefaults.standard.set(on, forKey: Self.onKey) }
        if on { await askReminders() } else { changed() }
        await RemindersBridge.shared.sync()
    }

    func askReminders() async {
        if EKEventStore.authorizationStatus(for: .reminder) == .notDetermined { _ = try? await store.requestFullAccessToReminders() }
        changed()
    }

    /// The lists shown: nil is all of them.
    private(set) var pick: DayPick? {
        get {
            access(keyPath: \.pick)
            return DayPick.read(Self.listsKey)
        }
        set {
            withMutation(keyPath: \.pick) {
                if let newValue { newValue.save(Self.listsKey) } else { UserDefaults.standard.removeObject(forKey: Self.listsKey) }
            }
        }
    }

    func shows(_ list: DayPick.Item) -> Bool { pick?.has(list, in: lists) ?? true }

    func show(_ list: DayPick.Item, _ on: Bool) {
        var chosen = pick ?? DayPick(items: lists)
        chosen.set(list, on, in: lists)
        pick = chosen
        changed()
    }

    /// Where something new goes: the list chosen, or iOS's own, or the first one shown when that one is not.
    var newList: DayPick.Item? {
        access(keyPath: \.newList)
        if let chosen = DayPick.read(Self.newKey)?.items.first, let there = DayPick.find(chosen, in: lists) { return there }
        let usual = store.defaultCalendarForNewReminders().map(Self.item)
        guard remindersOn, let usual, !shows(usual) else { return usual }
        return lists.first { shows($0) } ?? usual
    }

    func setNew(_ list: DayPick.Item) {
        withMutation(keyPath: \.newList) { DayPick(items: [list]).save(Self.newKey) }
    }

    /// What can be added on the glasses with no phone near.
    private(set) var quick: QuickTodos {
        get {
            access(keyPath: \.quick)
            return QuickTodos.read(Self.quickKey)
        }
        set { withMutation(keyPath: \.quick) { newValue.save(Self.quickKey) } }
    }

    func setQuick(_ titles: [String]) {
        quick.set(titles)
        changed()
    }

    /// The calendars not to show: a new one is shown until it is switched off.
    private(set) var hidden: DayPick {
        get {
            access(keyPath: \.hidden)
            return DayPick.read(Self.hiddenKey) ?? DayPick()
        }
        set { withMutation(keyPath: \.hidden) { newValue.save(Self.hiddenKey) } }
    }

    func shows(calendar one: DayPick.Item) -> Bool { !hidden.has(one, in: calendars) }

    func show(calendar one: DayPick.Item, _ on: Bool) {
        hidden.set(one, !on, in: calendars)
        changed()
        Task { await DashboardFeed.shared.send(force: true) }
    }

    /// The calendars Lens may read entries from, as chosen.
    func chosenCalendars(_ store: EKEventStore) -> [EKCalendar] {
        let all = store.calendars(for: .event)
        let off = hidden.found(in: all.map(Self.item)).ids
        return all.filter { !off.contains($0.calendarIdentifier) }
    }

    private static func item(_ one: EKCalendar) -> DayPick.Item {
        .init(id: one.calendarIdentifier, name: one.title, account: one.source?.title ?? "")
    }

    // MARK: What iOS allows

    static func may(_ kind: EKEntityType) -> DayAccess {
        switch EKEventStore.authorizationStatus(for: kind) {
        case .fullAccess: .full
        case .writeOnly: .addOnly
        case .denied: .refused
        case .restricted: .restricted
        case .notDetermined: .notAsked
        // Something newer than this Lens: not taken for a yes.
        @unknown default: .refused
        }
    }

    /// Looks at both again. A yes or a no can be changed in Settings at any time.
    private func look() {
        let (may, mayCalendar) = (Self.may(.reminder), Self.may(.event))
        // A store from before a yes goes on seeing nothing until it starts again.
        if may == .full && reminders != .full || mayCalendar == .full && calendar != .full { store.reset() }
        if reminders != may { reminders = may }
        if calendar != mayCalendar { calendar = mayCalendar }
        let there = may == .full ? store.calendars(for: .reminder).map(Self.item).sorted { ($0.account, $0.name) < ($1.account, $1.name) } : []
        if lists != there { lists = there }
        let days = mayCalendar == .full ? store.calendars(for: .event).map(Self.item).sorted { ($0.account, $0.name) < ($1.account, $1.name) } : []
        if calendars != days { calendars = days }
    }

    /// In the mode without a relay Reminders are on before anybody chose it, and before iOS was asked. That is said to be
    /// missing only when it was asked for here, or was there before.
    private var missed: Bool {
        UserDefaults.standard.object(forKey: Self.onKey) as? Bool == true || UserDefaults.standard.bool(forKey: Self.readKey)
    }

    // MARK: Kept up to date

    /// Safe to call more than once.
    func start() {
        guard !started else { return }
        started = true
        NotificationCenter.default.addObserver(forName: .EKEventStoreChanged, object: nil, queue: .main) { _ in
            Task { @MainActor in DayKeeper.shared.changed() }
        }
        Task {
            while !Task.isCancelled {
                await nameLater()
                await settle()
                try? await Task.sleep(for: .seconds(60))
            }
        }
    }

    /// Something is different: read again, and the glasses told, once for a run of changes.
    func changed() {
        change += 1
        readAt = .distantPast
        planned = nil
        look()
        word?.cancel()
        word = Task {
            try? await Task.sleep(for: .milliseconds(300))
            guard !Task.isCancelled else { return }
            GlassesLink.shared.post(.fetch)
            TodoBoard.shared.touched()
            await settle(force: true)
        }
    }

    /// The open reminders of all lists as they are now. False when they could not be read: then `book` is what they were.
    private func read() async -> Bool {
        guard reminders == .full else { return false }
        if Date().timeIntervalSince(readAt) < Self.fresh { return true }
        if let reading { return await reading.value }
        let job = Task {
            let began = change
            let found = await open()
            guard let found else {
                old = true
                return false
            }
            book = ReminderBook(open: found)
            old = false
            if began == change { readAt = Date() }
            if !UserDefaults.standard.bool(forKey: Self.readKey) { UserDefaults.standard.set(true, forKey: Self.readKey) }
            return true
        }
        reading = job
        defer { reading = nil }
        return await job.value
    }

    private func open() async -> [HeldReminder]? {
        await fetch(store.predicateForIncompleteReminders(withDueDateStarting: nil, ending: nil, calendars: nil)) { one in
            guard let title = one.title, !title.isEmpty else { return nil }
            let parts = one.dueDateComponents
            return HeldReminder(id: one.calendarItemIdentifier, list: one.calendar?.calendarIdentifier ?? "", title: title,
                                due: parts.flatMap { Calendar.current.date(from: $0) }, timed: parts?.hour != nil,
                                repeats: one.hasRecurrenceRules, made: one.creationDate)
        }
    }

    /// Reminders answers on a thread of its own, so what copies them into plain values may not belong to the main actor. It
    /// answers nil when it could not look; no answer in ten seconds counts as that.
    private func fetch<T: Sendable>(_ which: NSPredicate, _ copy: @escaping @Sendable (EKReminder) -> T?) async -> [T]? {
        let once = Once<[T]?>()
        return await withCheckedContinuation { done in
            once.wait(done)
            let request = store.fetchReminders(matching: which) { @Sendable found in once.say(found.map { $0.compactMap(copy) }) }
            nonisolated(unsafe) let asked = request
            Task {
                try? await Task.sleep(for: .seconds(10))
                if once.say(nil) { store.cancelFetchRequest(asked) }
            }
        }
    }

    // MARK: For the glasses

    /// What the glasses are to show of both; nil when neither is the phone's to say.
    func today() async -> DayLists? {
        look()
        var made = DayLists()
        var any = false
        if remindersOn, reminders != .notAsked || missed {
            any = true
            let read = await read()
            let chosen = pick?.found(in: lists)
            if reminders == .full {
                let now = Date()
                let shown = book.shown(in: chosen?.ids, now)
                made.todos = shown.prefix(GlassesWire.List.todo.capacity + 12).map(row)
                made.todoCount = shown.count
                TodoBoard.shared.heard(count: shown.count)
                made.nextReminder = ReminderBook.line(shown, now)
                made.quick = quick
                if !read || old { made.staleTodos = DayAccess.old(.reminders) }
                if let gone = chosen?.missing, !gone.isEmpty {
                    made.staleTodos = "Reminders: a list is gone"
                    say("These lists are not in Reminders any more: \(gone.joined(separator: ", ")). Choose again.")
                } else {
                    say(read && !old ? nil : "Reminders did not answer. Your glasses show what was there before.")
                }
            } else {
                // What was read before is not shown: it may have changed since, and nobody would know.
                book = ReminderBook()
                made.todos = []
                made.nextReminder = ""
                made.staleTodos = reminders.mark(.reminders)
                say(nil)
            }
        }
        if DashboardFeed.shared.calendarEnabled {
            any = true
            let plan = DayPlan(entries(), Date())
            made.agenda = plan.today.map { entry in
                .init(title: entry.title, start: Self.stamp(entry.start), end: Self.stamp(entry.end), leaveBy: DayPlan.leave(entry).map(Self.stamp))
            }
            made.nextEvent = plan.line
            made.place = plan.nextPlace.map { .init(start: $0.start, name: $0.place) }
            made.staleCalendar = calendar.mark(.calendar)
        }
        return any ? made : nil
    }

    private func say(_ words: String?) { if trouble != words { trouble = words } }

    private func row(_ one: HeldReminder) -> GlanceFeed.Todo {
        let tag = ReminderBook.tag(one)
        return .init(title: one.title, due: one.due.map(DayWords.dayTime) ?? "", dueShort: one.due.map { DayWords.due($0, timed: one.timed, Date()) } ?? "",
                     // Two of one tag are not told apart by it.
                     reminder: one.id, tag: book.find(tag: tag) == nil ? nil : tag)
    }

    private static func stamp(_ date: Date) -> String { ISO8601DateFormatter().string(from: date) }

    /// The calendar's entries to the end of tomorrow, with the drives already worked out (`DashboardFeed`). When they are not
    /// what they were at the last look, the relay and the drives are brought up to date too.
    private func entries() -> [DayPlan.Entry] {
        guard calendar == .full else { return [] }
        if let planned, Date().timeIntervalSince(planned.at) < Self.fresh { return DashboardFeed.shared.withKnownTravel(planned.entries) }
        let now = DashboardFeed.shared.entries()
        if let planned, planned.entries != now { Task { await DashboardFeed.shared.send() } }
        planned = (now, Date())
        return DashboardFeed.shared.withKnownTravel(now)
    }

    // MARK: The page of them in Lens

    /// Where the to-dos of the glasses are, or nil when they cannot be worked on from here.
    var place: (any TodoPlace)? {
        if remindersOn { return reminders == .full ? ReminderPlace() : nil }
        return BrainMode.isPhone ? nil : Relay.current.map { RelayPlace(relay: $0) }
    }

    /// All that are for the glasses, also those they have no room for.
    func board() async throws -> [TodoItem] {
        look()
        guard reminders == .full else { throw Undone(words: reminders.problem(.reminders) ?? "") }
        guard await read() else { throw Undone(words: "Reminders did not answer.") }
        let now = Date()
        return book.shown(in: pick?.found(in: lists).ids, now).map { one in
            TodoItem(id: one.id, title: one.title, due: one.due.map { DayWords.due($0, timed: one.timed, now) } ?? "", repeats: one.repeats)
        }
    }

    func addHere(_ title: String) async throws {
        look()
        // Only with leave given before: nothing is asked from this page.
        guard reminders == .full else { throw Undone(words: reminders.problem(.reminders) ?? "") }
        guard await add(ReminderItem(title: title, due: nil)) else { throw Undone(words: "Reminders would not take it.") }
    }

    /// Open again, after it was marked done here.
    func putBack(_ id: String) throws {
        try edit(id) { one in
            one.isCompleted = false
            try store.save(one, commit: true)
        }
    }

    /// Out of Reminders altogether, and with that off all the wearer's devices.
    func delete(_ id: String) throws {
        try edit(id) { try store.remove($0, commit: true) }
    }

    private func edit(_ id: String, _ work: (EKReminder) throws -> Void) throws {
        look()
        guard reminders == .full else { throw Undone(words: reminders.problem(.reminders) ?? "") }
        guard let one = store.calendarItem(withIdentifier: id) as? EKReminder, one.refresh() else { throw Undone(words: "That is not in Reminders any more.") }
        try work(one)
        changed()
    }

    // MARK: Ticked off and added

    private struct Undone: LocalizedError {
        let words: String
        var errorDescription: String? { words }
    }

    /// Completes one that was on the glasses' list. One that is done or gone already is no failure.
    func done(_ id: String) throws {
        look()
        guard reminders == .full else { throw Undone(words: reminders.problem(.reminders) ?? "") }
        guard let one = store.calendarItem(withIdentifier: id) as? EKReminder, one.refresh(), !one.isCompleted else { return changed() }
        one.isCompleted = true
        try store.save(one, commit: true)
        changed()
    }

    /// The first open one of that name, for a page that has only its words.
    func done(title: String) async throws {
        guard await read(), let one = book.shown(in: nil, .distantFuture).first(where: { $0.title == title }) else { throw Undone(words: "That is not in Reminders any more.") }
        try done(one.id)
    }

    /// One ticked off while the phone was away, known by its tag.
    func done(tag: UInt32) async throws {
        look()
        guard reminders == .full else { throw Undone(words: reminders.problem(.reminders) ?? "") }
        readAt = .distantPast
        guard await read() else { throw Undone(words: "Reminders did not answer.") }
        guard let one = book.find(tag: tag) else { return LinkJournal.note("a to-do ticked off earlier is on no list any more") }
        try done(one.id)
    }

    /// Adds one, unless it is there already. False when it could not be.
    func add(_ item: ReminderItem) async -> Bool {
        look()
        if reminders == .notAsked { await askReminders() }
        let due = item.due.flatMap(RemindersBridge.date)
        guard reminders == .full, let list = newList.flatMap({ store.calendar(withIdentifier: $0.id) }) else { return notAdded() }
        if await read(), let same = book.same(as: item.title, due: due) {
            note(item.title, same.id)
            return true
        }
        let one = EKReminder(eventStore: store)
        one.title = item.title
        one.calendar = list
        one.notes = "Added by Lens"
        if let due {
            one.dueDateComponents = Calendar.current.dateComponents([.year, .month, .day, .hour, .minute], from: due)
            one.addAlarm(EKAlarm(absoluteDate: due))
        }
        guard (try? store.save(one, commit: true)) != nil else { return notAdded() }
        // Known at once: the same thing said twice in a breath is one reminder.
        book.open.append(HeldReminder(id: one.calendarItemIdentifier, list: list.calendarIdentifier, title: item.title, due: due, made: Date()))
        note(item.title, one.calendarItemIdentifier)
        changed()
        return true
    }

    /// One added on the glasses, perhaps hours ago. "Remind me later" is a marked moment too, and is called by its time
    /// until the words said after it are text (`nameLater`).
    func add(tag: UInt32, at: Int, made: Date) async throws {
        let one = QuickTodos.Added(tag: tag, at: at)
        guard !quick.has(one) else { return }
        look()
        guard remindersOn, reminders == .full else { throw Undone(words: reminders.problem(.reminders) ?? "") }
        let later = tag == QuickTodos.later
        let title = later ? LaterWords.title(made) : quick.title(tag) ?? "Added on the glasses, \(DayWords.dayTime(made))"
        guard await add(ReminderItem(title: title, due: nil)) else { throw Undone(words: "Reminders would not take it.") }
        var quick = quick
        quick.note(one)
        if later {
            try? MomentsRunner.shared.tapped(id: "later-\(at)", at: made)
            if BrainMode.isPhone, let id = book.same(as: title, due: nil)?.id { quick.unnamed.append(.init(id: id, title: title, at: made)) }
        }
        self.quick = quick
    }

    /// Calls a "Remind me later" by what was said after it, once that is text on this phone. One that was given
    /// other words since, or is done, is left as it is.
    private func nameLater() async {
        let waiting = quick.unnamed
        guard !waiting.isEmpty, reminders == .full else { return }
        var over: [String] = []
        for one in waiting where Date().timeIntervalSince(one.at) > LaterWords.settled {
            guard let held = store.calendarItem(withIdentifier: one.id) as? EKReminder, held.refresh(), !held.isCompleted, held.title == one.title,
                  Date().timeIntervalSince(one.at) < LaterWords.gone else {
                over.append(one.id)
                continue
            }
            guard let lines = try? KeptRunner.shared.text().lines(from: one.at - 1, to: one.at + LaterWords.after),
                  let title = LaterWords.title(from: lines.map { ($0.text, $0.own) }) else { continue }
            held.title = title
            held.notes = "Added by Lens: \(one.title)"
            guard (try? store.save(held, commit: true)) != nil else { continue }
            over.append(one.id)
        }
        guard !over.isEmpty else { return }
        quick.unnamed.removeAll { over.contains($0.id) }
        changed()
    }

    /// With a relay the words "Added" are on the lens already by now. The mode without one says it itself.
    private func notAdded() -> Bool {
        if !BrainMode.isPhone, remindersOn { GlassesLink.shared.post(.note("Not added to Reminders. Open Lens.")) }
        LinkJournal.note("a reminder could not be added: \(reminders.rawValue)")
        return false
    }

    // MARK: The relay's own list

    private func note(_ title: String, _ id: String) {
        guard !BrainMode.isPhone else { return }
        try? DayTitles.shared.change { $0.ledger.note(title, id, Date()) }
    }

    /// Brings Reminders and the relay's list together (`RelayTodos`), at most every five minutes when nothing changed.
    private func settle(force: Bool = false) async {
        guard remindersOn, let relay = Relay.current, !settling, force || Date().timeIntervalSince(settledAt) > 300 else { return }
        settling = true
        defer { settling = false }
        look()
        // Only against a full reading: with half of it, what is missing would be made a second time.
        // Their list before ours, and what is open before what is completed: whatever changes in between is then seen twice, and
        // never missed by both.
        guard let theirs = try? await relay.todos(), await read() else { return }
        let book = book
        guard let completed = await completed(), let before = try? DayTitles.shared.now().ledger else { return }
        settledAt = Date()
        var kept = before
        let steps = RelayTodos.plan(open: theirs.open, done: theirs.done, book: book, completed: completed, ledger: &kept, Date())
        try? DayTitles.shared.change { $0.ledger = kept }
        for step in steps {
            switch step {
            case .add(let todo): _ = await add(ReminderItem(title: todo.title, due: todo.due))
            case .tickAtRelay(let title): try? await relay.todoDone(title)
            case .complete(let id): try? done(id)
            }
        }
        if !steps.isEmpty { LinkJournal.note("to-dos: \(steps.count) brought together with the relay") }
        await RemindersBridge.shared.sync()
    }

    private func completed() async -> [RelayTodos.Done]? {
        await fetch(store.predicateForCompletedReminders(withCompletionDateStarting: Date().addingTimeInterval(-8 * 86_400), ending: nil, calendars: nil)) { one in
            guard let title = one.title, let at = one.completionDate else { return nil }
            return RelayTodos.Done(id: one.calendarItemIdentifier, title: title, at: at)
        }
    }

    // MARK: For the rest of Lens

    /// What the relay may have of them, or nil when they cannot be read. With Reminders off as the to-dos that is nothing.
    func forRelay() async -> [ReminderItem]? {
        guard remindersOn else { return [] }
        look()
        guard reminders == .full, await read() else { return nil }
        // Asked again: it may have been switched off while they were read.
        return book.forRelay(on: remindersOn, in: pick?.found(in: lists).ids, Date()).map(Self.item)
    }

    private static func item(_ one: HeldReminder) -> ReminderItem { ReminderItem(title: one.title, due: one.due.map(stamp)) }

    /// As the brain on the phone takes them: the lists chosen, the soonest first. Empty when they may not be read.
    func upcoming() async -> [ReminderItem] {
        look()
        guard reminders == .full, await read() else { return [] }
        let chosen = remindersOn ? pick?.found(in: lists).ids : nil
        return book.shown(in: chosen, Date()).prefix(30).map(Self.item)
    }
}

/// One answer, from whichever comes first.
private final class Once<T: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private var waiting: CheckedContinuation<T, Never>?

    func wait(_ continuation: CheckedContinuation<T, Never>) { lock.withLock { waiting = continuation } }

    @discardableResult
    func say(_ value: T) -> Bool {
        let one = lock.withLock {
            defer { waiting = nil }
            return waiting
        }
        one?.resume(returning: value)
        return one != nil
    }
}
