import SwiftUI
import UIKit

@main
struct LensApp: App {
    @UIApplicationDelegateAdaptor(LensLaunch.self) private var launch
    @State private var trouble: Bool

    init() {
        Crumbs.begin()
        // Before anything asks whether to listen: a phone that was listening goes on as it was.
        ListeningConsent.settle()
        RelayAddress.sort()
        _trouble = State(initialValue: Crumbs.endedWhileOpening)
        Theme.install()
        LinkJournal.keep(at: Self.journal)
        Self.keepPrivate()
        LinkJournal.deliver { await Relay.current?.sendJournal($0) }
        // Before iOS hands over a Stop or Snooze pressed on an alarm, which can be what started Lens.
        AlarmNotices.shared.install()
        // iOS starts Lens again in the background when the glasses answer after it had to end
        // Lens. No screen comes up then, so what the first screen starts is started from here.
        // Not after an opening that went wrong: nothing is started then until it is asked for.
        if !Crumbs.endedWhileOpening {
            BluetoothCentral.restored = { Task { @MainActor in await LensApp.open() } }
            NotificationCenter.default.addObserver(forName: UIApplication.protectedDataDidBecomeAvailableNotification, object: nil, queue: .main) { _ in
                MainActor.assumeIsolated { LensApp.unlocked() }
            }
        } else {
            // Nobody else would tell the wearer that their glasses are not looked for.
            LostGlasses.shared.down()
        }
        // The central is made now so that iOS can hand back what it kept; only with the link
        // switched on, since making it is what asks for leave to use Bluetooth.
        if GlassesLink.shared.enabled { BluetoothCentral.shared.wake() }
        Crumbs.mark("set up")
    }

    private static let journal = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0].appendingPathComponent("link-journal.txt")

    /// The iPhone was unlocked. Started by iOS before the first unlock, Lens could read neither its settings nor its files:
    /// what waited for that starts now. At any later unlock all of it is running, and nothing happens.
    private static func unlocked() {
        LinkJournal.keep(at: journal)
        keepPrivate()
        guard GlassesLink.shared.enabled else { return }
        BluetoothCentral.shared.wake()
        guard opened else {
            Task { await open() }
            return
        }
        GlassesLink.shared.start()
        ProactiveCards.shared.follow()
    }

    /// What an older Lens left where iPhone backups take it is out of them from now on.
    private static func keepPrivate() {
        KeptFolder.keepAllOut()
        _ = try? DayTitles.shared.now()
    }

    private static var opened = false

    /// Everything Lens keeps running, started once: by the first screen, or without one when
    /// iOS started Lens for the glasses. Listening follows the same switch and the same pause
    /// as ever: nothing is listened to here that would not be with Lens opened by hand.
    static func open() async {
        guard !opened else { return }
        opened = true
        // The glasses first: in the background there may be time for little else, and reminders can
        // take twenty seconds when the relay does not answer.
        Crumbs.mark("first screen up; glasses link")
        RelayRoute.shared.start()
        GlassesLink.shared.start()
        Crumbs.mark("reminders")
        await RemindersBridge.shared.sync()
        Crumbs.mark("dashboard feed")
        DashboardFeed.shared.start()
        DayKeeper.shared.start()
        // A pause set before Lens was last closed still runs, and ends on time.
        _ = ListeningPause.shared
        // So do timers: the ones still running are counted on, the rest forgotten.
        _ = Timers.shared
        // The alarms' notifications are laid out again, in case iOS lost them.
        WakeAlarms.shared.open()
        // What wakes it, told to the desktop.
        WakePhrase.shared.start()
        // The morning briefing, the nudge and the card before a meeting.
        Ahead.shared.start()
        Crumbs.mark("microphone")
        await PhoneMicrophone.shared.hold()
        // Listening that was on stays on across a restart or an update of Lens.
        ProactiveCards.shared.follow()
        PhoneMeetings.shared.resume()
        MeetingRecorder.shared.keepListening()
        Crumbs.mark("opened")
        if UIApplication.shared.applicationState == .background { Crumbs.settled("opened in the background") }
    }

    /// A relay address was saved: what waited for one starts now, not at its next turn.
    static func relaySet() async {
        Task { await WakePhrase.shared.learnName() }
        MeetingRecorder.shared.keepListening()
        await VoiceBook.shared.load()
        await DashboardFeed.shared.send(force: true)
    }

    var body: some Scene {
        WindowGroup {
            if trouble {
                OpeningTroubleView { trouble = false }.preferredColorScheme(.dark)
            } else {
                app
            }
        }
    }

    private var app: some View {
            RootView()
                .tint(Theme.signal)
                .preferredColorScheme(.dark)
                .environment(MeetingRecorder.shared)
                .environment(DashboardFeed.shared)
                .environment(GlassesLink.shared)
                .task { await LensApp.open() }
    }
}

/// The five tabs, and a bar above them while a route is running.
struct RootView: View {
    enum Tab: Hashable { case record, drive, meetings, glasses, settings }

