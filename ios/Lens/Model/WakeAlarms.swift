import Foundation
import Observation
import UserNotifications

/// The alarms: up to four, set on the Alarms page or by voice. Lens has the list; the glasses get
/// their times and ring them by themselves, and the phone rings each with a notification, which
/// comes even with Lens closed. Stopped or put off on either, it is on both while they are connected.
@MainActor
@Observable
final class WakeAlarms {
    static let shared = WakeAlarms()

    private struct Saved: Codable {
        var list = WakeAlarmList()
        /// When something that rang was last stopped, so that glasses that come back later hear of it.
        var stopped: Date?
    }

    private static let key = "wakeAlarms"

    private(set) var list = WakeAlarmList()
    /// How they stand on the glasses; nil while these are away.
    private(set) var told: WakeAlarmsTold?
    /// The connected firmware does not know alarms.
    private(set) var tooOld = false
    /// iOS lets Lens show notifications; nil until it has been asked.
    private(set) var allowed: Bool?
    /// The page is to be opened: a notification was tapped.
    var showPage = false

    @ObservationIgnored private var stopped: Date?
    /// Lens has a list of its own, even if there is nothing on it.
    @ObservationIgnored private var kept = false
    @ObservationIgnored private var session: GlassesSession?
    @ObservationIgnored private var news: Task<Void, Never>?
    @ObservationIgnored private var laying: Task<Void, Never>?

    private var calendar: Calendar { .autoupdatingCurrent }

    private init() {
        guard let data = UserDefaults.standard.data(forKey: Self.key), let saved = try? JSONDecoder().decode(Saved.self, from: data) else { return }
        (list, stopped, kept) = (saved.list, saved.stopped, true)
    }

    /// One line for the Glasses tab.
    var line: String {
        let now = Date()
        if let ring = told?.ringing.first { return "Ringing: " + (list.at(ring).map { WakeAlarm.said(minute: $0.minute) } ?? "now") }
        guard let next = list.next(after: now, calendar: calendar) else { return "None set" }
        let ahead = WakeAlarm.day(of: next.time, calendar: calendar) - WakeAlarm.day(of: now, calendar: calendar)
        let day = ahead == 0 ? "today" : ahead == 1 ? "tomorrow" : WakeAlarm.dayNames[(WakeAlarm.day(of: next.time, calendar: calendar) + 3) % 7]
        return "\(WakeAlarm.said(minute: next.alarm.minute)) \(day)"
    }

    /// Something rings or is put off, here or on the glasses.
    var underWay: Bool { told.map(\.underWay) ?? !list.underWay(now: Date(), stopped: stopped, calendar: calendar).isEmpty }

    // MARK: Changing them

    /// Returns why not, when all four are in use.
    func put(_ alarm: WakeAlarm) -> String? {
        var changed = list
        guard changed.put(alarm, now: Date(), calendar: calendar) else { return "All four alarms are in use." }
        change(to: changed)
        return nil
    }

    func remove(_ id: UUID) {
        var changed = list
        changed.remove(id)
        change(to: changed)
    }

    func set(_ alarm: WakeAlarm, on: Bool) {
        var alarm = alarm
        if on { alarm.setNext(after: Date(), calendar: calendar) } else { alarm.on = false }
        _ = put(alarm)
    }

    /// Asked for out loud. Returns what to answer in place of the desktop's words, when it could not be done.
    func take(_ said: WakeAlarmSaid) -> String? {
        var changed = list
        let ringing = underWay
        switch changed.take(said, underWay: ringing, now: Date(), calendar: calendar) {
        case .changed:
            change(to: changed)
            if said.cancel == true, said.all == true, ringing { stop() }
            return nil
        case .stop:
            stop()
            return "Alarm stopped."
        case .snooze:
            snooze()
            return nil
        case .no(let why):
            return why
        }
    }

