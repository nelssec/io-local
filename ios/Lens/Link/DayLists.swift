import Foundation

/// The to-dos and the calendar as this phone has them itself, for the glasses. With or without a relay they are taken from
/// here when the wearer has them on, so a change on the phone does not wait for a relay to answer. What is nil is not
/// the phone's to say, and comes from the relay as ever.
struct DayLists: Sendable {
    struct Place: Sendable, Equatable {
        var start: Date
        var name: String
    }

    var todos: [GlanceFeed.Todo]?
    /// All there are, also those the glasses have no room for.
    var todoCount = 0
    var nextReminder: String?
    /// What can be added on the glasses alone; nil when nothing can, as where Reminders may not be changed.
    var quick: QuickTodos?
    var agenda: [GlanceFeed.Entry]?
    var nextEvent: String?
    var place: Place?
    /// What cannot be relied on, in words for the lens, or "".
    var staleCalendar = ""
    var staleTodos = ""

    /// The relay's page of the day with these in the place of its own.
    func over(_ glance: GlanceFeed) -> GlanceFeed {
        var glance = glance
        if let todos {
            glance.todos = todos
            glance.todoCount = todoCount
            glance.nextReminder = nextReminder ?? ""
        }
        if let agenda {
            glance.agenda = agenda
            glance.nextEvent = nextEvent ?? ""
        }
        return glance
    }
}

extension GlanceFeed.Todo {
    /// By which the glasses name it when they were alone as it was ticked off. The relay's have only their words.
    var known: UInt32 { tag ?? ReminderBook.tag(of: "relay|" + title) }
}

/// To-dos ticked off on the glasses that a list may still have: one that was asked for before the tick was dealt with must
/// not put the row back.
struct StruckTodos: Sendable {
    /// By tag: how many times the lists had been asked for when it was dealt with, nil while it is not.
    private var struck: [UInt32: Int?] = [:]

    mutating func strike(_ tag: UInt32) { struck.updateValue(nil, forKey: tag) }
    mutating func dealtWith(_ tag: UInt32, asked: Int) { if struck.keys.contains(tag) { struck.updateValue(asked, forKey: tag) } }
    mutating func failed(_ tag: UInt32) { struck.removeValue(forKey: tag) }

    /// `list`, which was asked for as number `asked`, without them.
    mutating func strip(_ list: [GlanceFeed.Todo], asked: Int) -> [GlanceFeed.Todo] {
        for case (let tag, let dealt?) in struck where asked > dealt { struck.removeValue(forKey: tag) }
        return list.filter { !struck.keys.contains($0.known) }
    }
}