    /// The first tab shown. Launching with `-startTab drive` (or meetings, glasses, settings)
    /// opens there, which is how screenshots of each tab are taken in the simulator.
    @State private var tab: Tab = {
        switch UserDefaults.standard.string(forKey: "startTab") {
        case "drive": .drive
        case "meetings", "memory": .meetings
        case "glasses": .glasses
        case "settings": .settings
        default: .record
        }
    }()
    @State private var navigator = Navigator.shared
    @State private var askRelay = RelayAddress.shouldAsk()
    @State private var consent = ListeningAsk.shared
    @Environment(\.scenePhase) private var scene
    @AppStorage(RelayAddress.key) private var relayAddress = ""
    @AppStorage(BrainMode.key) private var brain = ""
    private var alone: Bool { brain == BrainMode.phone.rawValue }

    var body: some View {
        TabView(selection: $tab) {
            RecordView()
                .tabItem { Label("Record", systemImage: "record.circle") }
                .tag(Tab.record)
            NavigateView()
                .tabItem { Label("Drive", systemImage: "car") }
                .tag(Tab.drive)
            // Made afresh when the first relay address is saved, so that they load.
            MemoryView().id("\(relayAddress.isEmpty) \(alone)")
                .tabItem { Label("Memory", systemImage: "calendar") }
                .tag(Tab.meetings)
            GlassesView()
                .id("\(relayAddress.isEmpty) \(alone)")
                .tabItem { Label("Glasses", systemImage: "eyeglasses") }
                .tag(Tab.glasses)
            SettingsView()
                .tabItem { Label("Settings", systemImage: "gearshape") }
                .tag(Tab.settings)
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            // A route under way is in sight from every tab but its own.
            if navigator.running, tab != .drive { drivingBar }
        }
        .mirrorMark()
        .sheet(isPresented: $askRelay, onDismiss: {
            UserDefaults.standard.set(true, forKey: RelayAddress.askedKey)
            consent.atOpening()
        }) {
            FirstChoiceView().environment(\.foldSide, .whole)
        }
        // Before the first listening: what it does, and a yes to it.
        .sheet(isPresented: $consent.showing, onDismiss: { UserDefaults.standard.set(true, forKey: ListeningConsent.askedKey) }) {
            ListeningConsentView().environment(\.foldSide, .whole)
        }
        // A reply from the glasses that waited on this iPhone, tapped.
        .sheet(item: Binding(get: { ReplyCenter.shared.finishing }, set: { ReplyCenter.shared.finishing = $0 })) {
            FinishReplyView(reply: $0.reply)
                .environment(\.foldSide, .whole)
        }
        .onAppear { if !askRelay { consent.atOpening() } }
        .firstQuestions(waiting: askRelay || consent.showing)
        .onChange(of: WakeAlarms.shared.showPage, initial: true) { _, show in if show { tab = .glasses } }
        // Started by iOS before the phone was first unlocked, Lens could not read its settings.
        .onChange(of: scene) { _, now in
            guard now == .active else { return }
            ProactiveCards.shared.follow()
            RelayRoute.shared.front()
        }
        .onOpenURL { link in
            // An app file from Files or the share sheet: taken in, and its page shown.
            if link.isFileURL, link.pathExtension.lowercased() == "iodash" {
                DashboardLibrary.shared.open(link)
                tab = .glasses
                return
            }
            if link.isFileURL {
                HostedApps.shared.open(link)
                HostedApps.shared.showPage = true
                tab = .glasses
                return
            }
            // A compass calibration to put back: only after a yes (`FirstQuestions`).
            if let compass = CompassLink(link) {
                FirstQuestions.shared.askCompass(compass)
                return
            }
            // Words shared to Lens to be read aloud: a new script, for the owner to save.
            if let script = SharedScript(link: link) {
                Teleprompter.shared.take(script)
                tab = .glasses
                return
            }
            // A place shared to Lens: show the Drive tab, where what happens next is said.
            guard let place = SharedPlace(link: link) else { return }
            tab = .drive
            Task { await Navigator.shared.start(place) }
        }
    }

    private var drivingBar: some View {
        HStack(spacing: 12) {
            Button {
                tab = .drive
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: "location.north.line.fill").foregroundStyle(Theme.signal)
                    VStack(alignment: .leading, spacing: 0) {
                        Text("\(Travel.shared.mode.label) to \(navigator.destination)").font(.subheadline.weight(.semibold)).lineLimit(1)
                        if !navigator.toTurn.isEmpty {
                            Text("\(navigator.toTurn), \(navigator.instruction)").font(Theme.readout(.caption)).lineLimit(1)
                        }
                    }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityHint("Shows the route")
            Button("End") { navigator.stop() }
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(Theme.alarm)
                .padding(.horizontal, 14)
                .frame(minHeight: 44)
        }
        .foregroundStyle(.white)
        .padding(.leading, 16)
        .padding(.trailing, 6)
        .padding(.vertical, 4)
        .background(Theme.deep.opacity(0.92), in: Capsule())
        .overlay(Capsule().strokeBorder(Theme.signal.opacity(0.35)))
        .padding(.horizontal, 12)
        .padding(.bottom, 6)
    }
}
