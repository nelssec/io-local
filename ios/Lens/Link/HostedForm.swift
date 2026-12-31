import Foundation

/// The parts of an app's form that the app itself may fill while it runs: the entries of a list
/// its manifest marked `"from": "app"`, and one short line of status for a card. All of it is data.
/// Lens draws the form, clips every text, and takes no picture, link or field from an app.

/// One entry the owner can choose.
struct HostedItem: Sendable, Equatable, Codable, Identifiable {
    var value: String
    var label = ""
    var detail = ""
    var group = ""
    var icon = ""
    var id: String { value }

    static let maxItems = 400
    static let maxValueBytes = 128
    static let maxLabel = 60, maxDetail = 80, maxGroup = 40

    static func isValue(_ text: String) -> Bool { (1...maxValueBytes).contains(text.utf8.count) && line(text, maxValueBytes) == text }

    /// An app's words as Lens shows them: one line, with nothing in it that hides, turns or stacks letters.
    static func line(_ raw: String, _ most: Int) -> String {
        var out = String.UnicodeScalarView()
        for scalar in raw.unicodeScalars.prefix(most * 8) {
            switch scalar.properties.generalCategory {
            case .control, .lineSeparator, .paragraphSeparator: out.append(" ")
            case .format, .surrogate, .privateUse, .unassigned: break
            default: out.append(scalar)
            }
        }
        var text = String(String(out).trimmingCharacters(in: .whitespaces).prefix(most))
        while text.utf8.count > most * 4 { text.removeLast() }
        return text.trimmingCharacters(in: .whitespaces)
    }

    func matches(_ search: String) -> Bool {
        search.isEmpty || [label, detail, group, value].contains { $0.localizedCaseInsensitiveContains(search) }
    }
}

/// A folder the owner made, with what is in it in the owner's order.
struct HostedFolder: Sendable, Equatable, Codable {
    var name: String
    var items: [String]

    static let maxFolders = 12
    static let maxName = 40
    static let maxItems = 50
    /// In all folders together.
    static let maxTogether = 200
}

/// The icons an app may name. The pictures are Apple's, chosen here; an app brings none.
enum HostedIcon {
    static let other = "square.grid.2x2"
    static let symbols: [String: String] = [
        "home": "house", "lock": "lock", "shield": "shield", "key": "key", "light": "lightbulb", "switch": "switch.2", "plug": "powerplug", "power": "power",
        "thermometer": "thermometer.medium", "fan": "fan", "blinds": "blinds.vertical.closed", "door": "door.left.hand.closed", "window": "window.vertical.closed",
        "camera": "video", "speaker": "hifispeaker", "tv": "tv", "music": "music.note", "sensor": "sensor", "motion": "figure.walk", "water": "drop", "battery": "battery.75",
        "car": "car", "scene": "wand.and.stars", "script": "scroll", "person": "person", "calendar": "calendar", "bell": "bell", "cloud": "cloud", "sun": "sun.max", "moon": "moon",
        "link": "link", "wifi": "wifi", "server": "server.rack", "layers": "square.3.layers.3d", "folder": "folder", "list": "list.bullet", "glasses": "eyeglasses",
        "gear": "gearshape", "star": "star", "heart": "heart", "map": "map", "clock": "clock", "chart": "chart.bar", "tag": "tag", "info": "info.circle",
    ]
    static func symbol(_ name: String) -> String { symbols[name] ?? other }
}

/// A card of the form, as the manifest lays it out.
struct HostedSection: Sendable, Equatable, Identifiable {
    var key: String
    var title: String
    var icon = ""
    var fields: [String]
    var id: String { key }

    static let maxSections = 8

    /// `sections` of a manifest. As for the fields, what is not understood is a mistake and said.
    static func list(_ raw: Any?, _ fields: [HostedField]) throws -> [HostedSection] {
        func problem(_ words: String) -> HostedPackage.Problem { .init(words: "The app's sections cannot be used: \(words).") }
        guard let raw else { return [] }
        guard let rows = raw as? [Any], rows.count <= maxSections else { throw problem("\"sections\" has to be a list of at most \(maxSections)") }
        var sections: [HostedSection] = [], placed: Set<String> = []
        for (at, row) in rows.enumerated() {
            guard let row = row as? [String: Any], let key = row["key"] as? String, HostedField.isKey(key) else { throw problem("section \(at + 1) needs a key: a small letter, then up to 31 letters, digits or _") }
            guard !sections.contains(where: { $0.key == key }) else { throw problem("two have the key \"\(key)\"") }
            guard let title = row["title"] as? String, !title.isEmpty, title == HostedItem.line(title, HostedField.maxLabel) else { throw problem("\"\(key)\" needs a title of one line, at most \(HostedField.maxLabel) characters") }
            guard let names = row["fields"] as? [String], !names.isEmpty else { throw problem("\"\(key)\" needs its fields") }
            for name in names {
                guard fields.contains(where: { $0.key == name }) else { throw problem("there is no field \"\(name.prefix(32))\"") }
                guard placed.insert(name).inserted else { throw problem("\"\(name)\" is there twice") }
            }
            if let icon = row["icon"], !(icon is String) { throw problem("the icon of \"\(key)\" is a name") }
            if let odd = row.keys.filter({ !["key", "title", "icon", "fields"].contains($0) }).min() { throw problem("\"\(key)\" has \"\(odd.prefix(30))\", which Lens does not know") }
            sections.append(.init(key: key, title: title, icon: row["icon"] as? String ?? "", fields: names))
        }
        return sections
    }
}

