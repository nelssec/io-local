import Foundation
import Security

/// One thing an app asks its owner to fill in, as its manifest declares it. Lens draws the form
/// itself; nothing of the app's is run or shown for it.
struct HostedField: Sendable, Equatable, Identifiable {
    struct Option: Sendable, Equatable { var value: String, label: String }

    enum Kind: Sendable, Equatable {
        case text, secret, toggle, address
        case number(min: Double?, max: Double?, step: Double?)
        case choice([Option])
        /// One of what the app offers while it runs.
        case offered
        /// Several, in the owner's order; without options, of what the app offers.
        case pick([Option]?, max: Int)
        /// Folders the owner makes and fills from the same.
        case groups([Option]?)
        /// A button. It holds nothing.
        case action
    }

    static let maxPicked = 100

    static let maxFields = 24
    static let maxLabel = 60
    static let maxHelp = 300
    static let maxOptions = 20
    static let maxText = 1000
    static let maxSecret = 4000

    var key: String
    var label: String
    var kind: Kind
    var help = ""
    var required = false
    var preset: HostedValue?
    /// A choice of few, side by side.
    var segments = false
    /// What is picked stands in the form itself, with boxes to tick.
    var inline = false
    /// The field whose offered list this one shares, and the only group of it that is shown.
    var list: String?
    var group = ""
    /// Where its entries are.
    var source: String { list ?? key }
    var id: String { key }

    /// The running app says what there is to choose from.
    var fromApp: Bool {
        switch kind {
        case .offered, .pick(nil, _), .groups(nil): true
        default: false
        }
    }

    /// Kept in the app's own file and not among Lens's settings, which are in the phone's backups.
    var isListed: Bool {
        switch kind {
        case .offered, .pick, .groups: true
        default: false
        }
    }

    /// Options of the manifest as they are shown.
    var options: [HostedItem]? {
        switch kind {
        case .choice(let options), .pick(let options?, _), .groups(let options?): options.map { HostedItem(value: $0.value, label: $0.label) }
        default: nil
        }
    }

    // MARK: Reading the manifest

    /// `settings` of a manifest. Anything not understood is a mistake, said in words when the app
    /// is put in, and never left out in silence.
    static func list(_ raw: Any?) throws -> [HostedField] {
        guard let raw else { return [] }
        guard let rows = raw as? [Any] else { throw problem("\"settings\" has to be a list") }
        guard rows.count <= maxFields else { throw problem("there are \(rows.count) fields, and \(maxFields) is the most") }
        var fields: [HostedField] = []
        for (at, row) in rows.enumerated() {
            guard let row = row as? [String: Any] else { throw problem("field \(at + 1) is not an object") }
            let field = try one(row, "field \(at + 1)")
            guard !fields.contains(where: { $0.key == field.key }) else { throw problem("two fields have the key \"\(field.key)\"") }
            fields.append(field)
        }
        for field in fields {
            guard let list = field.list else { continue }
            guard let owner = fields.first(where: { $0.key == list }), owner.fromApp, owner.list == nil, owner.key != field.key else { throw problem("list of \"\(field.key)\" has to be the key of another field with \"from\": \"app\" that has a list of its own") }
        }
        return fields
    }

    private static func problem(_ words: String) -> HostedPackage.Problem { .init(words: "The app's settings cannot be used: \(words).") }

