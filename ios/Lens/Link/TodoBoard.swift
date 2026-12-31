import Foundation
import Observation

/// A to-do on the phone's own page of them.
struct TodoItem: Sendable, Equatable, Identifiable {
    var id: String
    var title: String
    /// When it is due, in a word or two, or "".
    var due = ""
    /// It comes again: done means this time only, and removed means all of it.
    var repeats = false
    /// As its place knows the time: given back whole when one that was done is put back.
    var when: String?
}

/// Where the to-dos are: Apple Reminders, or the relay.
protocol TodoPlace: Sendable {
    /// Those for the glasses, in their order.
    func open() async throws -> [TodoItem]
    func add(_ title: String) async throws
    func finish(_ item: TodoItem) async throws
    func putBack(_ item: TodoItem) async throws
    func remove(_ item: TodoItem) async throws
}

/// The to-do list on the phone. It is read when the page opens, after each change made there, and when Lens hears of a change
/// elsewhere while the page is open; never on a clock.
@MainActor @Observable
final class TodoBoard {
    static let shared = TodoBoard()
    static let longest = 80

    private(set) var open: [TodoItem] = []
    /// Marked done here since the page was opened, the last one first: they can be put back.
    private(set) var done: [TodoItem] = []
    private(set) var problem: String?
    private(set) var loaded = false
    /// How many there are, as Lens last heard for the glasses or read here. Nothing is asked for its sake.
    private(set) var count: Int?
    @ObservationIgnored private var place: (any TodoPlace)?
    @ObservationIgnored private var page: UUID?
    /// Goes up with every reading, so that a slow one from before does not stand for a later one.
    @ObservationIgnored private var reading = 0

    /// `page` is the one that shows it: unfolding the phone makes a new page before the old one is gone.
    func show(_ place: (any TodoPlace)?, page: UUID = UUID()) async {
        self.page = page
        (self.place, open, done, problem, loaded) = (place, [], [], nil, false)
        await load()
    }

    func hide(page: UUID? = nil) {
        guard page == nil || page == self.page else { return }
        reading += 1
        (place, open, done, problem, loaded) = (nil, [], [], nil, false)
    }

    func heard(count new: Int?) { if count != new { count = new } }

    /// Something changed on the glasses, in Reminders or at the relay. Nothing happens while the page is closed.
    func touched() {
        guard place != nil else { return }
        Task { await load() }
    }

    func load() async {
        guard let place else { return }
        reading += 1
        let mine = reading
        do {
            let found = try await place.open()
            guard mine == reading else { return }
            open = found
            heard(count: found.count)
            // Put back elsewhere, or come round again.
            done.removeAll { one in found.contains { $0.id == one.id || $0.title == one.title } }
            loaded = true
        } catch {
            guard mine == reading else { return }
            problem = RelayCall.problem(error) ?? problem
        }
    }

    /// Whether it was added.
    func add(_ raw: String) async -> Bool {
        let title = String(raw.split(whereSeparator: \.isWhitespace).joined(separator: " ").prefix(Self.longest))
        guard !title.isEmpty else { return false }
        guard await change({ try await $0.add(title) }) else { return false }
        if loaded, problem == nil, !open.contains(where: { ReminderBook.plain($0.title) == ReminderBook.plain(title) }) {
            problem = "It is in Reminders, in a list your glasses do not show."
        }
        return true
    }

    func finish(_ item: TodoItem) async {
        open.removeAll { $0.id == item.id }
        guard await change({ try await $0.finish(item) }), !item.repeats, !open.contains(where: { $0.id == item.id }) else { return }
        done = [item] + done.filter { $0.id != item.id }
    }

    func putBack(_ item: TodoItem) async {
        if await change({ try await $0.putBack(item) }) { done.removeAll { $0.id == item.id } }
    }

    func remove(_ item: TodoItem) async {
        open.removeAll { $0.id == item.id }
        await change { try await $0.remove(item) }
    }

    /// The list is read again either way: what could not be done is back on it.
    @discardableResult
    private func change(_ work: @Sendable (any TodoPlace) async throws -> Void) async -> Bool {
        guard let place else { return false }
        problem = nil
        // A reading begun before this is of a list that is no more.
        reading += 1
        var went = true
        do { try await work(place) } catch {
            went = false
            problem = RelayCall.words(error)
        }
        await load()
        return went
    }
}

extension RelayTodos {
    /// The relay's to-dos in the order it gives them to the glasses: what is due first, then the newest.
    static func shown(_ todos: [Todo], _ now: Date, date: (String) -> Date?) -> [TodoItem] {
        todos.map { ($0, $0.due.flatMap(date)) }.sorted { a, b in
            let (first, second) = (a.1 ?? .distantFuture, b.1 ?? .distantFuture)
            return first != second ? first < second : a.0.at > b.0.at
        }.map { TodoItem(id: $0.id ?? $0.title, title: $0.title, due: $1.map { DayWords.due($0, now) } ?? "", when: $0.due) }
    }
}
