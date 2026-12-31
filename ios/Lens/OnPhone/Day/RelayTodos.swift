import Foundation

/// The relay has a to-do list of its own: what it heard the wearer take on, and what was said to be kept. With Apple
/// Reminders on the glasses, Reminders is the list and the relay's follows it:
///
/// - what the relay has and Reminders does not is added there, once;
/// - what is done in Reminders is ticked off at the relay, so that it is not brought up again;
/// - what is ticked off at the relay is completed in Reminders;
/// - one deleted in Reminders is not made again. The relay's own goes by itself after a week.
///
/// What was matched to what is kept in `Ledger`: the words of a reminder may be changed later.
enum RelayTodos {
    struct Todo: Sendable, Equatable {
        var title: String
        var due: String?
        /// When the relay put it on its list, or ticked it off.
        var at: Date
        /// The relay's name for it. An older relay gives none.
        var id: String?
    }

    /// One completed in Reminders in the last days.
    struct Done: Sendable, Equatable {
        var id: String
        var title: String
        var at: Date
    }

    struct Ledger: Codable, Sendable, Equatable {
        struct Link: Codable, Sendable, Equatable {
            var reminder: String
            var since: Date
        }
        /// By the title as it is compared.
        var links: [String: Link] = [:]

        mutating func note(_ title: String, _ reminder: String, _ now: Date) {
            links[ReminderBook.plain(title)] = Link(reminder: reminder, since: now)
        }
    }

    enum Step: Sendable, Equatable {
        case add(Todo)
        case tickAtRelay(String)
        case complete(String)
    }

    /// The clocks of the relay and the phone need not agree to the second.
    private static let slack: TimeInterval = 120
    /// The relay forgets a to-do after a week.
    private static let kept: TimeInterval = 8 * 86_400

    static func plan(open: [Todo], done: [Todo], book: ReminderBook, completed: [Done], ledger: inout Ledger, _ now: Date) -> [Step] {
        var steps: [Step] = []
        for todo in done {
            let key = ReminderBook.plain(todo.title)
            // Only one known to be this very to-do, and ticked off since it was.
            guard let link = ledger.links[key], link.since <= todo.at + slack, !open.contains(where: { ReminderBook.plain($0.title) == key }) else { continue }
            ledger.links[key] = nil
            if book.open.contains(where: { $0.id == link.reminder }) { steps.append(.complete(link.reminder)) }
        }
        for todo in open {
            let key = ReminderBook.plain(todo.title)
            guard !key.isEmpty else { continue }
            let link = ledger.links[key].flatMap { $0.since >= todo.at - slack ? $0 : nil }
            if let link, book.open.contains(where: { $0.id == link.reminder }) { continue }
            // By its words when it is not known, or when iOS has given it another identifier.
            if let same = book.open.first(where: { ReminderBook.plain($0.title) == key }) {
                ledger.note(todo.title, same.id, now)
            } else if completed.contains(where: { ($0.id == link?.reminder || ReminderBook.plain($0.title) == key) && $0.at >= todo.at - slack }) {
                ledger.links[key] = nil
                steps.append(.tickAtRelay(todo.title))
            } else if link == nil {
                steps.append(.add(todo))
            }
        }
        ledger.links = ledger.links.filter { now.timeIntervalSince($0.value.since) < kept }
        return steps
    }
}
