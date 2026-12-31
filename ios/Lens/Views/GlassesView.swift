import SwiftUI
import WeatherKit

/// The glasses, day to day: whether they are connected, what reaches them, and how the picture
/// sits. Installing firmware and backing them up are under Maintenance.
struct GlassesView: View {
    @Environment(GlassesLink.self) private var link
    @State private var settings = GlassesSettings()
    @State private var picture: GlassesLink.Picture?
    @State private var settingsState: GlassesSettingsState?
    @State private var problem: String?
    @State private var saving = false
    /// Something changed while the last change was still being sent.
    @State private var again = false

    @Environment(DashboardFeed.self) private var feed
    @State private var spoken = PhoneMicrophone.spokenLanguage
    @State private var sayIt = TranslateSaid.wanted

    /// The pages reached from here. They are named so the one that is open stays open, with
    /// whatever it is in the middle of, when the phone is folded or unfolded.
    enum Page: Hashable { case notifications, alarms, todos, apps, teleprompter, dashboards, mirror, maintenance }
    @State private var path: [Page] = []
    @State private var hosted = HostedApps.shared
    @State private var dashboards = DashboardLibrary.shared
    @State private var prompter = Teleprompter.shared
    @State private var alarms = WakeAlarms.shared
    @State private var todos = TodoBoard.shared

    var body: some View {
        FoldSplit {
            // Open: how the glasses are, and the pages to choose from, on the near side of the fold.
            NavigationStack {
                Screen {
                    glance
                    Panel {
                        pick(nil, symbol: "slider.horizontal.3", title: "Controls", detail: "The picture, translation and the microphone")
                        Rule()
                        pick(.notifications, symbol: "bell.badge", title: "Phone notifications", detail: link.notifications.on ? "On" : "Off")
                        Rule()
                        pick(.alarms, symbol: "alarm", title: "Alarms", detail: alarms.line)
                        Rule()
                        pick(.todos, symbol: "checklist", title: "To-dos", detail: todosLine)
                        Rule()
                        pick(.apps, symbol: "square.grid.2x2", title: "Apps", detail: appsLine)
                        Rule()
                        pick(.teleprompter, symbol: "text.aligncenter", title: "Teleprompter", detail: prompter.line)
                        Rule()
                        pick(.dashboards, symbol: "rectangle.3.group", title: "Dashboards", detail: dashboards.line)
                        Rule()
                        pick(.mirror, symbol: "rectangle.on.rectangle", title: "Mirror", detail: GlassesMirror.shared.on ? "On" : "Off")
                        Rule()
                        pick(.maintenance, symbol: "wrench.and.screwdriver", title: "Maintenance", detail: "Firmware, backup and battery")
                    }
                }
                .navigationTitle("Glasses")
                .refreshable { await Task { await load() }.value }
            }
        } main: { open in
            NavigationStack(path: $path) {
                Screen {
                    if !open { glance }

                    Panel {
                        if !open {
                            NavigationLink(value: Page.notifications) {
                                RowLabel(symbol: "bell.badge", title: "Phone notifications",
                                         detail: link.notifications.on ? "On" : "Off")
                            }
                            .buttonStyle(.plain)
                            Rule()
                            NavigationLink(value: Page.alarms) {
                                RowLabel(symbol: "alarm", title: "Alarms", detail: alarms.line)
                            }
                            .buttonStyle(.plain)
                            Rule()
                            NavigationLink(value: Page.todos) {
                                RowLabel(symbol: "checklist", title: "To-dos", detail: todosLine)
                            }
                            .buttonStyle(.plain)
                            Rule()
                            NavigationLink(value: Page.apps) {
                                RowLabel(symbol: "square.grid.2x2", title: "Apps", detail: appsLine)
                            }
                            .buttonStyle(.plain)
                            Rule()
                            NavigationLink(value: Page.teleprompter) {
                                RowLabel(symbol: "text.aligncenter", title: "Teleprompter", detail: prompter.line)
                            }
                            .buttonStyle(.plain)
                            Rule()
                            NavigationLink(value: Page.dashboards) {
                                RowLabel(symbol: "rectangle.3.group", title: "Dashboards", detail: dashboards.line)
                            }
                            .buttonStyle(.plain)
                            Rule()
                            NavigationLink(value: Page.mirror) {
                                RowLabel(symbol: "rectangle.on.rectangle", title: "Mirror", detail: GlassesMirror.shared.on ? "On" : "Off")
                            }
                            .buttonStyle(.plain)
                            Rule()
                        }
                        Toggle(isOn: Binding(get: { link.confirmBeforeSending }, set: { link.confirmBeforeSending = $0 })) {
                            RowLabel(symbol: "hand.tap", title: "Press to send what I say",
                                     detail: link.confirmBeforeSending ? "It waits on the glasses until you press" : "Sent after three seconds; turn the crown to cancel",
                                     leads: false)
                        }
                    }

                    controls

                    if !open {
                        NavigationLink(value: Page.maintenance) {
                            Panel { RowLabel(symbol: "wrench.and.screwdriver", title: "Maintenance", detail: "Firmware, backup and battery") }
                        }
                        .buttonStyle(.plain)
                        .padding(.top, 10)
                    }
                }
                .navigationTitle(open ? "Controls" : "Glasses")
                .navigationDestination(for: Page.self) { page in
                    Group {
                        switch page {
                        case .notifications: NotificationsView()
                        case .alarms: AlarmsView()
                        case .todos: TodosView()
                        case .apps: HostedAppsView()
                        case .teleprompter: TeleprompterView()
                        case .dashboards: DashboardCreatorView()
                        case .mirror: MirrorView()
                        case .maintenance: MaintenanceView()
                        }
                    }
                    // Open, the page is chosen across the fold, so there is nothing to go back to.
                    .navigationBarBackButtonHidden(open)
                }
                .task { await load() }
                // A file opened from outside Lens leads here.
                .onChange(of: hosted.showPage, initial: true) { _, show in
                    guard show else { return }
                    hosted.showPage = false
                    path = [.apps]
                }
                .onChange(of: prompter.showPage, initial: true) { _, show in
                    guard show else { return }
                    prompter.showPage = false
                    path = [.teleprompter]
                }
                // An alarm's notification was tapped.
                .onChange(of: alarms.showPage, initial: true) { _, show in
                    guard show else { return }
                    alarms.showPage = false
                    path = [.alarms]
                }
                .onChange(of: dashboards.showPage, initial: true) { _, show in
                    guard show else { return }
                    dashboards.showPage = false
                    path = [.dashboards]
                }
                .onChange(of: link.connected) { _, _ in Task { await load() } }
                .onChange(of: link.changesOnGlasses) { _, _ in Task { await load() } }
                .refreshable { await Task { await load() }.value }
            }
        }
    }

