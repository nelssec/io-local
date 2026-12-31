import SwiftUI

/// The apps that Lens runs for the glasses: put one in, see where it came from, say what it may
/// reach, take it out.
struct HostedAppsView: View {
    @State private var store = HostedApps.shared
    @State private var feed = DashboardFeed.shared
    @State private var choosing = false
    @State private var desktop: [HostedApps.OnDesktop]?
    @State private var desktopSays: String?
    @State private var asking = false
    @State private var filling: HostedApps.App?

    var body: some View {
        Form {
            if let message = store.message {
                Section { Text(message) }
            }
            if !HostedSandbox.canStopRunaways {
                Section { Text("This iOS gives Lens no way to stop an app that hangs, so apps are not run.").foregroundStyle(Theme.alarm) }
            }

            Section {
                Button("Choose a file on this phone", systemImage: "folder") { choosing = true }
                Button("Look on my computer", systemImage: "desktopcomputer") { Task { await look() } }.disabled(asking)
                if let desktopSays { Text(desktopSays).font(.footnote).foregroundStyle(Theme.dim) }
                ForEach(desktop ?? [], id: \.name) { app in
                    Button("Add \(app.name)", systemImage: "plus") { Task { await store.fetch(app) } }
                }
            } header: { Text("Add an app") } footer: {
                Text("An app is an .rpk file. Its script runs here in Lens, and the glasses only draw what it sends. It has no network unless you allow an address below. It gets your position, the way you face or words said near you only if you switch that on below. It can never get sound, contacts or photos, and Lens never uses this iPhone's microphone. Hosts in China and hosts of RayNeo or TCL are always refused.")
            }

            ForEach(store.apps) { app in section(app) }
        }
        .onBackdrop()
        .navigationTitle("Apps")
        .fileImporter(isPresented: $choosing, allowedContentTypes: [HostedApps.fileType, .zip]) { result in
            switch result {
            case .success(let url): store.open(url)
            case .failure(let error): store.message = error.localizedDescription
            }
        }
        .sheet(item: $filling) { HostedSetupView(app: $0) }
        .asksForCertificate(store, when: filling == nil)
        .onDisappear { store.message = nil }
    }