/// What an app says about a card.
struct HostedStatus: Sendable, Equatable {
    enum Tone: String, Sendable { case ok, warn, off }
    static let maxText = 40
    var text: String
    var tone: Tone
}

/// What one app has filled in and what its owner chose from it, in a file of its own: on this phone
/// only and in no backup, like all an app saves. What an app says about a card is not written down.
final class HostedLists: @unchecked Sendable {
    static let offersAMinute = 20, statusesAMinute = 60

    private let storage: HostedStorage
    private let changed: @Sendable () -> Void
    private let lock = NSLock()
    private var offers: [String: [HostedItem]] = [:]
    private var statuses: [String: HostedStatus] = [:]
    private var calls: [String: [Double]] = [:]

    init(storage: HostedStorage, changed: @escaping @Sendable () -> Void = {}) { (self.storage, self.changed) = (storage, changed) }

    func items(_ key: String) -> [HostedItem] {
        if let there = lock.withLock({ offers[key] }) { return there }
        // Not to be read before the phone is first unlocked: then it is asked for again.
        guard let json = try? storage.get("offer " + key) else { return [] }
        let found = (try? JSONDecoder().decode([HostedItem].self, from: Data(json.utf8))) ?? []
        lock.withLock { offers[key] = found }
        return found
    }

    func status(_ section: String) -> HostedStatus? { lock.withLock { statuses[section] } }

    func answer(_ key: String) -> HostedValue? {
        (try? storage.get("answer " + key)).flatMap { $0 }.flatMap { try? JSONDecoder().decode(HostedValue.self, from: Data($0.utf8)) }
    }

    func keep(_ value: HostedValue?, _ key: String) throws {
        if let value { try storage.set("answer " + key, String(decoding: JSONEncoder().encode(value), as: UTF8.self)) } else { try storage.remove("answer " + key) }
    }

    func flush() { storage.flush() }

    /// Another file came under the app's name, or it was set up anew: what the old one said is over.
    func forgetStatus() {
        lock.withLock { statuses = [:] }
        changed()
    }

    func replaced(_ fields: [HostedField]) throws {
        let wanted = Dictionary(uniqueKeysWithValues: fields.map { ($0.key, $0) })
        for name in try storage.keys() {
            let parts = name.split(separator: " ", maxSplits: 1).map(String.init)
            guard parts.count == 2, parts[0] == "answer", let field = wanted[parts[1]], field.isListed, let value = answer(parts[1]), field.fits(value) else {
                try storage.remove(name)
                continue
            }
        }
        lock.withLock { offers = [:] }
        forgetStatus()
    }

    func remove() throws {
        try storage.remove()
        lock.withLock { (offers, statuses) = ([:], [:]) }
    }

    // MARK: What an app may say

    /// Whether words have one of the owner's secrets in them.
    static func holds(_ text: String, _ secrets: Set<String>) -> Bool { secrets.contains { $0.count >= 6 ? text.contains($0) : text == $0 } }

    private func problem(_ words: String) -> HostedStorage.Problem { .init(words: words) }

    private func count(_ what: String, _ most: Int) throws {
        let now = ProcessInfo.processInfo.systemUptime
        try lock.withLock {
            calls[what] = (calls[what] ?? []).filter { $0 > now - 60 }
            guard calls[what]!.count < most else { throw problem("the app calls \(what) more than \(most) times a minute") }
            calls[what]!.append(now)
        }
    }

