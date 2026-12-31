import SwiftUI

/// The switches for what an app may be told of the wearer's surroundings. Each says what the app gets and where that can go.
struct HostedSenseRows: View {
    let app: HostedApps.App

    var body: some View {
        ForEach(app.package.senses, id: \.self) { sense in
            Toggle(isOn: Binding(get: { app.allowed.senses.contains(sense.rawValue) }, set: { HostedApps.shared.allowSense(app.id, sense, $0) })) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(app.package.switchTitle(sense))
                    Text(app.package.switchWords(sense, app.allowed, app.settings)).font(.footnote).foregroundStyle(Theme.dim)
                }
            }
        }
    }
}