    private func change(to changed: WakeAlarmList) {
        guard changed != list || !kept else { return }
        for alarm in list.all where changed.all.first(where: { $0.id == alarm.id }) != alarm {
            clear(alarm)
            UNUserNotificationCenter.current().removePendingNotificationRequests(withIdentifiers: Self.every(alarm))
        }
        list = changed
        save()
        LinkJournal.note("alarms: \(list.all.filter(\.on).count) on")
        layOut(asking: true)
        tellGlasses(.set(list))
    }

    // MARK: One that rings

    func stop() {
        Task { await stopNow() }
    }

    func snooze() {
        Task { await snoozeNow() }
    }

    /// Over, here and on the glasses.
    func stopNow() async {
        LinkJournal.note("alarm stopped on the phone")
        over()
        await send(.stop)
    }

    /// Nine minutes more, here and on the glasses.
    func snoozeNow() async {
        LinkJournal.note("alarm put off on the phone")
        for alarm in list.underWay(now: Date(), stopped: stopped, calendar: calendar) { again(alarm) }
        await send(.snooze)
    }

    func seenMissed() {
        tellGlasses(.seen)
    }

    private func over() {
        stopped = Date()
        save()
        for alarm in list.all { clear(alarm) }
    }

    // MARK: The glasses

    /// The glasses are there: they get the list if theirs is another one. They are told nothing they
    /// already have, since that would write their storage again.
    func connected(_ session: GlassesSession) async {
        self.session = session
        tooOld = false
        news?.cancel()
        news = Task { [weak self] in
            for await told in session.alarmNews { self?.heard(told, from: session) }
        }
        var answer = try? await session.alarms(.state)
        if answer == nil { answer = try? await session.alarms(.state) }
        guard self.session === session else { return }
        guard let answer else {
            tooOld = true
            return
        }
        if !kept, answer.alarms.contains(where: \.on) {
            // Lens was installed again. The glasses still have them, without their names.
            list.adopt(answer)
            save()
            layOut(asking: true)
        }
        heard(answer, from: session)
        if answer.alarms != WakeAlarmsTold.kept(list) { await send(.set(list)) }
    }

    func disconnected() {
        news?.cancel()
        (news, session, told) = (nil, nil, nil)
    }

    private func tellGlasses(_ ask: WakeAlarmsTold.Ask) {
        Task { await send(ask) }
    }

    /// What does not arrive is made up for at the next connection.
    private func send(_ ask: WakeAlarmsTold.Ask) async {
        guard let session, !tooOld, let answer = try? await session.alarms(ask) else { return }
        heard(answer, from: session)
    }

    private func heard(_ now: WakeAlarmsTold, from session: GlassesSession) {
        guard self.session === session else { return }
        let before = told
        told = now
        if list.stoppedHere(now, stopped: stopped, now: Date(), calendar: calendar) {
            tellGlasses(.stop)
            return
        }
        for place in now.snoozed where before?.snoozed.contains(place) != true {
            // Put off there, by the wearer or because nobody answered: the phone rings again with them.
            if let alarm = list.at(place) { again(alarm) }
        }
        if before?.underWay == true, !now.underWay, now.missed == nil || now.missed == before?.missed {
            LinkJournal.note("alarm stopped on the glasses")
            over()
        }
    }

    // MARK: The phone

    /// Lens has started: what was planned is planned again.
    func open() {
        if kept { layOut(asking: false) }
    }

    private static func again(_ alarm: WakeAlarm) -> String { "\(WakeAlarmList.prefix)\(alarm.id.uuidString)-again" }

    private static func every(_ alarm: WakeAlarm) -> [String] {
        let id = WakeAlarmList.prefix + alarm.id.uuidString
        return [id, again(alarm)] + (0..<7).map { "\(id)-\($0)" }
    }

    /// Its notifications go from the screen, and what was put off does not come. Its other times stay.
    private func clear(_ alarm: WakeAlarm) {
        let center = UNUserNotificationCenter.current()
        center.removeDeliveredNotifications(withIdentifiers: Self.every(alarm))
        center.removePendingNotificationRequests(withIdentifiers: [Self.again(alarm)])
    }