    private static func one(_ row: [String: Any], _ place: String) throws -> HostedField {
        guard let key = row["key"] as? String, isKey(key) else {
            throw problem("\(place) needs a key: a small letter, then up to 31 letters, digits or _")
        }
        let place = "\"\(key)\""
        func words(_ name: String, _ most: Int, in row: [String: Any], _ place: String) throws -> String {
            guard let value = row[name] else { return "" }
            guard let text = value as? String, text.count <= most, isPlain(text) else { throw problem("the \(name) of \(place) has to be one line of at most \(most) characters") }
            return text.trimmingCharacters(in: .whitespaces)
        }
        func flag(_ name: String) throws -> Bool {
            guard let value = row[name] else { return false }
            guard let flag = Self.flag(value) else { throw problem("\(name) of \(place) has to be true or false") }
            return flag
        }
        func number(_ name: String) throws -> Double? {
            guard let value = row[name] else { return nil }
            guard let number = Self.number(value) else { throw problem("\(name) of \(place) has to be a number") }
            return number
        }
        let label = try words("label", maxLabel, in: row, place)
        guard !label.isEmpty else { throw problem("\(place) needs a label") }

        var known: Set<String> = ["key", "label", "kind", "help", "required", "default"]
        let kind: Kind
        switch row["kind"] as? String {
        case "text": kind = .text
        case "secret": kind = .secret
        case "switch": kind = .toggle
        case "address": kind = .address
        case "number":
            known.formUnion(["min", "max", "step"])
            let (min, max, step) = (try number("min"), try number("max"), try number("step"))
            if let min, let max, min >= max { throw problem("min of \(place) has to be below its max") }
            if let step, step <= 0 { throw problem("step of \(place) has to be above zero") }
            kind = .number(min: min, max: max, step: step)
        case "choice" where row["from"] != nil:
            known.insert("from")
            _ = try offered()
            kind = .offered
        case "pick":
            known.formUnion(["from", "options", "max", "inline"])
            let max = try number("max") ?? Double(maxPicked)
            guard (1...Double(maxPicked)).contains(max), max == max.rounded() else { throw problem("max of \(place) has to be a whole number from 1 to \(maxPicked)") }
            kind = .pick(try offered() ? nil : try options(), max: Int(max))
        case "groups":
            known.formUnion(["from", "options"])
            kind = .groups(try offered() ? nil : try options())
        case "action":
            known.subtract(["required", "default"])
            kind = .action
        case "choice":
            known.formUnion(["options", "style"])
            let all = try options()
            if let style = row["style"] {
                guard style as? String == "segments", all.count <= 4 else { throw problem("the style of \(place) can be segments, for 2 to 4 options") }
            }
            kind = .choice(all)
        default: throw problem("the kind of \(place) has to be text, secret, number, switch, choice, pick, groups, action or address")
        }
        /// Whether the app offers the entries, and not the manifest.
        func offered() throws -> Bool {
            guard let from = row["from"] else { return false }
            guard from as? String == "app", row["options"] == nil else { throw problem("from of \(place) can only be \"app\", and then without options") }
            known.formUnion(["list", "group"])
            return true
        }
        func options() throws -> [Option] {
            guard let rows = row["options"] as? [Any], (2...maxOptions).contains(rows.count) else { throw problem("\(place) needs 2 to \(maxOptions) options") }
            var options: [Option] = []
            for item in rows {
                let option: Option
                if let text = item as? String {
                    option = Option(value: text, label: text)
                } else if let item = item as? [String: Any], let value = item["value"] as? String, Set(item.keys).isSubset(of: ["value", "label"]) {
                    let label = try words("label", maxLabel, in: item, "an option of \(place)")
                    option = Option(value: value, label: label.isEmpty ? value : label)
                } else { throw problem("an option of \(place) is neither text nor { value, label }") }
                guard !option.value.isEmpty, option.value.count <= maxLabel, isPlain(option.value) else { throw problem("an option of \(place) is empty or too long") }
                guard !options.contains(where: { $0.value == option.value }) else { throw problem("two options of \(place) are the same") }
                options.append(option)
            }
            return options
        }
        if let odd = row.keys.filter({ !known.contains($0) }).min() { throw problem("\(place) has \"\(odd.prefix(30))\", which Lens does not know") }

        var field = HostedField(key: key, label: label, kind: kind, help: try words("help", maxHelp, in: row, place), required: try flag("required"))
        field.segments = row["style"] != nil
        field.inline = try flag("inline")
        field.group = try words("group", HostedItem.maxGroup, in: row, place)
        if let list = row["list"] {
            guard let list = list as? String else { throw problem("list of \(place) is the key of another field") }
            field.list = list
        }
        if let raw = row["default"] {
            guard kind != .secret else { throw problem("\(place) is a secret, and a secret has no default") }
            guard !field.isListed else { throw problem("\(place) has a default, and what the owner picks has none") }
            var value: HostedValue?
            switch kind {
            case .toggle: value = Self.flag(raw).map { .flag($0) }
            case .number: value = Self.number(raw).map { .number($0) }
            case .address: value = (raw as? String).flatMap { try? HostedHome.read($0) }.flatMap { $0.overTailscale ? nil : .text($0.origin) }
            default: value = (raw as? String).map { .text($0) }
            }
            guard let value, field.fits(value) else { throw problem("the default of \(place) does not fit it") }
            field.preset = value
        }
        return field
    }

