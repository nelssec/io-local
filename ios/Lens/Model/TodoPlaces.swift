import Foundation

/// Apple Reminders, with or without a relay: the lists the glasses show, and new ones in the list chosen for them.
struct ReminderPlace: TodoPlace {
    func open() async throws -> [TodoItem] { try await DayKeeper.shared.board() }
    func add(_ title: String) async throws { try await DayKeeper.shared.addHere(title) }
    func finish(_ item: TodoItem) async throws { try await DayKeeper.shared.done(item.id) }
    func putBack(_ item: TodoItem) async throws { try await DayKeeper.shared.putBack(item.id) }
    func remove(_ item: TodoItem) async throws { try await DayKeeper.shared.delete(item.id) }
}

/// The relay's own list, where Apple Reminders are not the to-dos.
struct RelayPlace: TodoPlace {
    let relay: Relay

    func open() async throws -> [TodoItem] {
        let all = try await relay.todos().open
        return await RelayTodos.shown(all, Date()) { RemindersBridge.date($0) }
    }
    func add(_ title: String) async throws { try await tell { try await relay.addTodo(title, due: nil) } }
    func finish(_ item: TodoItem) async throws { try await tell { try await relay.todoDone(item.title) } }
    func putBack(_ item: TodoItem) async throws { try await tell { try await relay.addTodo(item.title, due: item.when) } }
    func remove(_ item: TodoItem) async throws { try await tell { try await relay.removeTodo(item.id) } }

    /// The glasses are told with a look at the relay right after.
    private func tell(_ work: () async throws -> Void) async throws {
        do { try await work() } catch RelayError.server(404, _) { throw DashboardFiles.Problem(words: "Your relay does not know that one, or needs an update for this.") }
        await GlassesLink.shared.post(.fetch)
    }
}
