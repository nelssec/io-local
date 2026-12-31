import SwiftUI

/// When alerts show on the glasses: how long, when they are kept back, and what comes through.
/// Not there for glasses whose firmware does not have it.
struct AlertRulesSection: View {
    @Environment(GlassesLink.self) private var link
    @State private var problem: String?

    var body: some View {
        if let rules = link.alerts.rules {
            controls(rules).disabled(!link.connected || link.alerts.has != true)
        }
    }

    @ViewBuilder
    private func controls(_ rules: AlertRules) -> some View {
        Section {
            Picker("Show an alert for", selection: binding(rules, \.showSeconds)) {
                ForEach([5, 7, 10], id: \.self) { Text("\($0) seconds").tag($0) }
            }
        } footer: {
            VStack(alignment: .leading, spacing: 6) {
                if let problem { Text(problem).foregroundStyle(Theme.dim) }
                Text("The glasses keep the last 20 alerts until they are switched off: turn the crown on the dashboard and open Notifications. An alert you clear on the iPhone goes there too.")
                Text("An opened alert has the buttons the iPhone gives it, such as Clear, or Answer and Decline for a call. A message can also be answered with a ready reply.")
            }
        }
        Section {
            ForEach(AlertRules.Occasion.allCases, id: \.self) { occasion in
                Toggle(occasion.words, isOn: Binding(
                    get: { rules.holdFor.contains(occasion) },
                    set: { on in
                        change { if on { $0.holdFor.insert(occasion) } else { $0.holdFor.remove(occasion) } }
                    }
                ))
            }
            Toggle("Quiet hours", isOn: binding(rules, \.quiet))
            if rules.quiet {
                DatePicker("From", selection: time(rules, \.quietFrom), displayedComponents: .hourAndMinute)
                DatePicker("To", selection: time(rules, \.quietTo), displayedComponents: .hourAndMinute)
            }
        } header: {
            Text("Do not disturb")
        } footer: {
            Text("Alerts are then kept in Notifications and the display stays as it is. A meeting is one Lens records, or one in your calendar of up to three hours.")
        }
        if !rules.holdFor.isEmpty || rules.quiet {
            Section {
                Toggle("Calls", isOn: binding(rules, \.letCalls))
                Toggle("Alarms", isOn: binding(rules, \.letAlarms))
            } header: {
                Text("Let through")
            } footer: {
                Text("Calls also need Phone switched on above, and alarms need Clock. The glasses' own timers and cards always show.")
            }
        }
    }

    private func binding<Value>(_ rules: AlertRules, _ path: WritableKeyPath<AlertRules, Value>) -> Binding<Value> {
        Binding(get: { rules[keyPath: path] }, set: { value in change { $0[keyPath: path] = value } })
    }

    private func time(_ rules: AlertRules, _ path: WritableKeyPath<AlertRules, Int>) -> Binding<Date> {
        let calendar = Calendar.current
        return Binding(
            get: { calendar.date(bySettingHour: rules[keyPath: path] / 60, minute: rules[keyPath: path] % 60, second: 0, of: Date()) ?? Date() },
            set: { date in
                let parts = calendar.dateComponents([.hour, .minute], from: date)
                change { $0[keyPath: path] = (parts.hour ?? 0) * 60 + (parts.minute ?? 0) }
            }
        )
    }

    private func change(_ edit: (inout AlertRules) -> Void) {
        guard var rules = link.alerts.rules else { return }
        edit(&rules)
        problem = nil
        Task {
            do { try await link.changeAlertRules(rules) } catch { problem = error.localizedDescription }
        }
    }
}

/// Under "Look up to wake": the angle in steps, set from where the wearer looks, and how long
/// the dashboard then stays.
struct LookSection: View {
    @Environment(GlassesLink.self) private var link
    @Binding var angle: Int
    /// Sends the angle, as the slider above does.
    let apply: () -> Void
    let problem: (String?) -> Void
    /// Seconds left to look up in, while that is counted down.
    @State private var left: Int?

    var body: some View {
        Group {
            if let rules = link.alerts.rules {
                VStack(alignment: .leading, spacing: 10) {
                    Stepper("In steps: \(angle)\u{b0}", value: Binding(get: { angle }, set: { angle = $0; apply() }), in: 0...60, step: 2)
                    Button(left.map { "Look up now: \($0)" } ?? "Set from where I look now") { Task { await take() } }
                        .disabled(left != nil)
                    Text("Tap it, then look up to where the dashboard should come on and hold still for four seconds.")
                        .font(.footnote).foregroundStyle(Theme.dim)
                }
                Rule()
                Picker("Dashboard stays", selection: Binding(get: { rules.look }, set: { look in
                    var changed = rules
                    changed.look = look
                    send(changed)
                })) {
                    ForEach(AlertRules.Look.allCases, id: \.self) { Text($0.words).tag($0) }
                }
                Text("After you look up. Longer costs battery. Until dismissed, it goes when you hold the crown, shake your head or fold the glasses, and after ten minutes at most. Turning the crown gives it 30 seconds, as always.")
                    .font(.footnote).foregroundStyle(Theme.dim)
            }
        }
        .disabled(!link.connected || link.alerts.has != true)
    }

    private func take() async {
        problem(nil)
        for second in stride(from: 4, to: 0, by: -1) {
            left = second
            try? await Task.sleep(for: .seconds(1))
        }
        defer { left = nil }
        do {
            guard let head = try await link.headNow() else {
                return problem("The glasses could not tell where you look. Put them on, open, and try again.")
            }
            guard let wanted = AlertRules.wakeAngle(lookingUp: head) else {
                return problem("That is almost straight ahead, so the dashboard would come on all the time. Look up a little further.")
            }
            angle = wanted
            apply()
        } catch {
            problem(error.localizedDescription)
        }
    }

    private func send(_ rules: AlertRules) {
        problem(nil)
        Task {
            do { try await link.changeAlertRules(rules) } catch { problem(error.localizedDescription) }
        }
    }
}