    /// `{ key, items }` of `iolocal.settings.offer`.
    func offer(_ json: String, _ fields: [HostedField], secrets: Set<String>) throws {
        try count("offer", Self.offersAMinute)
        guard let ask = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any], let key = ask["key"] as? String, let rows = ask["items"] as? [Any] else { throw problem("that is not a list") }
        guard fields.first(where: { $0.key == key })?.fromApp == true else { throw problem("the manifest has no field \"\(HostedItem.line(key, 32))\" with \"from\": \"app\"") }
        if let list = fields.first(where: { $0.key == key })?.list { throw problem("\"\(key)\" shows the list of \"\(list)\": offer that one") }
        guard rows.count <= HostedItem.maxItems else { throw problem("\(rows.count) items were offered, and \(HostedItem.maxItems) is the most") }
        var items: [HostedItem] = [], seen: Set<String> = []
        for (at, row) in rows.enumerated() {
            guard let row = row as? [String: Any], let value = row["value"] as? String, HostedItem.isValue(value) else { throw problem("item \(at + 1) needs a value: one line of at most \(HostedItem.maxValueBytes) bytes") }
            guard seen.insert(value).inserted else { throw problem("item \(at + 1) has the value of another") }
            func words(_ name: String, _ most: Int) -> String { HostedItem.line(row[name] as? String ?? "", most) }
            var item = HostedItem(value: value, label: words("label", HostedItem.maxLabel), detail: words("detail", HostedItem.maxDetail), group: words("group", HostedItem.maxGroup), icon: words("icon", 20))
            if item.label.isEmpty { item.label = HostedItem.line(value, HostedItem.maxLabel) }
            if HostedIcon.symbols[item.icon] == nil { item.icon = "" }
            // Looked for before it was clipped as well: half a secret is one too.
            let raw = ["value", "label", "detail", "group"].compactMap { row[$0] as? String }
            guard !(raw + [item.label, item.detail, item.group]).contains(where: { Self.holds($0, secrets) }) else { throw problem("item \(at + 1) has a secret from the app's settings in it") }
            items.append(item)
        }
        let kept = try JSONEncoder().encode(items)
        guard kept.count <= HostedStorage.maxValueBytes else { throw problem("the list is \(kept.count / 1024 + 1) KB, and 64 KB is the most") }
        guard items != self.items(key) else { return }
        try storage.set("offer " + key, String(decoding: kept, as: UTF8.self))
        lock.withLock { offers[key] = items }
        changed()
    }

    /// `{ key, text, tone }` of `iolocal.settings.status`; without text the line goes.
    func say(_ json: String, _ sections: [HostedSection], secrets: Set<String>) throws {
        try count("status", Self.statusesAMinute)
        guard let ask = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any], let key = ask["key"] as? String, sections.contains(where: { $0.key == key }) else { throw problem("the manifest has no such section") }
        guard let tone = HostedStatus.Tone(rawValue: ask["tone"] as? String ?? "off") else { throw problem("a tone is ok, warn or off") }
        let raw = ask["text"] as? String ?? "", text = HostedItem.line(raw, HostedStatus.maxText)
        guard !Self.holds(raw, secrets), !Self.holds(text, secrets) else { throw problem("that is a secret from the app's settings") }
        let new = text.isEmpty ? nil : HostedStatus(text: text, tone: tone)
        guard lock.withLock({ defer { statuses[key] = new }; return statuses[key] != new }) else { return }
        changed()
    }
}

/// The order in which a form can be filled: what is typed, then an address switched on, then the app's list.
enum HostedSteps {
    /// What still has to be done before the app can fill its lists, in one sentence; `nil` when it can.
    static func next(_ fields: [HostedField], _ typed: [String: String], named: Set<HostedHome> = [], hosts: [String] = [], allowed: (HostedHome) -> Bool, allowedHosts: Set<String> = []) -> String? {
        let empty = fields.filter { $0.required && !$0.isListed && $0.kind != .toggle && (typed[$0.key] ?? "").trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }.map(\.label)
        if !empty.isEmpty { return "To load the list, first fill in: \(empty.joined(separator: ", "))." }
        let homes = named.union(fields.filter { $0.kind == .address }.compactMap { try? HostedHome.read(typed[$0.key] ?? "") })
        if homes.isEmpty && hosts.isEmpty || homes.contains(where: allowed) || !allowedHosts.isDisjoint(with: hosts) { return nil }
        return "To load the list, first switch on an address."
    }
}

/// An app started on the phone for one thing its form asks of it: to fill a list again, or what one
/// of its buttons does. It runs beside one that may be on the glasses, draws nowhere, and is over as
/// soon as it has answered.
enum HostedErrand {
    enum What: String, Sendable { case offer, action }

    struct Outcome: Sendable, Equatable {
        /// One line, or nothing.
        var text: String
        var went: Bool
    }

    static let seconds = 40.0
    static let maxText = 240

    static func run(_ what: What, _ key: String, package: HostedPackage, grants: HostedSandbox.Grants, wires: HostedWires = .init(), seconds: Double = seconds,
                    log: @escaping @Sendable (HostedSandbox.Event) -> Void) async -> Outcome {
        let secrets = grants.settings.secrets
        func said(_ raw: String, _ went: Bool) -> Outcome {
            let text = HostedItem.line(raw, maxText)
            return HostedLists.holds(raw, secrets) || HostedLists.holds(text, secrets) ? .init(text: "The app's answer had a secret in it and is not shown.", went: went) : .init(text: text, went: went)
        }
        let (events, sink) = AsyncStream.makeStream(of: HostedSandbox.Event.self)
        let sandbox = HostedSandbox(package, grants: grants, wires: wires) { event in
            switch event {
            case .frame, .listening, .motion: break
            case .log, .console: log(event)
            case .answer, .ended: sink.yield(event)
            }
        }
        defer { sandbox.drop() }
        let late = Task {
            try await Task.sleep(for: .seconds(seconds))
            sink.yield(.ended("The app did not answer within \(Int(seconds)) seconds."))
        }
        defer { late.cancel() }
        sandbox.start()
        sandbox.errand(what, key)
        for await event in events {
            switch event {
            case .answer(let text, let went): return said(text, went)
            case .ended(let why): return said(why ?? "The app closed itself.", false)
            default: break
            }
        }
        return .init(text: "", went: false)
    }
}
