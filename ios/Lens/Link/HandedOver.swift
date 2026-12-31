import Foundation

/// What the relay handed over, by its ids. The relay keeps a card, a line, a reminder or a timer until Lens has said that it
/// has it, and sends it again otherwise. So each is named in the next request (`got`), and taken once however often it comes.
@MainActor
final class HandedOver {
    static let shared = HandedOver()

    private var seen: [String] = []
    /// Had, and not yet said to the relay in a request that it answered.
    private(set) var toSay: [String] = []

    /// Goes with a request also when there is nothing to name: it tells the relay that Lens does say.
    static func query(_ ids: [String]) -> URLQueryItem { URLQueryItem(name: "got", value: ids.joined(separator: ",")) }

    /// The relay answered a request that named these.
    func said(_ ids: [String]) { toSay.removeAll { ids.contains($0) } }

    /// Leaves in a reply only what has not come before. `ids` names its card, lines, reminders and timers, in that order.
    func fresh<Reminder, Timer>(_ ids: [String]?, card: inout String?, pushes: inout [String]?, reminders: inout [Reminder]?, timers: inout [Timer]?) {
        guard let ids, !ids.isEmpty else { return }
        let before = Set(seen)
        seen = Array((seen + ids.filter { !before.contains($0) }).suffix(200))
        toSay = Array((toSay + ids.filter { !toSay.contains($0) }).suffix(100))
        let hasCard = card?.isEmpty == false
        // Not as many as there are things: which is which cannot be said, and twice is better than never.
        guard ids.count == (hasCard ? 1 : 0) + (pushes?.count ?? 0) + (reminders?.count ?? 0) + (timers?.count ?? 0) else { return }
        var rest = ids[...]
        func new<Thing>(_ things: [Thing]?) -> [Thing]? {
            guard let things else { return nil }
            defer { rest = rest.dropFirst(things.count) }
            return zip(rest, things).filter { !before.contains($0.0) }.map(\.1)
        }
        if hasCard, before.contains(rest.removeFirst()) { card = "" }
        pushes = new(pushes)
        reminders = new(reminders)
        timers = new(timers)
    }
}
