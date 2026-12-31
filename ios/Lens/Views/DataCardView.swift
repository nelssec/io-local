import SwiftUI

extension DataCards {
    static let shared = DataCards(folder: URL.applicationSupportDirectory.appending(path: "DataCards", directoryHint: .isDirectory))
}

/// Set up one data card: what it is called, where its value is from, and how often it is fetched.
struct DataCardView: View {
    let number: Int
    @State private var cards = DataCards.shared
    @State private var card = DataCard()
    @State private var found: [Found] = []
    @State private var problem: String?
    @State private var looking = false
    @Environment(\.dismiss) private var dismiss

    private struct Found: Identifiable {
        var path: String, value: String
        var id: String { path }
    }

    private var host: String? { if case .success(let host) = DataCard.host(card.address) { host } else { nil } }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Label", text: $card.label)
                    TextField("https://", text: $card.address).keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                    if let host {
                        Toggle("Allow \(host)", isOn: Binding(get: { card.allowed == host }, set: { card.allowed = $0 ? host : "" }))
                    }
                } footer: {
                    Text("Your phone asks this address for one value, and shows it on your glasses under the label. Nothing about you is sent but the address itself.")
                }
                Section {
                    TextField("Where the value is, like main.temp", text: $card.path).textInputAutocapitalization(.never).autocorrectionDisabled()
                    Button(looking ? "Asking" : "Show the values there") { look() }.disabled(looking || host == nil || card.allowed != host)
                    ForEach(found) { one in
                        Button { card.path = one.path } label: {
                            LabeledContent(one.path.isEmpty ? "The answer" : one.path) {
                                Text(one.value).lineLimit(1)
                                if one.path == card.path { Image(systemName: "checkmark").accessibilityLabel("Chosen") }
                            }
                        }
                    }
                    if let problem { Label(problem, systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(.orange) }
                } header: {
                    Text("Value")
                }
                Section {
                    Picker("Fetch every", selection: $card.minutes) {
                        ForEach(DataCard.paces, id: \.self) { Text($0 < 60 ? "\($0) minutes" : $0 == 60 ? "hour" : "\($0 / 60) hours").tag($0) }
                    }
                } footer: {
                    Text("Only while your glasses are connected. The last value stays when the address does not answer, with a small clock beside it once it is old.")
                }
                if let held = cards.held[number] {
                    Section("Now") {
                        LabeledContent("Value", value: held.value ?? "None yet")
                        if let at = held.at { LabeledContent("Fetched", value: at.formatted(date: .abbreviated, time: .shortened)) }
                        if let trouble = held.trouble { Label(trouble, systemImage: "exclamationmark.triangle").font(.callout).foregroundStyle(.orange) }
                        Button("Remove this card", role: .destructive) {
                            cards.remove(at: number)
                            GlassesLink.shared.post(.refresh)
                            dismiss()
                        }
                    }
                }
            }
            .onBackdrop()
            .navigationTitle("Data card \(number + 1)")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) { Button("Save") { save() } }
            }
        }
        .onAppear { if let held = cards.held[number] { card = held.card } }
        .onChange(of: card.address) { _, _ in found = [] }
    }

    private func look() {
        looking = true
        problem = nil
        Task {
            do { found = try await cards.look(card, at: number).map { Found(path: $0.path, value: $0.value) } } catch { problem = error.localizedDescription }
            looking = false
        }
    }

    private func save() {
        card.address = card.address.trimmingCharacters(in: .whitespaces)
        do {
            try cards.set(card, at: number)
            GlassesLink.shared.post(.refresh)
            dismiss()
        } catch { problem = error.localizedDescription }
    }
}