    @ViewBuilder
    private func section(_ app: HostedApps.App) -> some View {
        let package = app.package
        Section {
            LabeledContent(package.name, value: status(app.id))
            LabeledContent("Version", value: package.version)
            VStack(alignment: .leading, spacing: 2) {
                Text(package.signer.words)
                Text(package.id).font(.footnote).foregroundStyle(Theme.dim)
            }
            if let trouble = store.trouble[app.id] { Text(trouble).font(.footnote).foregroundStyle(Theme.alarm) }
            if !package.fields.isEmpty {
                Button("Set up", systemImage: "slider.horizontal.3") { filling = app }
                if !app.settings.missing.isEmpty {
                    Text("Still to fill in: \(app.settings.missing.joined(separator: ", "))").font(.footnote).foregroundStyle(Theme.alarm)
                }
            }
            if package.wantsCalendar {
                Toggle("See my next calendar entries", isOn: Binding(get: { app.allowed.calendar }, set: { store.allowCalendar(app.id, $0) }))
                if app.allowed.calendar, !feed.calendarEnabled {
                    Text("The calendar is off in Lens's Settings, so the app gets no entries.").font(.footnote).foregroundStyle(Theme.dim)
                }
            }
            if package.wantsNotice {
                Toggle("Show a notice when it is closed", isOn: Binding(get: { app.allowed.notices }, set: { store.allowNotices(app.id, $0) }))
                if let notice = store.notices.waiting(app.id) {
                    LabeledContent(notice.at.map { "Waiting until \($0.formatted(date: .abbreviated, time: .shortened))" } ?? "Waiting for your glasses to come back", value: notice.text)
                    Button("Take the notice back") { store.notices.cancel(app.id) }
                } else {
                    Text("It can leave one short notice, for a time or for when your glasses connect again. The app does not run for it. All apps together show \(HostedNotices.anHour) an hour at most.").font(.footnote).foregroundStyle(Theme.dim)
                }
            }
            HostedSenseRows(app: app)
            ForEach(package.hosts, id: \.self) { host in
                Toggle("Reach \(host)", isOn: Binding(get: { app.allowed.hosts.contains(host) }, set: { store.allow(app.id, host: host, $0) }))
            }
            if package.named(app.settings).contains(where: { app.allowed.home[$0.origin] == nil }) {
                Text("The app cannot reach an address until you switch it on here.").font(.footnote).foregroundStyle(.orange)
            }
            ForEach(package.named(app.settings).sorted { $0.origin < $1.origin }, id: \.self) { home in
                Toggle(isOn: Binding(get: { app.allowed.home[home.origin] != nil }, set: { store.allowHome(app.id, home, $0) })) {
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Talk to \(home.origin)\(home.overTailscale ? " over Tailscale" : "")")
                        Text(home.overTailscale ? "This app can talk to this device over your Tailscale, wherever you are. It works only while Tailscale is on on this iPhone." : "This app can talk to this device on your home network.\(home.secure ? "" : " Nothing sent there is encrypted.")").font(.footnote).foregroundStyle(Theme.dim)
                        if let says = store.homeSays[app.id + " " + home.origin] { Text(says).font(.footnote).foregroundStyle(Theme.dim) }
                    }
                }
            }
            if app.settings.holdsSecret, !package.hosts.isEmpty || !package.named(app.settings).isEmpty {
                Text("It holds a secret you typed, and can send it to any address you switch on here.").font(.footnote).foregroundStyle(Theme.dim)
            }
            if !package.homeRefused.isEmpty {
                Text(verbatim: "It names \(package.homeRefused.joined(separator: ", ")). \(HostedPackage.homeWords)").font(.footnote).foregroundStyle(Theme.alarm)
            }
            let refused = package.refusedHosts.filter { !package.homeRefused.contains($0) }
            if !refused.isEmpty {
                Text("It asks for \(refused.joined(separator: ", ")), which Lens always refuses.").font(.footnote).foregroundStyle(Theme.dim)
            }
            if !package.notOffered.isEmpty {
                Text("It asks for \(package.notOffered.joined(separator: ", ")), which Lens does not give to apps.").font(.footnote).foregroundStyle(Theme.dim)
            }
            if let printed = store.printed[app.id], !printed.isEmpty {
                DisclosureGroup("What it printed") {
                    Text(printed.joined(separator: "\n")).font(Theme.readout(.caption)).textSelection(.enabled)
                    Text("Not in Lens's log, because the app holds a secret or may get your position, heading or words.").font(.footnote).foregroundStyle(Theme.dim)
                }
            }
            SavedRow(id: app.id, running: status(app.id))
            Button("Remove \(package.name)", role: .destructive) { store.remove(app.id) }
        }
    }

    private func status(_ id: String) -> String {
        switch store.state {
        case .running(id): "On the glasses"
        case .waiting(id): "Paused"
        default: ""
        }
    }

    private func look() async {
        asking = true
        desktopSays = nil
        defer { asking = false }
        do {
            desktop = try await store.onDesktop()
            desktopSays = desktop?.isEmpty == true ? "Your computer has none. They go into build/hosted there." : nil
        } catch { (desktop, desktopSays) = (nil, RelayCall.problem(error)) }
    }
}

extension View {
    /// A device made its certificate itself: the owner looks at its fingerprint once.
    func asksForCertificate(_ store: HostedApps, when: Bool = true) -> some View {
        alert("A certificate this phone does not know", isPresented: Binding(get: { when && store.question != nil }, set: { if !$0 { store.question = nil } }), presenting: store.question) { question in
            Button("Accept only this one") { store.agree(question) }
            Button("Cancel", role: .cancel) {}
        } message: { question in
            Text("\(question.home.origin) made its certificate itself. If you can, compare this SHA-256 fingerprint with the one on the device:\n\n\(question.fingerprint.uppercased())")
        }
    }
}

/// What an app has saved for itself, and a way to clear it.
private struct SavedRow: View {
    let id: String
    /// Looked at again when the app starts or stops.
    let running: String
    @State private var bytes = 0

    var body: some View {
        LabeledContent("Saved by the app", value: bytes == 0 ? "Nothing" : ByteCountFormatter.string(fromByteCount: Int64(bytes), countStyle: .memory))
            .task(id: running) { bytes = HostedApps.shared.saved(id) }
        if bytes > 0 {
            Button("Clear saved data", role: .destructive) {
                HostedApps.shared.clearSaved(id)
                bytes = HostedApps.shared.saved(id)
            }
        }
    }
}