    static func isKey(_ key: String) -> Bool {
        (1...32).contains(key.utf8.count) && (97...122).contains(key.utf8.first!)
            && key.utf8.allSatisfy { (48...57).contains($0) || (65...90).contains($0) || (97...122).contains($0) || $0 == 95 }
    }

    fileprivate static func isPlain(_ text: String) -> Bool { !text.unicodeScalars.contains { $0.value < 32 || $0.value == 127 || $0.value == 0x2028 || $0.value == 0x2029 } }

    /// JSON's true and 1 look the same to Foundation unless one looks closely.
    private static func flag(_ raw: Any) -> Bool? {
        guard let raw = raw as? NSNumber, CFGetTypeID(raw) == CFBooleanGetTypeID() else { return nil }
        return raw.boolValue
    }

    private static func number(_ raw: Any) -> Double? {
        guard let raw = raw as? NSNumber, CFGetTypeID(raw) != CFBooleanGetTypeID(), raw.doubleValue.isFinite, abs(raw.doubleValue) <= 1e12 else { return nil }
        return raw.doubleValue
    }

    // MARK: What the owner fills in

    /// What was typed (or `true`, `false`, or an option's value) as a value; `nil` for nothing.
    func accept(_ typed: String) throws -> HostedValue? {
        func bad(_ words: String) -> HostedPackage.Problem { .init(words: words) }
        let typed = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        if typed.isEmpty { return nil }
        switch kind {
        case .text:
            guard typed.count <= Self.maxText else { throw bad("At most \(Self.maxText) characters.") }
            guard Self.isPlain(typed) else { throw bad("Only one line of text.") }
            return .text(typed)
        case .secret:
            guard typed.count <= Self.maxSecret else { throw bad("At most \(Self.maxSecret) characters.") }
            guard Self.isPlain(typed) else { throw bad("Only one line of text.") }
            return .secret(typed)
        case .toggle: return .flag(typed == "true")
        case .address: return .text(try HostedHome.read(typed).origin)
        case .choice(let options):
            guard options.contains(where: { $0.value == typed }) else { throw bad("Choose one of the options.") }
            return .text(typed)
        case .action: return nil
        case .offered:
            guard fits(.text(typed)) else { throw bad("Choose one from the list.") }
            return .text(typed)
        case .pick(_, let max):
            guard let picked = try? JSONDecoder().decode([String].self, from: Data(typed.utf8)) else { throw bad("Choose from the list.") }
            guard picked.count <= max else { throw bad("At most \(max).") }
            guard fits(.list(picked)) else { throw bad("Choose from the list.") }
            return picked.isEmpty ? nil : .list(picked)
        case .groups:
            guard var folders = try? JSONDecoder().decode([HostedFolder].self, from: Data(typed.utf8)) else { throw bad("Choose from the list.") }
            for at in folders.indices { folders[at].name = folders[at].name.trimmingCharacters(in: .whitespaces) }
            guard folders.count <= HostedFolder.maxFolders else { throw bad("At most \(HostedFolder.maxFolders) folders.") }
            guard folders.allSatisfy({ !$0.name.isEmpty }) else { throw bad("Every folder needs a name.") }
            guard folders.allSatisfy({ $0.items.count <= HostedFolder.maxItems }), folders.reduce(0, { $0 + $1.items.count }) <= HostedFolder.maxTogether else {
                throw bad("At most \(HostedFolder.maxItems) in a folder, and \(HostedFolder.maxTogether) in all.")
            }
            guard fits(.folders(folders)) else { throw bad("A folder's name is one line of at most \(HostedFolder.maxName) characters.") }
            return folders.isEmpty ? nil : .folders(folders)
        case .number(let min, let max, let step):
            guard var number = Double(typed.replacingOccurrences(of: ",", with: ".")), number.isFinite, abs(number) <= 1e12 else { throw bad("Type a number.") }
            if let min, number < min { throw bad("At least \(HostedValue.words(min)).") }
            if let max, number > max { throw bad("At most \(HostedValue.words(max)).") }
            if let step {
                let base = min ?? 0
                number = base + ((number - base) / step).rounded() * step
                if let max, number > max { number -= step }
                // 0.1 three times is not quite 0.3.
                number = Double(String(format: "%.9f", number)) ?? number
            }
            return .number(number)
        }
    }

