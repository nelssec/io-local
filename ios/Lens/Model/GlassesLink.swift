import CryptoKit
import SwiftUI
import UIKit

/// What thinks for Lens, as the glasses bridge needs it: the desktop relay, or this phone, which has no agents.
struct RelayBackend: GlassesBackend {
    private var brain: any LensBrain {
        get throws {
            guard let brain = Brain.current else { throw RelayError.badURL }
            return brain
        }
    }
    private var relay: Relay {
        get throws {
            guard let relay = Relay.current else { throw RelayError.badURL }
            return relay
        }
    }

    func glance() async throws -> GlanceFeed {
        let feed = try await brain.glance()
        if await !DayKeeper.shared.remindersOn { await TodoBoard.shared.heard(count: feed.todoCount ?? feed.todos?.count) }
        // Asked for from the desktop, so a fault can be looked into without a tap on the phone.
        if feed.wantLog == true { await GlassesLink.shared.sendLogWhenAsked() }
        // The relay is there: what was marked while it was not goes to it.
        await MomentsRunner.shared.handOver()
        return feed
    }
    func mark(id: String, at: Date) async throws { try await MomentsRunner.shared.tapped(id: id, at: at) }
    func agents() async throws -> [AgentInfo] { try await brain.agents() }
    func recent() async throws -> [RecentMeeting] { try await brain.recent() }
    func todoDone(title: String) async throws { try await brain.todoDone(title) }
    func todoDone(_ todo: GlanceFeed.Todo) async throws {
        if let id = todo.reminder { try await DayKeeper.shared.done(id) } else { try await brain.todoDone(todo.title) }
        await TodoBoard.shared.touched()
    }
    func todoLate(tag: UInt32, known: GlanceFeed.Todo?) async throws {
        if let known { try await todoDone(known) } else if await DayKeeper.shared.remindersOn { try await DayKeeper.shared.done(tag: tag) }
    }
    func todoAdd(tag: UInt32, at: Int, made: Date) async throws { try await DayKeeper.shared.add(tag: tag, at: at, made: made) }
    func lists() async -> DayLists? { await DayKeeper.shared.today() }
    func cards() async -> DataCards.Wire? { await DataCards.shared.turn() }
    func replies() async -> [String] { ReadyReplies.kept }
    func reply(_ reply: WaitingReply) async -> String { await ReplyCenter.shared.answer(reply) }
    func agentSummary(pane: String) async throws -> AgentSummary { try await relay.agentSummary(pane) }
    func agentAnswer(pane: String, choice: String, mark: String) async throws {
        try await relay.agentAnswer(pane, choice: choice, mark: mark)
    }
    func agentOutput(pane: String) async throws -> String { try await relay.agentOutput(pane) }
    func agentPrompt(pane: String, text: String) async throws { try await relay.agentPrompt(pane, text) }
    func ask(_ question: String, after turns: [AskTurn]) async throws -> String {
        // On the lens there is room for a few words of what went wrong.
        do { return try await AskAwake.during { try await brain.ask(question, talk: turns) } } catch { throw LensWords.short(error) }
    }
}

/// Keeps Lens connected to the glasses over Bluetooth and feeds their dashboard, with no other app
/// and no desktop Bluetooth in between. Needs the io-local firmware on the glasses.
@MainActor
@Observable
final class GlassesLink {
    static let shared = GlassesLink()

    enum State: Equatable {
        case off
        case searching
        case connected
        case waiting(String)
    }

    private static let enabledKey = "glassesDirectLink"
    private static let knownKey = "glassesPeripheral"
    private static let settingsKey = "glassesSettings"
    private static let phoneKey = "glassesPhoneID"
    private static let confirmKey = "glassesConfirmBeforeSending"

    private(set) var state: State = .off {
        didSet {
            if state == .connected { droppedAt = nil } else if oldValue == .connected { droppedAt = Date() }
        }
    }
    @ObservationIgnored private var droppedAt: Date?