    private func content(_ alarm: WakeAlarm) -> UNMutableNotificationContent {
        let content = UNMutableNotificationContent()
        content.title = alarm.name.isEmpty ? "Alarm" : alarm.name
        content.body = WakeAlarm.said(minute: alarm.minute)
        content.sound = UNNotificationSound(named: UNNotificationSoundName("alarm.wav"))
        content.categoryIdentifier = AlarmNotices.category
        return content
    }

    private func again(_ alarm: WakeAlarm) {
        let center = UNUserNotificationCenter.current()
        center.removeDeliveredNotifications(withIdentifiers: Self.every(alarm))
        let trigger = UNTimeIntervalNotificationTrigger(timeInterval: WakeAlarm.snooze, repeats: false)
        center.add(UNNotificationRequest(identifier: Self.again(alarm), content: content(alarm), trigger: trigger))
    }

    /// All of them anew, one laying-out after the other.
    private func layOut(asking: Bool) {
        let rings = list.rings(now: Date(), calendar: calendar)
        let before = laying
        laying = Task {
            await before?.value
            let center = UNUserNotificationCenter.current()
            if asking, !rings.isEmpty { _ = try? await center.requestAuthorization(options: [.alert, .sound]) }
            await readAllowed()
            // One with the same name takes the place of the other.
            for ring in rings {
                let trigger = UNCalendarNotificationTrigger(dateMatching: ring.parts, repeats: ring.repeats)
                try? await center.add(UNNotificationRequest(identifier: ring.id, content: content(ring.alarm), trigger: trigger))
            }
        }
    }

    func readAllowed() async {
        let settings = await UNUserNotificationCenter.current().notificationSettings()
        allowed = switch settings.authorizationStatus {
        case .notDetermined: nil
        case .denied: false
        default: settings.soundSetting != .disabled
        }
    }

    private func save() {
        kept = true
        if let data = try? JSONEncoder().encode(Saved(list: list, stopped: stopped)) { UserDefaults.standard.set(data, forKey: Self.key) }
    }
}

/// What is pressed on an alarm's notification, also while Lens is closed.
final class AlarmNotices: NSObject, UNUserNotificationCenterDelegate, Sendable {
    static let shared = AlarmNotices()
    static let category = "alarm"

    func install() {
        let center = UNUserNotificationCenter.current()
        center.delegate = self
        center.setNotificationCategories([
            UNNotificationCategory(identifier: Self.category, actions: [
                UNNotificationAction(identifier: "stop", title: "Stop"),
                UNNotificationAction(identifier: "snooze", title: "Snooze 9 minutes"),
            ], intentIdentifiers: []),
        ])
    }

    /// With Lens on the screen: an alarm or a timer rings as it does otherwise; the rest stays as it was, unseen.
    func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification,
                                withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void) {
        let id = notification.request.identifier
        // What starts the reply shortcut is put in the list, or it might start nothing.
        if id.hasPrefix(ReplyCenter.ringNotice) { return completionHandler([.list]) }
        completionHandler(id == ReplyCenter.tapNotice || id.hasPrefix(WakeAlarmList.prefix) || id.hasPrefix("timer-") ? [.banner, .list, .sound] : [])
    }

    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
                                withCompletionHandler completionHandler: @escaping () -> Void) {
        let action = response.actionIdentifier
        let alarm = response.notification.request.identifier.hasPrefix(WakeAlarmList.prefix)
        let reply = response.notification.request.identifier == ReplyCenter.tapNotice && action == UNNotificationDefaultActionIdentifier
        nonisolated(unsafe) let info = response.notification.request.content.userInfo
        // Called on the main thread, and to be answered there once the glasses have been told.
        nonisolated(unsafe) let done = completionHandler
        Task { @MainActor in
            defer { done() }
            if reply { ReplyCenter.shared.tapped(info) }
            guard alarm else { return }
            switch action {
            case "stop": await WakeAlarms.shared.stopNow()
            case "snooze": await WakeAlarms.shared.snoozeNow()
            case UNNotificationDefaultActionIdentifier: WakeAlarms.shared.showPage = true
            default: break
            }
        }
    }
}