    /// A whole form as it was typed, by key: what to keep, and what is wrong with the rest. A
    /// needed field may stay empty; the app and its page then say so.
    static func accept(_ typed: [String: String], _ fields: [HostedField]) -> (values: [String: HostedValue], wrong: [String: String]) {
        var values: [String: HostedValue] = [:], wrong: [String: String] = [:]
        for field in fields {
            do { values[field.key] = try field.accept(typed[field.key] ?? "") } catch { wrong[field.key] = error.localizedDescription }
        }
        return (values, wrong)
    }

    /// Whether a value kept earlier is still one this field may have.
    func fits(_ value: HostedValue) -> Bool {
        switch (kind, value) {
        case (.toggle, .flag): true
        case (.secret, .secret(let text)): !text.isEmpty && text.count <= Self.maxSecret && Self.isPlain(text)
        case (.text, .text(let text)): text.count <= Self.maxText && Self.isPlain(text)
        case (.address, .text(let text)): (try? HostedHome.read(text))?.origin == text
        case (.choice(let options), .text(let text)): options.contains { $0.value == text }
        case (.number(let min, let max, _), .number(let number)): number >= min ?? -.infinity && number <= max ?? .infinity
        case (.offered, .text(let text)): HostedItem.isValue(text)
        case (.pick(let options, let max), .list(let picked)): picked.count <= max && Self.are(picked, options)
        case (.groups(let options), .folders(let folders)):
            folders.count <= HostedFolder.maxFolders && folders.reduce(0) { $0 + $1.items.count } <= HostedFolder.maxTogether && folders.allSatisfy {
                !$0.name.isEmpty && HostedItem.line($0.name, HostedFolder.maxName) == $0.name && $0.items.count <= HostedFolder.maxItems && Self.are($0.items, options)
            }
        default: false
        }
    }

    /// Each once; and of the manifest's options, if those are what there is. What an app offered may be
    /// gone from its list for a while, so that is not looked up.
    private static func are(_ picked: [String], _ options: [Option]?) -> Bool {
        Set(picked).count == picked.count && picked.allSatisfy { one in options?.contains { $0.value == one } ?? HostedItem.isValue(one) }
    }
}

/// What a field holds. A secret cannot be printed or encoded by mistake.
enum HostedValue: Sendable, Equatable, Codable, CustomStringConvertible, CustomDebugStringConvertible, CustomReflectable {
    case text(String), number(Double), flag(Bool), secret(String), list([String]), folders([HostedFolder])

    init(from decoder: any Decoder) throws {
        let box = try decoder.singleValueContainer()
        if let flag = try? box.decode(Bool.self) { self = .flag(flag) } else if let number = try? box.decode(Double.self) { self = .number(number) } else if let text = try? box.decode(String.self) { self = .text(text) } else if let list = try? box.decode([String].self) { self = .list(list) } else { self = .folders(try box.decode([HostedFolder].self)) }
    }

    func encode(to encoder: any Encoder) throws {
        var box = encoder.singleValueContainer()
        switch self {
        case .text(let text): try box.encode(text)
        case .number(let number): try box.encode(number)
        case .flag(let flag): try box.encode(flag)
        case .list(let list): try box.encode(list)
        case .folders(let folders): try box.encode(folders)
        case .secret: throw EncodingError.invalidValue("(secret)", .init(codingPath: encoder.codingPath, debugDescription: "a secret is kept in the keychain only"))
        }
    }

    static func words(_ number: Double) -> String { number == number.rounded() && abs(number) < 1e15 ? String(Int(number)) : String(number) }

    static func json(_ value: some Encodable) -> String { (try? JSONEncoder().encode(value)).map { String(decoding: $0, as: UTF8.self) } ?? "[]" }

    /// As it stands in the form; a list as JSON.
    var typed: String {
        switch self {
        case .text(let text), .secret(let text): text
        case .number(let number): Self.words(number)
        case .flag(let flag): flag ? "true" : "false"
        case .list(let list): Self.json(list)
        case .folders(let folders): Self.json(folders)
        }
    }

    fileprivate var plain: Any {
        switch self {
        case .text(let text), .secret(let text): text
        case .number(let number): number
        case .flag(let flag): flag
        case .list(let list): list
        case .folders(let folders): folders.map { ["name": $0.name, "items": $0.items] as [String: Any] }
        }
    }

    var description: String { if case .secret = self { "(secret)" } else { typed } }
    var debugDescription: String { description }
    var customMirror: Swift.Mirror { Swift.Mirror(self, children: []) }
}