    /// What Lens knows already; nothing is asked for this line.
    private var todosLine: String {
        guard let count = todos.count else { return DayKeeper.shared.remindersOn ? "From Apple Reminders" : "What you have to do" }
        return count == 0 ? "Nothing to do" : "\(count) to do"
    }

    private var appsLine: String {
        hosted.apps.isEmpty ? "Run your own on the glasses" : hosted.apps.map(\.package.name).joined(separator: ", ")
    }

    /// One of the pages, picked from the near side of an open phone.
    private func pick(_ page: Page?, symbol: String, title: String, detail: String) -> some View {
        let chosen = path.first == page
        return Button {
            path = page.map { [$0] } ?? []
        } label: {
            RowLabel(symbol: symbol, title: title, detail: detail, leads: !chosen)
                .overlay(alignment: .trailing) {
                    if chosen {
                        Image(systemName: "checkmark").font(.footnote.weight(.bold)).foregroundStyle(Theme.signal)
                            .accessibilityHidden(true)
                    }
                }
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }

    /// The glasses at a glance: what they show now, whether they are connected and their battery.
    @ViewBuilder
    private var glance: some View {
        if let problem {
            Panel { ProblemBanner(text: problem) { Task { await load() } } }
        }

        LensDisplay(live: link.connected, weather: weather, next: next, foot: foot)
        if !weather.isEmpty { WeatherCredit() }

        Panel {
            HStack(spacing: 12) {
                Circle().fill(link.connected ? Theme.signal : Theme.dim).frame(width: 9, height: 9)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 2) {
                    Text(state.0).font(Theme.heading)
                    if !state.1.isEmpty { Text(state.1).font(.footnote).foregroundStyle(Theme.dim) }
                }
                Spacer(minLength: 8)
                if link.connected, let battery = link.battery {
                    Label("\(battery)%", systemImage: battery <= 20 ? "battery.25" : "battery.75")
                        .font(Theme.readout(.subheadline))
                        .foregroundStyle(battery <= 20 ? Theme.alarm : Theme.signal)
                        .accessibilityLabel("Battery \(battery) percent")
                }
            }
            .accessibilityElement(children: .combine)
            Rule()
            Toggle("Connect from this phone", isOn: Binding(get: { link.enabled }, set: { link.enabled = $0 }))
            if !link.enabled {
                Text("Off: your computer keeps the connection, and Lens changes settings through it.")
                    .font(.footnote).foregroundStyle(Theme.dim).padding(.top, 8)
            }
        }
    }

