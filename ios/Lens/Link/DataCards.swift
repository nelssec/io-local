import Foundation
import Observation

/// One card made of data on a dashboard: a label, and one value out of what an address answers in JSON. It is set up in
/// Lens and fetched by Lens; the dashboard has only the card's number, and the glasses only the label and the value.
struct DataCard: Codable, Sendable, Equatable {
    static let labelBytes = 16, valueBytes = 20
    /// How often it is fetched, in minutes; never more often than the first.
    static let paces = [5, 15, 30, 60, 180, 720]

    var label = ""
    var address = ""
    /// Where in the answer the value is: `main.temp`, `items[0].price`. Empty is the answer itself.
    var path = ""
    var minutes = 15
    /// The host the wearer said yes to. Another host in the address needs another yes.
    var allowed = ""

    var pace: TimeInterval { Double(min(1440, max(Self.paces[0], minutes))) * 60 }
    /// How long after it was fetched a value holds good: a try or two may fail.
    var holds: TimeInterval { max(3 * pace, 900) }

    /// The host of an address a card may have, or what is wrong with it. The rules are those of the hosted apps, but for
    /// addresses at home, which a card has none of.
    static func host(_ address: String) -> Result<String, DashboardFiles.Problem> {
        guard address.utf8.count <= 1024, let url = URL(string: address), let raw = url.host(), let host = HostedNet.plainHost(raw) else { return .failure(.init(words: "This is not an address on the internet.")) }
        switch HostedNet.check(url, manifest: [host], approved: [host]) {
        case .success(.open(let host)): return .success(host)
        case .success(.home): return .failure(.init(words: "This is not an address on the internet."))
        case .failure(.never(let host)): return .failure(.init(words: "Lens never asks \(host) for anything. It is on the list that is always refused."))
        case .failure(.notSecure): return .failure(.init(words: "The address has to begin with https."))
        case .failure: return .failure(.init(words: "This is not an address on the internet."))
        }
    }

    var problem: String? {
        guard !GlassesWire.text(label, bytes: Self.labelBytes).isEmpty else { return "Give it a label." }
        switch Self.host(address) {
        case .failure(let problem): return problem.words
        case .success(let host): return host == allowed ? nil : "Allow \(host) first."
        }
    }
}

/// A value out of JSON by a path, and what there is to choose from.
enum DataPath {
    private enum Step { case key(String), at(Int) }

    private static func steps(_ path: String) -> [Step]? {
        var steps: [Step] = [], rest = Substring(path.trimmingCharacters(in: .whitespaces))
        while !rest.isEmpty {
            if rest.first == "[" {
                guard let end = rest.firstIndex(of: "]"), let at = Int(rest[rest.index(after: rest.startIndex)..<end]), at >= 0 else { return nil }
                steps.append(.at(at))
                rest = rest[rest.index(after: end)...]
            } else {
                if rest.first == "." { rest = rest.dropFirst() }
                let end = rest.firstIndex { $0 == "." || $0 == "[" } ?? rest.endIndex
                guard end > rest.startIndex else { return nil }
                steps.append(.key(String(rest[..<end])))
                rest = rest[end...]
            }
            guard steps.count <= 16 else { return nil }
        }
        return steps
    }

    static func value(_ data: Data, _ path: String) -> String? {
        guard var here = try? JSONSerialization.jsonObject(with: data, options: .fragmentsAllowed), let steps = steps(path) else { return nil }
        for step in steps {
            switch step {
            case .key(let key):
                guard let next = (here as? [String: Any])?[key] else { return nil }
                here = next
            case .at(let at):
                guard let list = here as? [Any], list.indices.contains(at) else { return nil }
                here = list[at]
            }
        }
        return words(here)
    }

    /// A number, some words, or yes and no. Not a list, and not nothing.
    private static func words(_ value: Any) -> String? {
        if let text = value as? String {
            let plain = GlassesWire.text(text, bytes: 200)
            return plain.isEmpty ? nil : plain
        }
        guard let number = value as? NSNumber else { return nil }
        if CFGetTypeID(number) == CFBooleanGetTypeID() { return number.boolValue ? "Yes" : "No" }
        let double = number.doubleValue
        guard double.isFinite, abs(double) < 1e15 else { return number.stringValue }
        if double == double.rounded() { return String(Int64(double)) }
        // 21.400000000000002 is 21.4. A small one keeps its first figures.
        var text = String(format: abs(double) < 0.01 ? "%.6f" : "%.4f", locale: Locale(identifier: "en_US_POSIX"), double)
        while text.hasSuffix("0") { text.removeLast() }
        if text.hasSuffix(".") { text.removeLast() }
        return text
    }