    /// The glasses are connected, or were until a moment ago: a short drop does not count as the
    /// wearer having left them behind.
    var withWearer: Bool {
        state == .connected || droppedAt.map { Date().timeIntervalSince($0) < 120 } ?? false
    }
    private(set) var firmware: String?
    private(set) var battery: Int?
    private var session: GlassesSession?
    private var bridge: GlassesBridge?
    private var loop: Task<Void, Never>?
    /// Switching sound-keeping on by default, for the connection under way.
    @ObservationIgnored private var keepDefault: Task<Void, Never>?
    /// When the link under way was signed in and working.
    @ObservationIgnored private var readyAt: Date?

    var enabled: Bool {
        get { UserDefaults.standard.bool(forKey: Self.enabledKey) }
        set {
            UserDefaults.standard.set(newValue, forKey: Self.enabledKey)
            newValue ? start() : stop()
        }
    }

    var connected: Bool { state == .connected }

    /// Show the driving screen, or take it away with `.off`. Kept by the navigator, so a link
    /// that connects mid-drive is given the current one.
    func show(_ nav: NavFrame) {
        bridge?.post(.nav(nav))
    }

    /// Hand the glasses' dashboard something to show. Dropped when the glasses are not connected.
    func post(_ event: GlassesBridge.Event) {
        bridge?.post(event)
    }

    private var sendingLog = false

    /// The desktop asked for the log: read it and send it, once at a time and without waiting here.
    func sendLogWhenAsked() {
        guard !sendingLog else { return }
        sendingLog = true
        Task {
            defer { sendingLog = false }
            LinkJournal.note("the desktop asked for the glasses' log", soon: true)
            try? await sendLog()
        }
    }

    /// The session a backup reads the glasses' storage through (`BackupRun`). Throws while the
    /// glasses are away; the backup waits and asks again.
    func storageSession() throws -> GlassesSession {
        try live()
    }

    /// Whether the glasses keep sound on their own storage while the phone is away.
    func keepsSound() async throws -> Bool {
        try await GlassesStorage.keeping(live()).keep
    }

    /// Whether the glasses may save dashboards and settings on their storage; nil if they do not say.
    func storageStanding() async throws -> GlassesStorage.Standing {
        try await GlassesStorage.standing(live())
    }

    /// Agreed to in Maintenance: test the storage and take it, without keeping sound.
    func takeStorage() async throws {
        let session = try live()
        UserDefaults.standard.set(true, forKey: GlassesStorage.storeAgreedKey)
        try await GlassesStorage.prepare(session, agreed: true)
    }

    /// Switch keeping sound on the glasses on or off, from Maintenance. The choice is noted:
    /// an off made here is left alone from then on (`GlassesStorage.keepByDefault`). Switching
    /// it on runs the storage test first if it has not passed since the glasses were switched
    /// on, and then takes the stock firmware's data area for good.
    func keepSound(_ on: Bool) async throws {
        let session = try live()
        if on {
            try await GlassesStorage.switchKeepOn(session)
        } else {
            try await GlassesStorage.keep(session, on: false)
        }
        GlassesStorage.noteKeepChoice(on)
    }

    /// After each connection: the glasses keep sound unless that was switched off in
    /// Maintenance. Glasses that never did are not touched before the question was answered. They refuse in their first 75 seconds and during an update, so it is
    /// tried a few times while this connection lasts.
    /// Only once listening has been agreed to; `listeningAgreed` comes back here then.
    private func keepSoundByDefault(_ session: GlassesSession) {
        keepDefault?.cancel()
        guard ListeningConsent.agreed() else { return }
        keepDefault = Task { [weak self] in
            for attempt in 0..<5 {
                if attempt > 0 { try? await Task.sleep(for: .seconds(45)) }
                guard !Task.isCancelled, let self, self.session === session else { return }
                switch await GlassesStorage.keepByDefault(session) {
                case .alreadyOn, .leftOff:
                    return
                case .notAgreed:
                    if !UserDefaults.standard.bool(forKey: GlassesStorage.areaAskedKey) { FirstQuestions.shared.askArea() }
                    return
                case .switchedOn:
                    LinkJournal.note("the glasses now keep sound on their own storage (switched on by default)")
                    return
                case .notYet(let why):
                    LinkJournal.note("keeping sound on the glasses could not be switched on yet: \(why)")
                }
            }
        }
    }