/// What one app is handed: its values, and what still has to be filled in.
struct HostedSettings: Sendable, Equatable {
    private(set) var values: [String: HostedValue] = [:]
    /// Labels of required fields with nothing in them.
    private(set) var missing: [String] = []
    /// The addresses in its `address` fields.
    private(set) var homes: Set<HostedHome> = []

    init() {}

    init(_ fields: [HostedField], kept: [String: HostedValue]) {
        for field in fields {
            guard let value = kept[field.key].flatMap({ field.fits($0) ? $0 : nil }) ?? field.preset else {
                switch field.kind {
                case .toggle: values[field.key] = .flag(false)
                case .pick: values[field.key] = .list([])
                case .groups: values[field.key] = .folders([])
                default: break
                }
                if field.kind != .toggle, field.required { missing.append(field.label) }
                continue
            }
            values[field.key] = value
            if field.kind == .address, let home = try? HostedHome.read(value.typed) { homes.insert(home) }
        }
    }

    var secrets: Set<String> { Set(values.values.compactMap { if case .secret(let text) = $0 { text } else { nil } }) }
    var holdsSecret: Bool { !secrets.isEmpty }

    /// As the form shows them.
    var typed: [String: String] { values.mapValues(\.typed) }

    /// For the app alone: secrets are in it.
    var forApp: [String: Any] { ["values": values.mapValues(\.plain), "missing": missing] }
}

/// What the owner allowed one app. It belongs to the very file it was given for: another file
/// under the same name starts with nothing.
struct HostedAllowed: Codable, Equatable {
    var file: String
    var hosts: Set<String> = []
    var calendar = false
    /// Addresses on the home network, and for one whose certificate the phone does not know, the
    /// fingerprint the owner agreed to. Empty text: none.
    var home: [String: String] = [:]
    /// It may leave a notice that is shown when it is closed (`HostedNotices`).
    var notices = false
    /// What it may be told of the wearer's surroundings (`HostedSense`, by name).
    var senses: Set<String> = []

    init(file: String) { self.file = file }

    init(from decoder: any Decoder) throws {
        let box = try decoder.container(keyedBy: CodingKeys.self)
        file = try box.decode(String.self, forKey: .file)
        hosts = try box.decode(Set<String>.self, forKey: .hosts)
        calendar = try box.decode(Bool.self, forKey: .calendar)
        // Lens before 29 December 2026 did not write this.
        home = try box.decodeIfPresent([String: String].self, forKey: .home) ?? [:]
        notices = try box.decodeIfPresent(Bool.self, forKey: .notices) ?? false
        senses = try box.decodeIfPresent(Set<String>.self, forKey: .senses) ?? []
    }

    /// Leave belongs to an address, not to the field it was typed in: with another address there,
    /// it is gone.
    mutating func keepOnly(_ named: Set<HostedHome>) {
        let origins = Set(named.map(\.origin))
        home = home.filter { origins.contains($0.key) }
    }
}

// MARK: Keeping

/// Where secrets are kept.
protocol HostedVault {
    func read(_ name: String) throws -> String?
    /// `nil` takes it away.
    func write(_ secret: String?, _ name: String) throws
    func names() throws -> [String]
}

/// The phone's keychain: on this phone only, in no backup and not in iCloud. It can be read with
/// the phone locked, once it has been unlocked since it was started, because apps for the glasses
/// run from the pocket.
struct HostedKeychain: HostedVault {
    struct Failure: LocalizedError {
        let status: OSStatus
        var errorDescription: String? { "The keychain refused (\(status))." }
    }

    var service = "hosted-apps"

    private var all: [CFString: Any] {
        [kSecClass: kSecClassGenericPassword, kSecAttrService: service, kSecAttrSynchronizable: false, kSecUseDataProtectionKeychain: true]
    }

    private func one(_ name: String) -> [CFString: Any] { all.merging([kSecAttrAccount: name]) { $1 } }

    func read(_ name: String) throws -> String? {
        var found: CFTypeRef?
        let status = SecItemCopyMatching(one(name).merging([kSecReturnData: true, kSecMatchLimit: kSecMatchLimitOne]) { $1 } as CFDictionary, &found)
        if status == errSecItemNotFound { return nil }
        guard status == errSecSuccess, let data = found as? Data else { throw Failure(status: status) }
        return String(decoding: data, as: UTF8.self)
    }