    /// The values in an answer with their paths, for choosing one. Names a path could not say are passed over.
    static func all(_ data: Data, most: Int = 60) -> [(path: String, value: String)] {
        guard let top = try? JSONSerialization.jsonObject(with: data, options: .fragmentsAllowed) else { return [] }
        var found: [(path: String, value: String)] = []
        func look(_ value: Any, _ path: String, _ depth: Int) {
            guard found.count < most, depth <= 8 else { return }
            if let parts = value as? [String: Any] {
                for key in parts.keys.sorted() where !key.isEmpty && !key.contains(where: { ".[]".contains($0) }) && key.trimmingCharacters(in: .whitespaces) == key {
                    look(parts[key]!, path.isEmpty ? key : path + "." + key, depth + 1)
                }
            } else if let list = value as? [Any] {
                for (at, one) in list.prefix(10).enumerated() { look(one, path + "[\(at)]", depth + 1) }
            } else if let words = words(value) {
                found.append((path, words))
            }
        }
        look(top, "", 0)
        return found
    }
}

/// The data cards: what the wearer set up, what was last fetched, and when to fetch again. Asked every 15 seconds while the
/// glasses are connected and never otherwise; nearly every time there is nothing to do, and nothing goes over the network.
@MainActor @Observable
final class DataCards {
    static let count = 3

    struct Held: Codable, Sendable, Equatable {
        var card: DataCard
        var value: String?
        /// When the value was fetched.
        var at: Date?
        /// Why the last try brought nothing.
        var trouble: String?
    }

    /// For the glasses, and what tells one state from another: a value that is only older is the same state.
    struct Wire: Sendable, Equatable {
        var text: String
        var state: String
    }

    typealias Get = @Sendable (_ card: DataCard, _ number: Int) async throws -> Data

    private struct Kept: Codable {
        var held: [Held?]
        /// When each address was last asked, whatever came of it. It outlives Lens, so that starting it again asks for nothing.
        var asked: [String: Date]
    }

    private(set) var held: [Held?] = Array(repeating: nil, count: DataCards.count)
    @ObservationIgnored private var asked: [String: Date] = [:]
    @ObservationIgnored private var busy: Set<Int> = []
    /// The last answer of an address looked at in the set-up: choosing another value in it needs no second request.
    @ObservationIgnored private var answers: [String: Data] = [:]
    @ObservationIgnored private let file: URL
    @ObservationIgnored private let get: Get
    @ObservationIgnored private let now: @Sendable () -> Date

    init(folder: URL, now: @escaping @Sendable () -> Date = { Date() }, get: @escaping Get = DataCards.fetch) {
        (file, self.now, self.get) = (folder.appending(path: "cards.json", directoryHint: .notDirectory), now, get)
        if let data = try? Data(contentsOf: file), let kept = try? JSONDecoder().decode(Kept.self, from: data), kept.held.count == Self.count {
            (held, asked) = (kept.held, kept.asked)
        }
    }

