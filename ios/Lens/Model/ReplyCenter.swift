import Foundation
import UIKit
import UserNotifications

/// Sends the ready replies chosen on the glasses, or has them wait on this iPhone to be tapped.
///
/// iOS lets no app send a message by itself. What can is a shortcut of the wearer's own, started by a
/// notification of Lens (iOS 27); without one, or when it does not run, the reply is a notification that
/// opens the message filled in.
@MainActor
@Observable
final class ReplyCenter {
    static let shared: ReplyCenter = ReplyCenter()
    static let shortcut = "Lens Reply"
    /// What starts the shortcut. It names nobody. The glasses show no notification of Lens that begins
    /// with "Reply " (`phone.rs`).
    nonisolated static let ringTitle = "Reply from the glasses"
    nonisolated static let ringNotice = "reply-ring", tapNotice = "reply-tap"
    private static let automationKey: String = "replyAutomationWorks", shortcutKey: String = "replyShortcutWorks"
    private static let handsFreeKey: String = "replyWithoutTap", groupsKey: String = "replyGroupsMarked", triesKey: String = "replyTries"

    /// Whether this iOS can start a shortcut from a notification.
    static var canAutomate: Bool { if #available(iOS 27, *) { true } else { false } }

    /// The wearer's shortcut went through once in a test, started by Lens and by a notification.
    private(set) var shortcutWorks: Bool = UserDefaults.standard.bool(forKey: ReplyCenter.shortcutKey)
    private(set) var automationWorks: Bool = UserDefaults.standard.bool(forKey: ReplyCenter.automationKey)

    /// The switch "Send without a tap". Off until the wearer turns it on, which needs a passed test.
    private(set) var handsFree: Bool = UserDefaults.standard.bool(forKey: ReplyCenter.handsFreeKey)
    /// A message to a group came marked as one, at least once.
    private(set) var marksGroups: Bool = UserDefaults.standard.bool(forKey: ReplyCenter.groupsKey)
    /// Tests started by a notification: how many went through, of how many.
    private(set) var tries: [Int] = UserDefaults.standard.array(forKey: ReplyCenter.triesKey) as? [Int] ?? [0, 0]

    func rules(mayNotify: Bool) -> HandsFree {
        HandsFree(on: handsFree, tested: automationWorks, starts: Self.canAutomate, mayNotify: mayNotify, marksGroups: marksGroups)
    }

    func setHandsFree(_ on: Bool) {
        handsFree = on && rules(mayNotify: true).offered
        UserDefaults.standard.set(handsFree, forKey: Self.handsFreeKey)
    }

    /// One that was tapped, to be finished on the screen.
    struct Finishing: Identifiable { let id = UUID(); let reply: WaitingReply }
    var finishing: Finishing?

    /// How the ring comes: at once, after a wait (a test), or not at all, as Lens opens the shortcut itself.
    private enum Ring { case now, after(TimeInterval), none }
    @ObservationIgnored private var ringing: Ring = .now
    @ObservationIgnored private(set) lazy var desk: ReplyDesk = ReplyDesk(
        ring: { await ReplyCenter.shared.ring() },
        handing: { await ReplyCenter.shared.withdraw() }
    )

    /// A reply chosen on the glasses. Returns the words for them.
    func answer(_ reply: WaitingReply) async -> String {
        let app = UIApplication.shared
        var task = UIBackgroundTaskIdentifier.invalid
        task = app.beginBackgroundTask { app.endBackgroundTask(task); task = .invalid }
        defer { if task != .invalid { app.endBackgroundTask(task) } }

        let may = await Self.mayNotify()
        if reply.to.group, ReplyApp.of(reply.to.app) == .messages, !marksGroups {
            marksGroups = true
            UserDefaults.standard.set(true, forKey: Self.groupsKey)
        }
        if let why = rules(mayNotify: may).waits(reply) {
            if may { wait(reply) }
            return ReplyOutcome.notSent(why).words(reply, waits: may)
        }
        // iOS puts this one up by itself if Lens is stopped before the shortcut comes for the reply.
        wait(reply, after: 32)
        ringing = .now
        let outcome = await desk.send(reply)
        quiet()
        if case .notSent = outcome { wait(reply) }
        LinkJournal.note("a reply from the glasses: \(outcome == .given ? "given to Messages" : outcome == .unknown ? "not known if sent" : "not sent, waits on the phone")")
        return outcome.words(reply, waits: true)
    }

    // MARK: Setting it up

    /// A real message to `person`, by the shortcut. `automatic`: started by a notification after a few
    /// seconds, in which the iPhone can be locked; else the caller opens the shortcut.
    func test(_ person: String, automatic: Bool, wait seconds: TimeInterval) async -> ReplyOutcome {
        let reply = WaitingReply(to: ReplySender(app: ReplyApp.messages.id, title: person), text: "A test of replies from the glasses")
        ringing = automatic ? .after(seconds) : .none
        let outcome = await desk.send(reply, late: .seconds(seconds))
        quiet()
        if outcome == .given {
            shortcutWorks = true
            UserDefaults.standard.set(true, forKey: Self.shortcutKey)
        }
        if automatic {
            automationWorks = outcome == .given
            UserDefaults.standard.set(automationWorks, forKey: Self.automationKey)
            tries = [tries[0] + (automationWorks ? 1 : 0), tries[1] + 1]
            UserDefaults.standard.set(tries, forKey: Self.triesKey)
            // What failed is not relied on: the wearer switches it on again after a test that passed.
            if !automationWorks { setHandsFree(false) }
        }
        return outcome
    }

    /// Send one that waited by the shortcut, which the caller opens.
    func finishByShortcut(_ reply: WaitingReply) async -> ReplyOutcome {
        ringing = .none
        return await desk.send(reply)
    }

    static var shortcutLink: URL? {
        shortcut.addingPercentEncoding(withAllowedCharacters: .alphanumerics).flatMap { URL(string: "shortcuts://run-shortcut?name=\($0)") }
    }

    static func mayNotify() async -> Bool {
        let status = await UNUserNotificationCenter.current().notificationSettings().authorizationStatus
        return status == .authorized || status == .provisional
    }

    static func askToNotify() async -> Bool {
        (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])) ?? false
    }

    // MARK: Its notifications

    private func ring() async {
        let content = UNMutableNotificationContent()
        content.title = Self.ringTitle
        content.body = "Handed to your shortcut."
        content.interruptionLevel = .passive
        var after: UNNotificationTrigger?
        switch ringing {
        case .none: return
        case .now: break
        case .after(let seconds):
            after = UNTimeIntervalNotificationTrigger(timeInterval: max(1, seconds), repeats: false)
            // If it has to ring again, then at once.
            ringing = .now
        }
        try? await UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: "\(Self.ringNotice)-\(UUID().uuidString)", content: content, trigger: after))
    }

    /// The rings have done their work, or will not any more.
    private func quiet() {
        let center = UNUserNotificationCenter.current()
        Task {
            let old = await center.deliveredNotifications().map(\.request.identifier).filter { $0.hasPrefix(Self.ringNotice) }
            let due = await center.pendingNotificationRequests().map(\.identifier).filter { $0.hasPrefix(Self.ringNotice) }
            center.removeDeliveredNotifications(withIdentifiers: old)
            center.removePendingNotificationRequests(withIdentifiers: due)
        }
    }

    /// The reply as a notification to tap. A newer one takes the place of the last.
    private func wait(_ reply: WaitingReply, after seconds: TimeInterval? = nil) {
        let content = UNMutableNotificationContent()
        content.title = "Reply to \(reply.name)"
        content.body = "\(reply.text). Tap to send."
        content.sound = .default
        content.userInfo = ["app": reply.to.app, "title": reply.to.title, "group": reply.to.group, "text": reply.text]
        let trigger = seconds.map { UNTimeIntervalNotificationTrigger(timeInterval: $0, repeats: false) }
        UNUserNotificationCenter.current().add(UNNotificationRequest(identifier: Self.tapNotice, content: content, trigger: trigger))
    }

    /// The waiting one is on its way another way, or was dealt with.
    func withdraw() {
        let center = UNUserNotificationCenter.current()
        center.removePendingNotificationRequests(withIdentifiers: [Self.tapNotice])
        center.removeDeliveredNotifications(withIdentifiers: [Self.tapNotice])
    }

    /// The waiting one was tapped.
    func tapped(_ info: [AnyHashable: Any]) {
        guard let app = info["app"] as? String, let title = info["title"] as? String, let text = info["text"] as? String else { return }
        let sender = ReplySender(app: app, title: title, group: info["group"] as? Bool ?? true)
        finishing = Finishing(reply: WaitingReply(to: sender, text: text))
    }
}
