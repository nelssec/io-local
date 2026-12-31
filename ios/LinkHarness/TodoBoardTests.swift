import Foundation

/// Stands in for Reminders or the relay.
private actor FakePlace: TodoPlace {
    var all: [TodoItem] = []
    var fails = false
    var reads = 0
    var slow = Duration.zero

    func set(_ change: @Sendable (isolated FakePlace) -> Void) { change(self) }
    private func check() throws { if fails { throw DashboardFiles.Problem(words: "It did not work.") } }
    func open() async throws -> [TodoItem] {
        reads += 1
        let now = all
        try? await Task.sleep(for: slow)
        return now
    }
    func add(_ title: String) async throws { try check(); all.append(.init(id: title, title: title)) }
    func finish(_ item: TodoItem) async throws { try check(); all.removeAll { $0.id == item.id } }
    func putBack(_ item: TodoItem) async throws { try check(); all.append(item) }
    func remove(_ item: TodoItem) async throws { try check(); all.removeAll { $0.id == item.id } }
}

@MainActor func todoBoardTests() async {
    let place = FakePlace(), board = TodoBoard()
    @MainActor func titles() -> [String] { board.open.map(\.title) }

    await test("to-dos in Lens: added, done, put back and removed, and what goes wrong puts the row back") {
        await place.set { $0.all = [.init(id: "a", title: "Send the deck"), .init(id: "b", title: "Water plants", repeats: true)] }
        try expect(board.count == nil, "a count from nowhere")
        await board.show(place)
        try expect(board.loaded && board.count == 2 && titles() == ["Send the deck", "Water plants"], "\(titles())")
        let added = await board.add("  Buy \n  milk "), empty = await board.add("  ")
        try expect(added && !empty && titles().last == "Buy milk", "\(titles())")
        let first = board.open[0], second = board.open[1]
        await board.finish(first)
        await board.finish(second)
        // One that repeats cannot be put back: it has already moved on to its next time.
        try expect(titles() == ["Buy milk"] && board.done == [first], "\(titles()) \(board.done)")
        await board.putBack(first)
        try expect(titles() == ["Buy milk", "Send the deck"] && board.done.isEmpty, "\(titles()) \(board.done)")
        await board.remove(board.open[0])
        try expect(titles() == ["Send the deck"] && board.count == 1 && board.done.isEmpty && board.problem == nil, "\(titles())")
        await place.set { $0.fails = true }
        await board.finish(first)
        try expect(titles() == ["Send the deck"] && board.done.isEmpty && board.problem == "It did not work.", "\(titles()) \(board.problem ?? "nil")")
        let refused = await board.add("More")
        try expect(!refused, "said to be added")
        await place.set { $0.fails = false }
    }

    await test("to-dos in Lens: a tick on the glasses shows while the page is open, an old reading never stands, and closed it reads nothing") {
        await place.set { $0.all = [] }
        board.touched()
        for _ in 0..<100 where !board.open.isEmpty { try await Task.sleep(for: .milliseconds(10)) }
        try expect(board.open.isEmpty, "the tick does not show")
        // A slow reading from before the change comes in after it.
        await place.set { place in
            place.all = [.init(id: "old", title: "Old")]
            place.slow = .milliseconds(300)
        }
        board.touched()
        try await Task.sleep(for: .milliseconds(100))
        await place.set { place in
            place.all = []
            place.slow = .zero
        }
        _ = await board.add("New")
        try await Task.sleep(for: .milliseconds(400))
        try expect(titles() == ["New"], "\(titles())")
        let page = UUID()
        await board.show(place, page: page)
        // Unfolding: the page that goes is not the one that shows it now.
        board.hide(page: UUID())
        try expect(titles() == ["New"], "cleared by a page that was gone")
        board.hide(page: page)
        let reads = await place.reads
        board.touched()
        await board.load()
        try await Task.sleep(for: .milliseconds(50))
        let after = await place.reads
        try expect(after == reads && board.open.isEmpty && board.count == 1, "read with the page closed")
        board.heard(count: 4)
        try expect(board.count == 4, "not what the glasses were told")
    }

    await test("to-dos in Lens: the relay's stand in the order of the glasses, with its own name for each") {
        let now = Date(), stamp = ISO8601DateFormatter()
        let shown = RelayTodos.shown([
            .init(title: "Older", due: nil, at: now - 500, id: "1"), .init(title: "Newer", due: nil, at: now - 5, id: "2"),
            .init(title: "Late", due: stamp.string(from: now - 7300), at: now - 900), .init(title: "Odd", due: "soon", at: now - 1000, id: "4"),
        ], now) { stamp.date(from: $0) }
        try expect(shown.map(\.title) == ["Late", "Newer", "Older", "Odd"] && shown.map(\.id) == ["Late", "2", "1", "4"], "\(shown)")
        try expect(shown[0].due == "overdue 2h" && shown[0].when != nil && shown[1].due.isEmpty, "\(shown[0])")
    }
}