    private func save() {
        var folder = file.deletingLastPathComponent()
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        // An address may have a key in it, so it is in no backup.
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? folder.setResourceValues(values)
        asked = asked.filter { abs(now().timeIntervalSince($0.value)) < 86_400 }
        guard let data = try? JSONEncoder().encode(Kept(held: held, asked: asked)) else { return }
        #if os(iOS)
        try? data.write(to: file, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        #else
        try? data.write(to: file, options: .atomic)
        #endif
    }

    // MARK: Set up

    /// `number` counts from 0. A value from the same place is kept.
    func set(_ card: DataCard, at number: Int) throws {
        guard held.indices.contains(number) else { return }
        if let problem = card.problem { throw DashboardFiles.Problem(words: problem) }
        var next = Held(card: card)
        if let old = held[number], old.card.address == card.address, old.card.path == card.path { (next.value, next.at, next.trouble) = (old.value, old.at, old.trouble) }
        if let data = answers[card.address], let at = asked[card.address] { take(data, into: &next, at) }
        held[number] = next
        answers = [:]
        save()
    }

    func remove(at number: Int) {
        guard held.indices.contains(number) else { return }
        held[number] = nil
        save()
    }

    /// Ask the address once while it is set up, for its values. The same address is not asked again within five minutes.
    func look(_ card: DataCard, at number: Int) async throws -> [(path: String, value: String)] {
        var card = card
        if card.label.isEmpty { card.label = "-" }
        if let problem = card.problem { throw DashboardFiles.Problem(words: problem) }
        if answers[card.address] == nil {
            guard rested(card.address, DataCard.paces[0] * 60) else { throw DashboardFiles.Problem(words: "This address was asked less than five minutes ago. Try again in a little while.") }
            asked[card.address] = now()
            save()
            do { answers[card.address] = try await get(card, number + 1) } catch { throw DashboardFiles.Problem(words: Self.words(error)) }
        }
        let found = DataPath.all(answers[card.address] ?? Data())
        guard !found.isEmpty else { throw DashboardFiles.Problem(words: "The answer has no values in JSON.") }
        return found
    }

    // MARK: Fetching

    private func rested(_ address: String, _ seconds: Int) -> Bool {
        guard let last = asked[address] else { return true }
        // A clock set back does not stop it for good.
        return abs(now().timeIntervalSince(last)) >= Double(seconds)
    }

    /// Fetch what is due, and tell how things stand.
    func turn() async -> Wire {
        for number in held.indices {
            guard let one = held[number], !busy.contains(number), rested(one.card.address, Int(one.card.pace)) else { continue }
            busy.insert(number)
            defer { busy.remove(number) }
            asked[one.card.address] = now()
            save()
            var answer: Result<Data, any Error>
            do { answer = .success(try await get(one.card, number + 1)) } catch { answer = .failure(error) }
            // Two cards of one address are one request.
            for at in held.indices {
                guard var held = held[at], held.card.address == one.card.address, held.card.allowed == one.card.allowed else { continue }
                switch answer {
                case .success(let data): take(data, into: &held, now())
                case .failure(let error): held.trouble = Self.words(error)
                }
                self.held[at] = held
            }
            save()
        }
        return wire
    }

    private func take(_ data: Data, into held: inout Held, _ at: Date) {
        if let value = DataPath.value(data, held.card.path) {
            (held.value, held.at, held.trouble) = (value, at, nil)
        } else {
            held.trouble = "There is no value at \(held.card.path.isEmpty ? "the top" : held.card.path) in the answer."
        }
    }

    /// Three parts a card, for all of them (`FIELD_DATA_CARDS` in `dashboard_wire.rs`): how many minutes more it holds, its
    /// label and its value. The glasses count the minutes themselves, so nothing is sent while nothing new was fetched.
    var wire: Wire {
        var text: [String] = [], state: [String] = []
        for one in held {
            let label = one.map { GlassesWire.text($0.card.label, bytes: DataCard.labelBytes) } ?? ""
            let value = one?.value.map { GlassesWire.text($0, bytes: DataCard.valueBytes) } ?? ""
            let left = one.flatMap { one in one.at.map { min(one.card.holds, one.card.holds - now().timeIntervalSince($0)) } } ?? 0
            text += [String(max(0, Int(left / 60))), label, value]
            state += ["\(one?.at?.timeIntervalSince1970 ?? 0)", "\(one?.card.minutes ?? 0)", label, value]
        }
        return Wire(text: text.joined(separator: GlassesWire.separator), state: state.joined(separator: GlassesWire.separator))
    }

    /// For trying a dashboard on in the creator: `[label, value, old]`, or nil for a card that is not set up.
    var shown: [[String: Any]?] {
        held.map { one in
            one.map { ["label": $0.card.label, "value": $0.value ?? "", "old": $0.at.map { [now] at in now().timeIntervalSince(at) >= one!.card.holds } ?? false] }
        }
    }

    private static func words(_ error: any Error) -> String {
        switch error {
        case let error as DashboardFiles.Problem: error.words
        case let error as HostedNet.Refusal: "Not fetched: \(error.words)."
        case let error as HostedCanvas.Problem: "Not fetched: \(error.words)."
        default: "The address did not answer."
        }
    }

    /// Through the hosted apps' way out, which judges the address and every redirect again, and keeps no cookies.
    nonisolated static let fetch: Get = { card, number in
        let way = HostedFetch(app: "data card \(number)", leave: .init(manifest: [card.allowed], approved: [card.allowed])) { LinkJournal.note($0) }
        defer { way.close() }
        let answer = try await way.fetch(.init(url: card.address, headers: ["Accept": "application/json"]))
        guard (200..<300).contains(answer.status) else { throw DashboardFiles.Problem(words: "The address answered with error \(answer.status).") }
        return answer.body
    }
}