    /// What the glasses do with speech and how the picture sits.
    @ViewBuilder
    private var controls: some View {
        Panel {
            // Beside its name where there is room; under it in a narrow pane or at a large text size.
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 14) {
                    translateName
                    Spacer(minLength: 8)
                    translatePicker
                }
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 14) { translateName }
                    translatePicker.padding(.leading, 28)
                }
            }
            .onChange(of: spoken) { _, now in PhoneMicrophone.spokenLanguage = now }
            Text(BrainMode.isPhone ? "Any language learns the other person's language from what they say, or say \"in German\" to name it, and what you then say in English comes back in it. It tells apart only the languages whose speech you got from Apple, in Settings, This phone, and shows nothing until a sentence is finished. Picked by name, a language is quicker. It applies the next time you start Translate on the glasses." : "Any language works the pair out by itself: it learns the other person's language from what they say, or say \"in German\" to name it, and what you then say in English comes back in it. Choose a language only to always translate that one. It applies the next time you start Translate on the glasses.")
                .font(.footnote).foregroundStyle(Theme.dim).padding(.top, 8)
            Toggle("Show how to say it", isOn: $sayIt)
                .onChange(of: sayIt) { _, now in TranslateSaid.wanted = now }
                .padding(.top, 8)
            Text("What you say in English comes back in the other language with a line to read aloud, such as \"GOO-ten MOR-gen\". A language the glasses cannot draw, such as Hindi, Marathi or Russian, always comes that way; as written it is shown here.")
                .font(.footnote).foregroundStyle(Theme.dim).padding(.top, 4)
            TranslateSaidView()
        }

        GroupName("Display")
        Panel {
            if link.enabled && !link.connected {
                Text("Connect the glasses to change how the picture sits.").foregroundStyle(Theme.dim)
            } else {
                display
            }
        }
        if link.connected {
            Text("Changes reach the glasses as you make them. A brightness you set stays for five seconds and then moves with the light around it, darker in the dark. Turn automatic brightness off to hold one level. On the glasses it is in Settings.")
                .font(.footnote).foregroundStyle(Theme.dim).padding(.horizontal, 6)
        }

        OwnSettingsSection { problem = $0 }
    }

    @ViewBuilder
    private var translateName: some View {
        Image(systemName: "translate").font(.body.weight(.medium)).foregroundStyle(Theme.signal).frame(width: 26)
            .accessibilityHidden(true)
        Text("Always translate").fixedSize()
    }

    private var translatePicker: some View {
        Picker("Always translate", selection: $spoken) {
            Text("Any language, both ways").tag("auto")
            Text("English (captions)").tag("en")
            Text("German").tag("de")
            Text("German and English, both ways").tag("de-en")
            Text("Hindi").tag("hi")
            Text("Hindi and English, both ways").tag("hi-en")
            Text("Marathi").tag("mr")
            Text("Marathi and English, both ways").tag("mr-en")
            Text("French").tag("fr")
            Text("Spanish").tag("es")
            Text("Spanish and English, both ways").tag("es-en")
            Text("Italian").tag("it")
        }
        .labelsHidden()
        .fixedSize()
    }

    /// Connected or not, in a few words, and why not.
    private var state: (String, String) {
        switch link.state {
        case .connected: ("Connected", link.firmware.map { "Firmware \($0)" } ?? "")
        case .searching: ("Looking for the glasses", "Keep them nearby and awake.")
        case .waiting(let reason): ("Not connected", reason)
        case .off: ("Not connected", "This phone is not asked to connect.")
        }
    }

    private var weather: String {
        guard let now = feed.shown?.weather else { return "" }
        return "\(now.temperature)\u{b0} \(now.condition)"
    }

    private var next: String {
        let coming = (feed.shown?.events ?? []).first { !$0.allDay && (ISO8601DateFormatter.relay.date(from: $0.start) ?? .distantPast) > Date() }
        guard let coming, let at = ISO8601DateFormatter.relay.date(from: coming.start) else { return "Nothing next on the calendar" }
        return "\(at.formatted(date: .omitted, time: .shortened))  \(coming.title)"
    }

    private var foot: String {
        link.connected ? "On the glasses now" : "Shown when the glasses connect"
    }

    @ViewBuilder
    private var display: some View {
        if let current = picture {
            Toggle("Automatic brightness", isOn: Binding(
                get: { current.follows },
                set: { picture?.follow($0); apply() }
            ))
            Rule()
            NamedSlider(
                title: "Brightness",
                value: Binding(get: { Double(current.brightness) }, set: {
                    let level = Int($0.rounded())
                    picture?.brightness = level == GlassesLink.Picture.auto ? level + 1 : level
                }),
                range: 10...255, shown: current.brightnessWords,
                low: "sun.min", high: "sun.max", done: apply
            )
            Rule()
            if let row = current.row {
                NamedSlider(
                    title: "Screen height",
                    value: Binding(get: { Double(60 - row) }, set: { picture?.row = 60 - Int($0.rounded()) }),
                    range: 0...60, step: 2, shown: row > 40 ? "Low" : (row < 20 ? "High" : "Middle"),
                    low: "arrow.down.to.line", high: "arrow.up.to.line", done: apply
                )
                Rule()
            }
            VStack(alignment: .leading, spacing: 10) {
                Text("Picture distance")
                Picker("Picture distance", selection: Binding(
                    get: { current.distance },
                    set: { picture?.distance = $0; apply() }
                )) {
                    Text("Near").tag(0)
                    Text("Middle").tag(1)
                    Text("Far").tag(2)
                }
                .pickerStyle(.segmented)
            }
            Rule()
        }
        NamedSlider(
            title: "Look up to wake",
            value: Binding(get: { Double(settings.headUpAngle) }, set: { settings.headUpAngle = Int($0.rounded()) }),
            range: 0...60, shown: "\(settings.headUpAngle)\u{b0}",
            low: "arrow.down.right", high: "arrow.up.right", done: apply
        )
        LookSection(angle: $settings.headUpAngle, apply: apply) { problem = $0 }
        if !link.enabled {
            // Through the desktop nothing is sent until asked.
            Button {
                Task { await save() }
            } label: {
                if saving { ProgressView().tint(.black).accessibilityLabel("Saving") } else { Text("Save") }
            }
            .buttonStyle(SignalButton())
            .disabled(saving || settingsState == nil)
            .padding(.top, 18)
            Text("Your computer passes these on the next time it reaches the glasses.")
                .font(.footnote).foregroundStyle(Theme.dim).padding(.top, 10)
        }
    }

    /// With the phone connected a change is sent as soon as it is made.
    private func apply() {
        guard link.connected else { return }
        Task { await save() }
    }

    private func load() async {
        problem = nil
        if link.enabled {
            // The phone has the glasses' one Bluetooth connection, so the desktop is not asked to use it.
            if link.connected, let current = try? await link.readSettings() { settings = current }
            picture = link.connected ? try? await link.readPicture() : nil
            await link.readOwnSettings()
            await link.readAlertRules()
            return
        }
        guard let relay = Relay.current else {
            problem = RelayError.badURL.localizedDescription
            return
        }
        do {
            let state = try await relay.glassesSettings()
            settings = state.settings
            settingsState = state
        } catch {
            problem = RelayCall.problem(error)
        }
    }

    private func save() async {
        guard !saving else {
            again = true
            return
        }
        saving = true
        defer {
            saving = false
            if again {
                again = false
                Task { await save() }
            }
        }
        problem = nil
        do {
            if link.enabled {
                let saved = try await link.write(settings, picture: picture)
                settings = saved.0
                picture = saved.1
                return
            }
            guard let relay = Relay.current else { throw RelayError.badURL }
            let state = try await relay.updateGlassesSettings(settings)
            settings = state.settings
            settingsState = state
        } catch {
            problem = RelayCall.problem(error)
        }
    }
}

/// The Apple Weather mark and the link to its sources, which Apple asks for wherever its weather
/// is shown. The glasses cannot show a mark or a link, so this stands for their dashboard too.
struct WeatherCredit: View {
    @Environment(\.colorScheme) private var scheme
    @State private var credit: WeatherAttribution?

    var body: some View {
        HStack(spacing: 14) {
            if let credit {
                AsyncImage(url: scheme == .dark ? credit.combinedMarkDarkURL : credit.combinedMarkLightURL) { image in
                    image.resizable().scaledToFit()
                } placeholder: {
                    Text(credit.serviceName).font(.footnote)
                }
                .frame(height: 14)
                .accessibilityLabel(credit.serviceName)
                Link("Other data sources", destination: credit.legalPageURL)
                    .font(.footnote).underline()
                    .frame(minHeight: 44)
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 6)
        .task {
            // With no network the first time, again until it is there.
            while credit == nil, !Task.isCancelled {
                credit = try? await WeatherService.shared.attribution
                if credit == nil { try? await Task.sleep(for: .seconds(30)) }
            }
        }
    }
}
