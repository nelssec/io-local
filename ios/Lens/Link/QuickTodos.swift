import Foundation

/// What can be added to the to-dos on the glasses with the phone in another room: a few short things written here
/// beforehand, and "Remind me later". The glasses name an item by a tag of its words, and tell when it was added.
struct QuickTodos: Codable, Sendable, Equatable {
    /// As many, and as many bytes each, as the glasses keep.
    static let most = 6, bytes = 20
    /// The tag of "Remind me later".
    static let later: UInt32 = 0
    /// How many earlier items and how many added ones are remembered.
    private static let past = 40

    struct Added: Codable, Sendable, Equatable {
        var tag: UInt32
        var at: Int
    }

    /// A to-do that is only called by its time so far.
    struct Unnamed: Codable, Sendable, Equatable {
        var id: String
        var title: String
        var at: Date
    }

    private(set) var titles: [String] = []
    /// What was on the list before: glasses that have been away may still add it.
    private var before: [String] = []
    /// Those that are to-dos already. The glasses tell of one until they have heard that it is.
    private var added: [Added] = []
    var unnamed: [Unnamed] = []

    /// As the glasses show and keep it.
    static func plain(_ title: String) -> String {
        var kept = GlassesWire.text(title, bytes: .max)
        while kept.utf8.count > bytes { kept.removeLast() }
        return kept.trimmingCharacters(in: .whitespaces)
    }

    mutating func set(_ new: [String]) {
        var kept: [String] = []
        for title in new.map(Self.plain) where !title.isEmpty && !kept.contains(title) { kept.append(title) }
        kept = Array(kept.prefix(Self.most))
        before = Array((before + titles).filter { !kept.contains($0) }.suffix(Self.past))
        titles = kept
    }

    /// For the glasses. Without items there is still "Remind me later".
    var wire: String { (["1"] + titles).joined(separator: GlassesWire.separator) }

    func title(_ tag: UInt32) -> String? { (titles + before.reversed()).first { ReminderBook.tag(of: $0) == tag } }

    func has(_ one: Added) -> Bool { added.contains(one) }
    mutating func note(_ one: Added) { added = Array((added.filter { $0 != one } + [one]).suffix(Self.past)) }

    static func read(_ key: String, in defaults: UserDefaults = .standard) -> QuickTodos {
        defaults.data(forKey: key).flatMap { try? JSONDecoder().decode(QuickTodos.self, from: $0) } ?? .init()
    }
    func save(_ key: String, in defaults: UserDefaults = .standard) { defaults.set(try? JSONEncoder().encode(self), forKey: key) }
}
