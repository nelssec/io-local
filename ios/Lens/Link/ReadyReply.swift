import Foundation

/// The wearer's ready replies to a message, offered on the glasses under "Reply". They are kept on
/// this phone alone; the glasses are given them each time a reply menu opens, and forget them.
enum ReadyReplies {
    static let most = 3
    /// What the glasses show of one, whole.
    static let bytes = 40
    static let usual = ["Yes", "On my way", "Call you later"]
    private static let key = "readyReplies"

    static var kept: [String] {
        get { clean(UserDefaults.standard.stringArray(forKey: key) ?? usual) }
        set { UserDefaults.standard.set(clean(newValue), forKey: key) }
    }

    /// As the glasses show it. An emoji is left out there, but is sent.
    static func label(_ reply: String) -> String { GlassesWire.text(reply, bytes: 400) }

    /// Shortened until the glasses can show all of it: what is chosen there is what is sent.
    static func fitted(_ reply: String) -> String {
        var words = reply
        while label(words).utf8.count > bytes { words.removeLast() }
        return words
    }

    /// Without the empty ones, those that would show as nothing, and any past the third.
    static func clean(_ replies: [String]) -> [String] {
        Array(replies.map { fitted($0.trimmingCharacters(in: .whitespacesAndNewlines)) }.filter { !label($0).isEmpty }.prefix(most))
    }
}

/// Whom the message being answered is from, as the glasses pass it on: the only thing of a
/// notification that ever reaches Lens, and only of one the wearer answers.
struct ReplySender: Sendable, Equatable {
    /// The app's identifier, and the title the phone gave its notification: empty if that was too long
    /// for the glasses to have all of it, as half a name is nobody's.
    let app: String
    let title: String
    /// The notification has a second line, as a message to a group has.
    let group: Bool

    init(app: String, title: String, group: Bool = false) {
        (self.app, self.title, self.group) = (app, title, group)
    }

    init?(_ envelope: RNLink.Envelope) {
        let parts = String(decoding: envelope.data, as: UTF8.self).components(separatedBy: GlassesWire.separator)
        guard parts.count == 2, !parts[0].isEmpty else { return nil }
        self.init(app: parts[0], title: parts[1], group: envelope.json["group"]?.int != 0)
    }
}

/// A reply the wearer chose, until it is dealt with.
struct WaitingReply: Sendable, Equatable {
    let to: ReplySender
    let text: String

    /// Whether it can go out with nobody at the phone: only when it is certain whom it goes to.
    var canGoAlone: Bool { to.app.caseInsensitiveCompare(ReplyApp.messages.id) == .orderedSame && !to.group && !to.title.isEmpty }
    var name: String { to.title.isEmpty ? "this message" : to.title }
}

/// Whether a reply may go out with no tap on the iPhone. Off unless the wearer switched it on, and then
/// only for a message shown to be from one person: what is not known counts as a group.
struct HandsFree: Sendable, Equatable {
    /// The switch "Send without a tap", as the wearer left it.
    var on = false
    /// The test message went through by the shortcut, started by a notification.
    var tested = false
    /// This iOS starts a shortcut from a notification, and Lens may show one.
    var starts = false
    var mayNotify = false
    /// This iPhone was seen to mark a message to a group as one. Until then a message without the
    /// mark may be from a group all the same.
    var marksGroups = false

    /// Whether the switch can be turned on.
    var offered: Bool { starts && tested }

    /// Why this one waits for a tap, in words for the glasses, or empty when that is how all do; nil:
    /// it goes by itself. How many contacts have the name is only known on the way: `ReplyDesk.found`.
    func waits(_ reply: WaitingReply) -> String? {
        guard reply.to.app.caseInsensitiveCompare(ReplyApp.messages.id) == .orderedSame else { return "" }
        // Said also with the switch off, which is how the wearer sees that groups are told apart.
        if reply.to.group { return "It was said to a group." }
        guard on, offered, mayNotify else { return "" }
        if !reply.canGoAlone { return "The name is too long to be sure of." }
        return marksGroups ? nil : "It may be from a group."
    }
}

/// An app whose messages can be answered. The glasses offer "Reply" for the same ones (`reply.rs`).
struct ReplyApp: Sendable, Equatable {
    let id: String
    let name: String
    /// How it is opened with the words filled in and the person still to be chosen; nil for Messages,
    /// which has a page of its own inside Lens.
    let filledIn: String?

    static let messages = ReplyApp(id: "com.apple.MobileSMS", name: "Messages", filledIn: nil)
    static let all = [
        messages,
        ReplyApp(id: "net.whatsapp.WhatsApp", name: "WhatsApp", filledIn: "whatsapp://send?text="),
        ReplyApp(id: "ph.telegra.Telegraph", name: "Telegram", filledIn: "tg://msg?text="),
    ]

