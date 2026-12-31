import Foundation

/// What a stand-in for the addresses was asked, and what it answers.
private final class Addresses: @unchecked Sendable {
    private let lock = NSLock()
    private var asked: [String] = [], reply: Data?, clock = Date(timeIntervalSince1970: 1_800_000_000)
    var log: [String] { lock.withLock { asked } }
    var now: Date { lock.withLock { clock } }
    func answer(_ text: String?) { lock.withLock { reply = text.map { Data($0.utf8) } } }
    func pass(_ minutes: Double) { lock.withLock { clock += minutes * 60 } }
    func get(_ card: DataCard) throws -> Data {
        try lock.withLock {
            asked.append(card.address)
            guard let reply else { throw URLError(.timedOut) }
            return reply
        }
    }
}

@MainActor func dataCardTests() async {
    let us = "\u{1F}"
    func card(_ label: String, _ address: String, _ path: String, _ minutes: Int = 5, allowed: String? = nil) -> DataCard {
        DataCard(label: label, address: address, path: path, minutes: minutes, allowed: allowed ?? URL(string: address)?.host() ?? "")
    }

    await test("data cards: a value is found in JSON by its path, and said shortly") {
        let json = Data(#"{"main":{"temp":21.400000000000002,"wet":false,"big":1234567,"none":null},"rows":[{"rate":0.00123,"name":" Gr\u00fcn\n one "},{"rate":-3.0}],"odd.key":1}"#.utf8)
        for (path, value) in [("main.temp", "21.4"), ("main.wet", "No"), ("main.big", "1234567"), ("rows[0].rate", "0.00123"), ("rows[0].name", "Gr\u{FC}n one"), ("rows[1].rate", "-3")] {
            try expect(DataPath.value(json, path) == value, "\(path): \(DataPath.value(json, path) ?? "nil")")
        }
        for path in ["", "main", "rows", "main.none", "rows[2].rate", "rows[-1]", "rows[x]", "rows[", "main..temp", "main.temp.more", String(repeating: "a.", count: 40)] {
            try expect(DataPath.value(json, path) == nil, "\(path) gave something")
        }
        try expect(DataPath.value(Data("7".utf8), "") == "7" && DataPath.value(Data("<html>".utf8), "") == nil, "a bare answer")
        try expect(DataPath.all(json).map(\.path) == ["main.big", "main.temp", "main.wet", "rows[0].name", "rows[0].rate", "rows[1].rate"], "\(DataPath.all(json).map(\.path))")
        try expect(DataPath.all(json).allSatisfy { DataPath.value(json, $0.path) == $0.value }, "a path to choose leads elsewhere")
    }

    await test("data cards: only an https address on the internet that was allowed, and never one on the refused list") {
        try expect(card("A", "https://api.example.com/v1?key=a", "x").problem == nil, "a good one")
        for address in ["", "api.example.com", "http://api.example.com/", "https://api.example.com:8443/", "https://192.168.1.5/", "https://1.2.3.4/", "https://box.local/", "https://a:b@example.com/", "file:///etc/hosts", "https://api.rayneo.com/", "https://x.aliyuncs.com/", "https://weather.com.cn/"] {
            try expect(card("A", address, "x").problem != nil, "\(address) was taken")
        }
        try expect(card("A", "https://api.example.com/", "x", allowed: "example.com").problem == "Allow api.example.com first.", "another host's yes")
        try expect(card("\u{1F35E}", "https://api.example.com/", "x").problem != nil, "no label")
        // What the real way out does with one that got by all the same: refused before anything is sent.
        do {
            _ = try await DataCards.fetch(card("A", "https://api.rayneo.com/", "x"), 1)
            throw Failed(message: "it was asked")
        } catch is HostedNet.Refusal {}
    }

    await test("data cards: each is fetched at its own pace and never within five minutes, the last value is kept, and an end of Lens changes nothing") {
        let folder = FileManager.default.temporaryDirectory.appending(path: "lens-cards-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        let net = Addresses()
        @MainActor func open() -> DataCards { DataCards(folder: folder, now: { net.now }, get: { card, _ in try net.get(card) }) }
        var cards = open()
        try expect(await cards.turn().text == [String](repeating: "0\(us)\(us)", count: 3).joined(separator: us) && net.log.isEmpty, "none are set up")
        net.answer(#"{"t":21.4,"h":40}"#)
        // Looking at the values is the first fetch; choosing another one and saving need no more.
        let one = card("Office", "https://a.example/x", "t")
        try expect(await cards.look(one, at: 0).map(\.path) == ["h", "t"], "the values")
        _ = try await cards.look(one, at: 0)
        try cards.set(one, at: 0)
        try cards.set(card("Damp", "https://a.example/x", "h", 15), at: 2)
        try expect(await cards.turn().text.hasPrefix("15\(us)Office\(us)21.4\(us)0\(us)\(us)\(us)") && net.log.count == 1, "\(net.log.count) requests, \(cards.wire.text)")
        // Every 15 seconds for an hour: one request in five minutes for the two cards of one address.
        let state = cards.wire.state
        for _ in 0..<19 { net.pass(0.25); _ = await cards.turn() }
        try expect(net.log.count == 1 && cards.wire.state == state && cards.wire.text != "", "asked again after \(net.log.count)")
        for _ in 0..<(240 - 19) { net.pass(0.25); _ = await cards.turn() }
        try expect(net.log.count == 13 && cards.wire.state != state, "\(net.log.count) requests in an hour")
        // Started again at once: nothing is asked, and the value is there.
        cards = open()
        try expect(await cards.turn().text.contains("Office\(us)21.4") && net.log.count == 13, "after a start")
        // No answer: the value stays, is old after a quarter of an hour, and is tried for at the same pace.
        net.answer(nil)
        let last = cards.wire.state
        for _ in 0..<80 { net.pass(0.25); _ = await cards.turn() }
        try expect(net.log.count == 17 && cards.wire.state == last && cards.wire.text.hasPrefix("0\(us)Office\(us)21.4"), "\(net.log.count) requests, \(cards.wire.text)")
        try expect(cards.held[0]?.trouble == "The address did not answer." && cards.shown[0]?["old"] as? Bool == true, "the trouble")
        // An answer without the value is no value either.
        net.answer("{}")
        net.pass(5)
        _ = await cards.turn()
        try expect(cards.held[0]?.value == "21.4" && cards.held[0]?.trouble == "There is no value at t in the answer.", cards.held[0]?.trouble ?? "nil")
        // Set up again within five minutes: the same address is not asked, whoever asks.
        do {
            _ = try await cards.look(one, at: 0)
            throw Failed(message: "asked again")
        } catch let problem as DashboardFiles.Problem { try expect(problem.words.contains("less than five minutes"), problem.words) }
        cards.remove(at: 0)
        cards.remove(at: 2)
        net.pass(600)
        try expect(await cards.turn().text == "0\(us)\(us)\(us)0\(us)\(us)\(us)0\(us)\(us)", "removed")
        try expect(net.log.count == 18, "asked for a card that is gone")
        // All of them at their longest are what the glasses take.
        for number in 0..<3 { try cards.set(card(String(repeating: "w", count: 30), "https://b.example/\(number)", "t", 1440), at: number) }
        net.answer(#"{"t":"\#(String(repeating: "v", count: 60))"}"#)
        try expect(await cards.turn().text.utf8.count <= GlassesWire.Field.dataCards.capacity, "\(cards.wire.text.utf8.count) bytes")
    }

    await test("data cards: the glasses are told when one was fetched, and otherwise nothing") {
        let sentBefore = await responder.written.filter { $0.range(of: Data("\"dataCards\"".utf8)) != nil }.count
        await desktop.set(cards: .init(text: "15\(us)Office\(us)21.4\(us)0\(us)\(us)\(us)0\(us)\(us)", state: "a"))
        for text in ["14", "13"] {
            bridge.post(.refresh)
            try await Task.sleep(for: .milliseconds(200))
            await desktop.set(cards: .init(text: "\(text)\(us)Office\(us)21.4\(us)0\(us)\(us)\(us)0\(us)\(us)", state: "a"))
        }
        await desktop.set(cards: .init(text: "15\(us)Office\(us)21.4\(us)0\(us)\(us)\(us)0\(us)\(us)", state: "b"))
        bridge.post(.refresh)
        try await Task.sleep(for: .milliseconds(200))
        let sent = await responder.written.filter { $0.range(of: Data("\"dataCards\"".utf8)) != nil }.count - sentBefore
        await desktop.set(cards: nil)
        try expect(sent == 2, "sent \(sent) times")
    }
}
