import SwiftUI

/// The settings that are saved on the glasses and can be changed there too. Not shown for glasses
/// whose firmware does not have them.
struct OwnSettingsSection: View {
    @Environment(GlassesLink.self) private var link
    @Environment(\.scenePhase) private var scene
    /// Says why a change did not reach the glasses.
    let problem: (String?) -> Void

    var body: some View {
        Group {
            if link.own.offered(connected: link.connected) {
                GroupName("On the glasses")
                Panel {
                    if let own = link.own.values {
                        controls(own).disabled(!link.own.usable(connected: link.connected))
                    } else {
                        Text("Connect the glasses to see and change these.").foregroundStyle(Theme.dim)
                    }
                }
                Text("Look Around shows a page on either side of the dashboard when you turn your head.")
                    .font(.footnote).foregroundStyle(Theme.dim).padding(.horizontal, 6)
            }
        }
        // The glasses take a few seconds to check the memory: look again until they have.
        .task(id: waits) {
            while waits, !Task.isCancelled {
                try? await Task.sleep(for: .seconds(10))
                if !Task.isCancelled { await link.readOwnSettings() }
            }
        }
        // Back from another app, or from the glasses' own Settings.
        .onChange(of: scene) { _, now in
            if now == .active { Task { await link.readOwnSettings() } }
        }
    }

    private var waits: Bool {
        link.own.usable(connected: link.connected) && link.own.values?.memory == .notNow
    }

    @ViewBuilder
    private func controls(_ own: OwnSettings) -> some View {
        Toggle("Look Around", isOn: Binding(get: { own.lookAround }, set: { change(.lookAround($0)) }))
        Rule()
        VStack(alignment: .leading, spacing: 10) {
            Text("Motion")
            Picker("Motion", selection: Binding(get: { own.fullMotion }, set: { change(.fullMotion($0)) })) {
                Text("Full").tag(true)
                Text("Reduced").tag(false)
            }
            .pickerStyle(.segmented)
        }
        Rule()
        VStack(alignment: .leading, spacing: 10) {
            Text("Crown")
            Picker("Crown", selection: Binding(get: { own.crown }, set: { change(.crown($0)) })) {
                Text("Light").tag(0)
                Text("Medium").tag(1)
                Text("Firm").tag(2)
            }
            .pickerStyle(.segmented)
        }
        Rule()
        Toggle("Hold to open", isOn: Binding(get: { own.holdToOpen }, set: { change(.holdToOpen($0)) }))
        Rule()
        Toggle("Extra memory", isOn: Binding(get: { own.extraMemory }, set: { change(.extraMemory($0)) }))
        if let words = own.memoryWords {
            Text(words).font(.footnote).foregroundStyle(Theme.dim).padding(.top, 8)
        }
        Text("Keeps 64 MB of extra memory ready. No app uses it yet. It costs about 2 mA, roughly a tenth of the battery in a day. You do not have to restart the glasses when you change this.")
            .font(.footnote).foregroundStyle(Theme.dim).padding(.top, 4)
        if let eyes = own.eyes {
            Rule()
            eye("Left eye", eyes, \.left, less: "up", more: "down")
            eye("Right eye", eyes, \.right, less: "up", more: "down")
            eye("Side to side", eyes, \.closer, less: "apart", more: "closer")
            if eyes != .init() {
                Button("Back to how it comes") { change(.eyes(.init())) }.padding(.top, 8)
            }
            Text("For when you see two pictures, or one eye's is cut off. It is easier on the glasses: Settings, Eye fit, shows a cross to line up.")
                .font(.footnote).foregroundStyle(Theme.dim).padding(.top, 4)
        }
    }

    private func eye(_ title: String, _ eyes: OwnSettings.Eyes, _ which: WritableKeyPath<OwnSettings.Eyes, Int>, less: String, more: String) -> some View {
        let said = OwnSettings.Eyes.words(eyes[keyPath: which], less: less, more: more)
        return Stepper(value: Binding(get: { eyes[keyPath: which] }, set: {
            var changed = eyes
            changed[keyPath: which] = $0
            change(.eyes(changed))
        }), in: -OwnSettings.Eyes.most...OwnSettings.Eyes.most) {
            HStack {
                Text(title)
                Spacer()
                Text(said).font(Theme.readout(.body)).foregroundStyle(Theme.signal)
            }
        }
        .accessibilityValue(said)
    }

    private func change(_ change: OwnSettings.Change) {
        problem(nil)
        Task {
            do {
                try await link.changeOwnSetting(change)
            } catch {
                problem(error.localizedDescription)
            }
        }
    }
}
