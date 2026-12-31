import SwiftUI

/// Choose which apps' notifications the glasses show.
struct NotificationsView: View {
    @State private var link = GlassesLink.shared
    @State private var choice = GlassesLink.shared.notifications

    var body: some View {
        Form {
            Section {
                Toggle("Show phone notifications", isOn: $choice.on)
            } footer: {
                Text("The first time, your iPhone asks to pair with the glasses, then to let them show your notifications. Allow both. They come straight from the phone to the glasses.")
            }

            if choice.on {
                Section("Apps") {
                    ForEach(NotifyApps.known) { app in
                        Toggle(app.name, isOn: Binding(
                            get: { choice.apps.contains(app.id) },
                            set: { on in
                                if on { choice.apps.insert(app.id) } else { choice.apps.remove(app.id) }
                            }
                        ))
                    }
                    Toggle("All other apps", isOn: $choice.others)
                }

                Section {
                    NavigationLink("Answer messages") { RepliesView() }
                }

                AlertRulesSection()

                Section {
                    EmptyView()
                } footer: {
                    Text("Nothing showing? In Settings > Bluetooth, tap the (i) next to io-local (iOrange before the firmware was renamed) and turn on Share System Notifications. If neither name is listed there, turn the switch above off and on again while the glasses are connected.")
                }
            }
        }
        .onBackdrop()
        .navigationTitle("Notifications")
        .task(id: link.connected) { await link.readAlertRules() }
        .onChange(of: choice) { _, new in link.notifications = new }
    }
}