    /// Listening was agreed to just now: what waited for that at the connection.
    func listeningAgreed() {
        if let session { keepSoundByDefault(session) }
    }

    /// Agreed just now that the glasses may take the maker's data area.
    func areaAgreed() {
        if let session { keepSoundByDefault(session) }
    }

    /// Erase the sound the glasses are holding for when the phone comes back.
    func forgetStoredSound() async throws {
        try await GlassesStorage.forget(live())
    }

    /// The test of the glasses' extra memory (`ExtraMemory`): how it stands; begun; its pattern read
    /// back now. Each is written in the phone's log.
    func memoryState() async throws -> ExtraMemory.State {
        try await ExtraMemory.ask(live())
    }

    func testMemory(off: ExtraMemory.OffTime) async throws -> ExtraMemory.State {
        try await ExtraMemory.test(live(), off: off, note: { LinkJournal.note($0) })
    }

    func checkMemoryPattern() async throws -> ExtraMemory.State {
        try await ExtraMemory.checkNow(live(), note: { LinkJournal.note($0) })
    }

    /// Which places of the record area are empty (`RecordArea`). Only read; what came of it goes into the journal.
    func recordArea() async throws -> RecordArea.Seen {
        do {
            let seen = try await RecordArea.look(live())
            LinkJournal.note(seen.line, soon: true)
            return seen
        } catch {
            LinkJournal.note("record area: not seen, \(error.localizedDescription)", soon: true)
            throw error
        }
    }

    /// The kept settings of the battery-powered chips (`HeldRecord`): how they compare. Only asked.
    func heldRecord() async throws -> HeldRecord.State {
        try await HeldRecord.ask(live())
    }

    /// "Mark my own voice" (`WearerMark`): how it stands on the glasses, or switched there.
    func wearerMark(on: Bool? = nil) async throws -> WearerMark.State {
        let state = try await WearerMark.ask(live(), on: on)
        if let on { LinkJournal.note("mark my own voice: switched \(on ? "on" : "off")") }
        return state
    }

    /// The microphone's sound collected in blocks (`MicBlocks`): how it stands, or switched.
    func micBlocks(on: Bool? = nil) async throws -> MicBlocks.State {
        let state = try await MicBlocks.ask(live(), on: on)
        if let on { LinkJournal.note("microphone in blocks: switched \(on ? "on" : "off")") }
        return state
    }

    /// One step of setting up the glasses' compass (`CompassSetup`): asked, and waited for.
    func compassStep(_ step: CompassSetup.Step) async throws -> CompassSetup.State {
        try await CompassSetup.perform(live(), step)
    }

    /// Something for the glasses' compass other than a step of the set-up (`CompassSetup.send`).
    func compassSend(_ json: String) async throws -> CompassSetup.State {
        try await CompassSetup.send(live(), json)
    }

    /// Fetch the glasses' own log and hand it to the desktop, for working out what went wrong.
    func sendLog() async throws {
        let log = try await live().log()
        _ = try? await Relay.current?.saveGlassesLog(log)
    }

    /// Which apps' phone notifications the glasses show. Kept here; the glasses are told again
    /// each time they connect.
    var notifications: NotifyApps.Choice {
        get {
            let store = UserDefaults.standard
            var choice = NotifyApps.Choice()
            choice.on = store.bool(forKey: "notifyOn")
            if let apps = store.stringArray(forKey: "notifyApps") { choice.apps = Set(apps) }
            choice.others = store.bool(forKey: "notifyOthers")
            return choice
        }
        set {
            let store = UserDefaults.standard
            store.set(newValue.on, forKey: "notifyOn")
            store.set(newValue.apps.sorted(), forKey: "notifyApps")
            store.set(newValue.others, forKey: "notifyOthers")
            bridge?.post(.notify(NotifyApps.rows(newValue)))
        }
    }