    static func of(_ id: String) -> ReplyApp? { all.first { $0.id.caseInsensitiveCompare(id) == .orderedSame } }

    func link(_ text: String) -> URL? {
        var plain = CharacterSet.alphanumerics
        plain.insert(charactersIn: "-._~")
        return filledIn.flatMap { start in text.addingPercentEncoding(withAllowedCharacters: plain).flatMap { URL(string: start + $0) } }
    }
}

/// What became of a reply.
enum ReplyOutcome: Sendable, Equatable {
    /// Messages took it: the shortcut said so after its "Send Message" had ended without an error.
    case given
    /// Certainly not sent, and why.
    case notSent(String)
    /// It was passed to "Send Message" and nothing was heard after that.
    case unknown

    /// The words for the glasses. `waits`: it is on the iPhone as a notification to tap.
    func words(_ reply: WaitingReply, waits: Bool) -> String {
        switch self {
        case .given: "Given to Messages for \(reply.name): \(reply.text)"
        case .notSent(let why): "Not sent. " + (why.isEmpty ? "" : why + " ") + (waits ? "It waits on your iPhone: tap it there." : "Open Lens to set up replies.")
        case .unknown: "It may not have been sent. Look in Messages."
        }
    }
}

/// A way to send a reply with nobody at the phone.
protocol ReplySending: Sendable {
    func send(_ reply: WaitingReply) async -> ReplyOutcome
}

/// Sends by the wearer's own shortcut, "Lens Reply". Lens cannot send a message itself: iOS has no way
/// for that. It rings (a notification of its own, which starts the shortcut), and the shortcut then
/// comes here for the reply (`take`), says how many contacts have that name (`found`), sends it, and
/// says that it did (`sent`).
///
/// Each step is good once and for a while. A shortcut that starts late finds nothing, so what the wearer
/// was told is not sent is never sent after all.
actor ReplyDesk: ReplySending {
    struct Times: Sendable {
        /// Not every notification starts a shortcut: it rings once more after this long.
        var again: Duration = .seconds(8)
        var start: Duration = .seconds(18)
        var check: Duration = .seconds(12)
        var send: Duration = .seconds(20)
        var look: Duration = .milliseconds(100)
    }

    struct Refusal: LocalizedError, Equatable {
        let words: String
        var errorDescription: String? { words }
    }

    private enum Stage { case idle, offered, taken, handed }

    private let times: Times
    private let ring: @Sendable () async -> Void
    /// It goes to "Send Message" now: nothing else may offer to send it any more.
    private let handing: @Sendable () async -> Void
    private var stage = Stage.idle
    private var reply: WaitingReply?
    private var until = ContinuousClock.now
    private var outcome: ReplyOutcome?

    init(times: Times = Times(), ring: @escaping @Sendable () async -> Void, handing: @escaping @Sendable () async -> Void = {}) {
        (self.times, self.ring, self.handing) = (times, ring, handing)
    }

    func send(_ reply: WaitingReply) async -> ReplyOutcome { await send(reply, late: .zero) }

    /// `late`: the ring only comes after this long.
    func send(_ reply: WaitingReply, late: Duration) async -> ReplyOutcome {
        guard stage == .idle else { return .notSent("Another reply is under way.") }
        let clock = ContinuousClock()
        (self.reply, outcome, stage) = (reply, nil, .offered)
        until = clock.now + late + times.start
        var again: ContinuousClock.Instant? = clock.now + late + times.again
        await ring()
        while outcome == nil {
            if clock.now >= until {
                outcome = switch stage {
                case .handed: .unknown
                case .taken: .notSent("The shortcut stopped.")
                default: .notSent("The shortcut did not start.")
                }
                break
            }
            if stage == .offered, let due = again, clock.now >= due {
                again = nil
                await ring()
            }
            try? await Task.sleep(for: times.look)
        }
        // Nothing of it is kept.
        (stage, self.reply) = (.idle, nil)
        return outcome ?? .unknown
    }

    private func step(from: Stage, to: Stage, _ time: Duration) throws {
        guard outcome == nil, stage == from, ContinuousClock.now < until else { throw Refusal(words: "No reply from the glasses is waiting.") }
        (stage, until) = (to, .now + time)
    }

    func take() throws -> WaitingReply {
        try step(from: .offered, to: .taken, times.check)
        guard let reply else { throw Refusal(words: "No reply from the glasses is waiting.") }
        return reply
    }

    /// `count` contacts have the name. Only one is somebody.
    func found(_ count: Int) async throws {
        guard count == 1 else {
            try step(from: .taken, to: .taken, times.check)
            let why = count == 0 ? "No contact has exactly that name." : "\(count) contacts have that name."
            outcome = .notSent(why)
            throw Refusal(words: why)
        }
        try step(from: .taken, to: .handed, times.send)
        await handing()
    }

    func sent() throws {
        try step(from: .handed, to: .handed, times.send)
        outcome = .given
    }
}