    func write(_ secret: String?, _ name: String) throws {
        guard let secret else {
            let status = SecItemDelete(one(name) as CFDictionary)
            guard status == errSecSuccess || status == errSecItemNotFound else { throw Failure(status: status) }
            return
        }
        let value: [CFString: Any] = [kSecValueData: Data(secret.utf8), kSecAttrAccessible: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly]
        var status = SecItemUpdate(one(name) as CFDictionary, value as CFDictionary)
        if status == errSecItemNotFound { status = SecItemAdd(one(name).merging(value) { $1 } as CFDictionary, nil) }
        guard status == errSecSuccess else { throw Failure(status: status) }
    }

    func names() throws -> [String] {
        var found: CFTypeRef?
        let status = SecItemCopyMatching(all.merging([kSecReturnAttributes: true, kSecMatchLimit: kSecMatchLimitAll]) { $1 } as CFDictionary, &found)
        if status == errSecItemNotFound { return [] }
        guard status == errSecSuccess, let rows = found as? [[CFString: Any]] else { throw Failure(status: status) }
        return rows.compactMap { $0[kSecAttrAccount] as? String }
    }
}

/// What the owner filled in, by app: secrets in the vault, all else among Lens's own settings.
struct HostedValues {
    static let key = "hostedAppsSettings"
    let defaults: UserDefaults
    let vault: any HostedVault
    /// The file of an app's own, where what was chosen from its lists is kept.
    let lists: (String) -> HostedLists

    /// No package name has a space in it, so one app's names never begin like another's.
    private func name(_ app: String, _ key: String) -> String { app + " " + key }

    private var kept: [String: [String: HostedValue]] {
        get { defaults.data(forKey: Self.key).flatMap { try? JSONDecoder().decode([String: [String: HostedValue]].self, from: $0) } ?? [:] }
        nonmutating set { if newValue.isEmpty { defaults.removeObject(forKey: Self.key) } else if let data = try? JSONEncoder().encode(newValue) { defaults.set(data, forKey: Self.key) } }
    }

    func settings(_ app: String, _ fields: [HostedField]) -> HostedSettings {
        var values = kept[app] ?? [:]
        for field in fields where field.kind == .secret { values[field.key] = (try? vault.read(name(app, field.key))).flatMap { $0 }.map { .secret($0) } }
        for field in fields where field.isListed { values[field.key] = lists(app).answer(field.key) }
        return HostedSettings(fields, kept: values)
    }

    func keep(_ values: [String: HostedValue], app: String, _ fields: [HostedField]) throws {
        var plain: [String: HostedValue] = [:]
        for field in fields {
            if field.kind == .secret {
                try vault.write(values[field.key]?.typed, name(app, field.key))
            } else if field.isListed {
                try lists(app).keep(values[field.key], field.key)
            } else { plain[field.key] = values[field.key] }
        }
        if fields.contains(where: \.isListed) { lists(app).flush() }
        var all = kept
        all[app] = plain.isEmpty ? nil : plain
        kept = all
    }

    /// Another file has come under the same name. What does not fit it goes, and the secrets too,
    /// unless it is known to be from the same maker: they were not typed for this file.
    func replaced(_ app: String, _ fields: [HostedField], sameMaker: Bool) throws {
        let wanted = Dictionary(uniqueKeysWithValues: fields.map { ($0.key, $0) })
        var all = kept
        all[app] = all[app]?.filter { wanted[$0.key]?.fits($0.value) == true }
        kept = all
        try lists(app).replaced(fields)
        for item in try vault.names() where item.hasPrefix(name(app, "")) {
            if !sameMaker || wanted[String(item.dropFirst(app.count + 1))]?.kind != .secret { try vault.write(nil, item) }
        }
    }

    func remove(_ app: String) throws {
        var all = kept
        all[app] = nil
        kept = all
        for item in try vault.names() where item.hasPrefix(name(app, "")) { try vault.write(nil, item) }
        try lists(app).remove()
    }

    /// The keychain outlives a deleted Lens: take out what belongs to no app that is here.
    func keepOnly(_ apps: Set<String>) {
        kept = kept.filter { apps.contains($0.key) }
        for item in (try? vault.names()) ?? [] where !apps.contains(String(item.prefix { $0 != " " })) { try? vault.write(nil, item) }
    }
}