    /// Off: what you say is sent after three seconds unless you turn the crown. On: it waits for a press.
    var confirmBeforeSending: Bool {
        get {
            access(keyPath: \.confirmBeforeSending)
            return UserDefaults.standard.bool(forKey: Self.confirmKey)
        }
        set {
            withMutation(keyPath: \.confirmBeforeSending) {
                UserDefaults.standard.set(newValue, forKey: Self.confirmKey)
            }
            let bridge = bridge
            Task { await bridge?.setSendAfter(newValue ? nil : .seconds(3)) }
        }
    }

    /// Six bytes that name this phone to the glasses, made up once.
    private var phone: Data {
        if let saved = UserDefaults.standard.data(forKey: Self.phoneKey), saved.count == 6 { return saved }
        let made = Data((0..<6).map { _ in UInt8.random(in: 0...255) })
        UserDefaults.standard.set(made, forKey: Self.phoneKey)
        return made
    }

    @ObservationIgnored private var timeWatch: [any NSObjectProtocol] = []

    /// The glasses keep the time and the time zone's rule by themselves; what they cannot know is that
    /// the phone was taken to another zone or its clock was set.
    private func watchTime() {
        guard timeWatch.isEmpty else { return }
        for name in [Notification.Name.NSSystemTimeZoneDidChange, .NSSystemClockDidChange, UIApplication.significantTimeChangeNotification] {
            timeWatch.append(NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { _ in
                MainActor.assumeIsolated { GlassesLink.shared.post(.clock) }
            })
        }
    }

    func start() {
        guard enabled, loop == nil else { return }
        watchTime()
        UIDevice.current.isBatteryMonitoringEnabled = true
        loop = Task { [weak self] in
            while !Task.isCancelled {
                // After a link that had been working, the glasses are asked for again at once:
                // in the background Lens runs only for a moment after the link ends, and a
                // connection asked for by then is one iOS holds while Lens sleeps.
                if await self?.connectOnce() == true { continue }
                // Otherwise a short wait, which iOS is asked to let run its length.
                let grace = UIApplication.shared.beginBackgroundTask(withName: "Glasses link")
                try? await Task.sleep(for: .seconds(5))
                guard grace != .invalid else { continue }
                Task {
                    try? await Task.sleep(for: .seconds(2))
                    UIApplication.shared.endBackgroundTask(grace)
                }
            }
        }
    }

    func stop() {
        loop?.cancel()
        loop = nil
        BluetoothCentral.shared.letGo()
        LostGlasses.shared.clear()
        session = nil
        state = .off
    }

    /// A fresh, signed-in connection for one job outside the dashboard, such as a firmware update.
    /// The caller closes the link when done.
    func openSession() async throws -> (link: BluetoothLink, session: GlassesSession) {
        try? await Relay.current?.releaseGlasses()
        let known = UserDefaults.standard.string(forKey: Self.knownKey).flatMap(UUID.init(uuidString:))
        let link = BluetoothLink(known: known)
        do {
            let found = try await link.open()
            UserDefaults.standard.set(found.uuidString, forKey: Self.knownKey)
            // Stock firmware needs a moment after connecting before it answers.
            try await Task.sleep(for: .seconds(3))
            let session = GlassesSession(transport: link, phone: phone)
            try await session.signIn()
            try await Task.sleep(for: .seconds(2))
            return (link, session)
        } catch {
            link.close()
            throw error
        }
    }

    /// Returns whether the link had been working for a while before it ended.
    private func connectOnce() async -> Bool {
        Crumbs.mark("glasses: searching")
        state = .searching
        // The desktop can hold the glasses' one Bluetooth connection too. Ask it to let go,
        // without waiting for its answer: the glasses are asked for meanwhile.
        Task { try? await Relay.current?.releaseGlasses() }
        readyAt = nil
        let known = UserDefaults.standard.string(forKey: Self.knownKey).flatMap(UUID.init(uuidString:))
        let link = BluetoothLink(known: known) { [weak self] why in
            Task { @MainActor in
                guard let self, self.enabled, self.state != .connected else { return }
                self.state = why.map(State.waiting) ?? .searching
            }
        }
        defer { link.close() }
        do {
            let found = try await link.open()
            UserDefaults.standard.set(found.uuidString, forKey: Self.knownKey)
            Crumbs.mark("glasses: found, signing in")
            let session = GlassesSession(transport: link, phone: phone)
            let bridge = GlassesBridge(
                session: session, backend: RelayBackend(), voice: PhoneMicrophone.shared,
                sendAfter: confirmBeforeSending ? nil : .seconds(3), talk: .shared,
                mapPage: { page, look in Task { @MainActor in Travel.shared.page(page, look: look) } },
                findPlaces: { await NearbyPlaces.shared.find($0) }
            )
            self.bridge = bridge
            bridge.post(.nav(Navigator.shared.frame))
            bridge.post(.notify(NotifyApps.rows(notifications)))
            bridge.post(.pause(until: ListeningPause.shared.until))
            bridge.post(.timers(Timers.shared.wire))
            let ticker = Task {
                var turn = 0
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(15))
                    bridge.post(.refresh)
                    // Once an hour: the glasses' own clock drifts.
                    turn += 1
                    if turn % 240 == 0 { bridge.post(.clock) }
                }
            }
            // Whether they are open or folded, as they last said it: folded glasses are not missed.
            let wear = Task { for await open in session.opened {
                LostGlasses.shared.seen(worn: open)
                if !open { ProactiveCards.shared.glassesGone() }
            } }
            // Brightness and the like, changed on the glasses: io-local starts with its own defaults, so it is
            // Lens that keeps them. Not before the saved ones have been put back.
            let changes = Task { [weak self] in for await raw in session.settingsNews { self?.changedOnGlasses(raw, by: session) } }
            defer {
                wear.cancel()
                changes.cancel()
                self.settingsPutBack = false
                ticker.cancel()
                self.session = nil
                self.bridge = nil
                GlassesEars.shared.disconnected()
                ProactiveCards.shared.glassesGone()
                WakeAlarms.shared.disconnected()
                HostedApps.shared.disconnected()
                GlassesMirror.shared.disconnected()
                Travel.shared.page(0)
                StreetMap.shared.disconnected()
            }
            let level = UIDevice.current.batteryLevel
            let charging = [.charging, .full].contains(UIDevice.current.batteryState)
            try await bridge.run(battery: level < 0 ? 100 : Int(level * 100), charging: charging) { [weak self] in
                Crumbs.mark("glasses: connected")
                await self?.ready(session)
            }
        } catch is CancellationError {
            return false
        } catch {
            LinkJournal.note("Lens gave the link up: \(error.localizedDescription)")
            if !Task.isCancelled {
                state = .waiting(error.localizedDescription)
                if readyAt != nil { LostGlasses.shared.down() }
            }
        }
        return readyAt.map { Date().timeIntervalSince($0) > 10 } ?? false
    }

    private func ready(_ session: GlassesSession) async {
        self.session = session
        own.connected()
        alerts.connected()
        state = .connected
        readyAt = Date()
        LostGlasses.shared.back()
        if let status = try? await session.status() {
            firmware = status.firmware
            battery = status.battery
        }
        // io-local starts with its own defaults every time. Put back what was last saved from Lens; another
        // firmware may have more settings or fewer, and then those that both know (`SavedSettings`).
        if let current = try? await session.readSettings() {
            let saved = UserDefaults.standard.data(forKey: Self.settingsKey)
            if let saved, let restored = SavedSettings.restored(saved, onto: current) {
                settingsPutBack = (try? await session.writeSettings(restored)) != nil
                if saved.count != current.count { LinkJournal.note("the glasses have \(current.count) bytes of settings and \(saved.count) were saved: those both know were put back") }
            } else {
                settingsPutBack = true
            }
        }
        Task { await WakeAlarms.shared.connected(session) }
        Ahead.shared.glassesConnected()
        GlassesEars.shared.connected(session)
        keepSoundByDefault(session)
        CompassKeeper.shared.glassesConnected()
        HostedApps.shared.connected(session)
        GlassesDashboards.shared.connected(session)
        Teleprompter.shared.connected(session)
        GlassesMirror.shared.connected(session)
    }

    // MARK: Settings, straight to the glasses

    /// Send an io-local build to the glasses over this connection: the desktop's, or with `published` that
    /// release, from GitHub or from this Lens itself. They check it, write it and
    /// restart; the connection ends there and Lens finds them again by itself.
    func install(_ offer: Relay.IoLocalUpdate, published: PublishedRelease? = nil, progress: @escaping @Sendable (Double) -> Void) async throws {
        let relay = Relay.current
        guard published != nil || relay != nil else { throw RelayError.badURL }
        let session = try live()
        let payload: Data
        if let published {
            payload = try await FirmwareSources().piece(.payload, of: published)
        } else {
            guard let relay else { throw RelayError.badURL }
            payload = try await relay.ioLocalPayload()
        }
        let hash = SHA256.hash(data: payload).map { String(format: "%02x", $0) }.joined()
        guard payload.count == offer.size, hash == offer.sha256 else {
            throw RNLink.Failure(published != nil ? "The update from GitHub is not the one that was offered. Check again." : "The update changed on your relay while it was being fetched. Check again.")
        }
        LinkJournal.note("sending \(offer.version) to the glasses")
        try await session.install(payload, crc32: offer.crc32, sha256: offer.sha256, progress: progress)
        LinkJournal.note("the glasses took \(offer.version) and are writing it")
    }

    private func live() throws -> GlassesSession {
        guard let session else { throw RNLink.Failure("The glasses are not connected.") }
        return session
    }

    /// The settings saved on the glasses themselves, as they last said them. Not kept on this phone
    /// and never sent at a connection: the glasses are where they are right (`OwnSettings`).
    private(set) var own = OwnSettingsShown()

    /// Ask the glasses for them. Glasses that do not answer twice have none, and are not asked
    /// again until they next connect.
    func readOwnSettings() async {
        guard let session, connected, own.has != false else { return }
        for _ in 0..<(own.has == nil ? 2 : 1) {
            let turn = own.turn
            guard let settings = try? await session.ownSettings() else { continue }
            if session === self.session { own.answered(settings, turn: turn) }
            return
        }
        if session === self.session, connected, own.has == nil { own.unknown() }
    }

    func changeOwnSetting(_ change: OwnSettings.Change) async throws {
        let session = try live()
        own.changing(change)
        let turn = own.turn
        do {
            let settings = try await session.ownSettings(change)
            if session === self.session { own.answered(settings, turn: turn) }
        } catch {
            own.failed(turn: turn)
            throw error
        }
    }

    /// The rules for alerts, kept on the glasses in the same way (`AlertRules`).
    private(set) var alerts = AlertRulesShown()

    func readAlertRules() async {
        guard let session, connected, alerts.has != false else { return }
        for _ in 0..<(alerts.has == nil ? 2 : 1) {
            let turn = alerts.turn
            guard let answer = try? await session.alertRules() else { continue }
            if session === self.session { alerts.answered(answer.rules, turn: turn) }
            return
        }
        if session === self.session, connected, alerts.has == nil { alerts.unknown() }
    }

    func changeAlertRules(_ rules: AlertRules) async throws {
        let session = try live()
        alerts.changing(rules)
        let turn = alerts.turn
        do {
            let answer = try await session.alertRules(rules)
            if session === self.session { alerts.answered(answer.rules, turn: turn) }
        } catch {
            alerts.failed(turn: turn)
            throw error
        }
    }

    /// How far up the wearer looks now, in degrees; nil when the glasses do not know.
    func headNow() async throws -> Double? {
        try await live().alertRules().head
    }

    private static func settings(from raw: Data) -> GlassesSettings {
        let bytes = [UInt8](raw)
        return GlassesSettings(captionsEnabled: bytes[10] != 0, translationEnabled: bytes[11] != 0, headUpAngle: Int(bytes[8]))
    }

    func readSettings() async throws -> GlassesSettings {
        Self.settings(from: try await live().readSettings())
    }

    /// How the picture sits in front of the eyes.
    struct Picture: Equatable, Sendable {
        /// 0 near (about 1.5 m), 1 middle (about 2.5 m), 2 far.
        var distance: Int
        /// 0 to 255; `auto` stands for automatic.
        var brightness: Int
        /// Automatic brightness is off: the level holds whatever the light. Nil when the firmware has no such setting; a level
        /// other than `auto` then holds until the display next wakes.
        var fixed: Bool?
        /// Where the picture sits on the panel, 0 to 60; nil when the firmware has no such setting.
        var row: Int?

        /// `BRIGHTNESS_AUTO` in the firmware: the level as it comes, which follows the light at once.
        static let auto = 210
        var follows: Bool { fixed.map { !$0 } ?? (brightness == Self.auto) }

        /// The switch: on begins from the level as it comes, off holds the one there is.
        mutating func follow(_ on: Bool) {
            if fixed != nil { fixed = !on }
            if on { brightness = Self.auto } else if brightness == Self.auto { brightness = Self.auto - 1 }
        }

        /// "Auto" as the glasses say it, or a percentage.
        var brightnessWords: String { brightness == Self.auto ? "Auto" : "\(Int((Double(brightness) / 255 * 100).rounded()))%" }
    }

    /// The saved settings are on these glasses, so what they now say is what the wearer chose.
    private var settingsPutBack = false
    /// Counts the changes the wearer made on the glasses.
    private(set) var changesOnGlasses = 0

    private func changedOnGlasses(_ raw: Data, by session: GlassesSession) {
        guard session === self.session, settingsPutBack else { return }
        keep(raw)
        changesOnGlasses += 1
    }

    /// io-local forgets its settings when it restarts, so Lens puts them back on the next connection.
    private func keep(_ settings: Data) {
        UserDefaults.standard.set(SavedSettings.kept(settings, over: UserDefaults.standard.data(forKey: Self.settingsKey)), forKey: Self.settingsKey)
    }

    private static func picture(from raw: Data) -> Picture {
        let bytes = [UInt8](raw)
        return Picture(distance: min(2, Int(bytes[3])), brightness: Int(bytes[4]), fixed: bytes.count > 13 ? bytes[13] != 0 : nil, row: bytes.count > 12 ? min(60, Int(bytes[12])) : nil)
    }

    func readPicture() async throws -> Picture {
        Self.picture(from: try await live().readSettings())
    }

    /// Change only what Lens shows; whatever else the glasses have set stays as it is.
    func write(_ settings: GlassesSettings, picture: Picture? = nil) async throws -> (GlassesSettings, Picture) {
        let session = try live()
        var raw = [UInt8](try await session.readSettings())
        raw[8] = UInt8(clamping: min(60, max(0, settings.headUpAngle)))
        raw[10] = settings.captionsEnabled ? 1 : 0
        raw[11] = settings.translationEnabled ? 1 : 0
        if let picture {
            raw[3] = UInt8(min(2, max(0, picture.distance)))
            raw[4] = UInt8(clamping: picture.brightness)
            if raw.count > 13, let fixed = picture.fixed { raw[13] = fixed ? 1 : 0 }
            if raw.count > 12, let row = picture.row { raw[12] = UInt8(min(60, max(0, row))) }
        }
        let back = try await session.writeSettings(Data(raw))
        keep(back)
        return (Self.settings(from: back), Self.picture(from: back))
    }
}
