import SwiftUI
import Translation

/// Everything there is to set for Lens on this phone alone: leave to turn speech into text, who answers, the languages, and what it costs.
struct PhoneSetupView: View {
    /// Who answers: Apple's model, or one of the providers.
    private enum Who: Hashable { case apple, provider(AISettings.Provider) }

    @Environment(\.scenePhase) private var scene
    @State private var kept = PhoneBrain.shared.setup.kept
    @State private var speech = PhoneBrain.speechAllowed
    @State private var languages: [OnPhoneSpeech.Language]?
    @State private var problem: String?
    @State private var working = false

    private var setup: PhoneSetup { PhoneBrain.shared.setup }

    var body: some View {
        Form {
            speechSection
            textSection
            PhoneMeetingsSection()
            Section {
                Picker("Who answers", selection: who) {
                    Text("Apple's model, on this iPhone").tag(Who.apple)
                    Text("Claude").tag(Who.provider(.anthropic))
                    Text("OpenAI").tag(Who.provider(.openai))
                    Text("Gemini").tag(Who.provider(.gemini))
                    Text("My own AI server").tag(Who.provider(.compatible))
                }
                .pickerStyle(.inline)
                .labelsHidden()
                if let missing = setup.phone?.missing { Text(missing.message).font(.footnote).foregroundStyle(kept.account ? Theme.dim : .orange) }
            } header: {
                Text("Who answers")
            } footer: {
                Text("Where text goes now: \(setup.goes)\n\n" + (kept.account
                     ? "Your questions go there, with the name of your town and the weather. So does what is translated, where Apple's translation does not know the language or you want to see how to say it, what is said near you if you switch cards on, and the text of the day, once a day and again when more is added, if you switch on \u{201C}Use what was said\u{201D} in Settings. The text of a meeting you record goes there when the meeting is over, and again if part of it comes late. When you ask about the past, passages of the text kept on this iPhone go with the question. The names and terms you typed in Settings go with translations, cards, meetings and the text of the day. Sound never does, nor do your calendar and your reminders. Apple's model stands in for simple questions when the provider cannot be used."
                     : "Apple's model is free and works without a network. It is a small one: it can be wrong, it cannot look at the web, and it cannot set a time for a reminder or make cards. With an AI key of your own you get better answers.\n\nWho answers does not change what is kept. The text of what is heard is kept for Memory if \u{201C}Keep the text of everything heard\u{201D} is on, above."))
            }
            if kept.account {
                AccountSection(kept: $kept, save: save)
                cardsSection
            }
            languagesSection
            if kept.account { UsageSection() }
            Section { NavigationLink("Backup") { LensBackupView() } }
        }
        .onBackdrop()
        .navigationTitle("This phone")
        .navigationBarTitleDisplayMode(.inline)
        .task { languages = await OnPhoneSpeech.languages() }
        // The same switch is in the Memory tab.
        .onAppear { kept.keepsText = setup.kept.keepsText }
        .onChange(of: scene) { _, now in if now == .active { speech = PhoneBrain.speechAllowed } }
    }

    private func save() {
        setup.answer(as: kept)
        WakePhrase.shared.modeChanged()
        AskTalk.shared.forget()
        Task { await PhoneBrain.shared.mind.forget() }
    }

    private var who: Binding<Who> {
        Binding {
            kept.account ? .provider(kept.ai.provider) : .apple
        } set: { wanted in
            switch wanted {
            case .apple: kept.account = false
            case .provider(let provider):
                // Another provider has other models: the names typed for one are no use to the next.
                if provider != kept.ai.provider { kept.ai = AISettings(provider: provider) }
                kept.account = true
            }
            save()
        }
    }

    // MARK: Speech

    @ViewBuilder
    private var speechSection: some View {
        Section {
            switch speech {
            case .authorized: Label("Lens may turn speech into text", systemImage: "checkmark.circle").foregroundStyle(Theme.signal)
            case .notDetermined:
                Button("Allow speech recognition") {
                    Task {
                        await PhoneBrain.askForSpeech()
                        speech = PhoneBrain.speechAllowed
                        _ = await RemindersBridge.shared.allowed()
                    }
                }
            default: Text("Speech recognition is off for Lens. Allow it in the phone's Settings > Privacy & Security > Speech Recognition.").foregroundStyle(.orange)
            }
            if let languages {
                Picker("You speak", selection: $kept.language) {
                    ForEach(languages.filter { $0.id.hasPrefix("en-") || $0.id == kept.language }, id: \.id) { Text(Locale.current.localizedString(forIdentifier: $0.id) ?? $0.id).tag($0.id) }
                }
                .onChange(of: kept.language) { save() }
                if languages.first(where: { $0.id == kept.language })?.state == .needsDownload { get(kept.language) }
            }
            if let problem { Text(problem).foregroundStyle(.red) }
        } header: {
            Text("Speech into text")
        } footer: {
            Text("The sound of the glasses is turned into text on this iPhone, and is then deleted. The sound of a meeting you record waits on this iPhone until its text is saved. iOS asks once whether Lens may use speech recognition, and then whether it may add what you want to remember to Reminders. The microphone of the iPhone is not used.")
        }
    }

    // MARK: Text that is kept

    private var textSection: some View {
        let runner = KeptRunner.shared
        return Section {
            VStack(alignment: .leading, spacing: 6) {
                Text(runner.state.line)
                if let problem = runner.problem { Text(problem).font(.footnote).foregroundStyle(.orange) }
            }
            Toggle("Keep the text of everything heard", isOn: Binding(get: { kept.keepsText == true }, set: { kept.keepsText = $0 ? true : nil; setup.kept.keepsText = kept.keepsText }))
            NavigationLink("Text on this iPhone") { HeardTextView() }
        } header: {
            Text("Text kept on this iPhone")
        } footer: {
            Text("The glasses keep what they hear while this iPhone is out of reach. When it is back, that is turned into text here, with the time it was said, and the sound is deleted. A lot of it is done a part at a time, to spare the battery, and all at once on the charger. The text stays on this iPhone until you delete it. It is in no iPhone backup; it is in a Lens backup file if you make one.\n\nWith the switch on, the text of what is heard while the iPhone is near is kept in the same place. Off, it is let go. The text of a meeting you record is kept until you delete it, also with the switch off.")
        }
    }

    private func get(_ language: String) -> some View {
        Button(working ? "Getting it from Apple" : "Get \(Locale.current.localizedString(forIdentifier: language) ?? language) from Apple") {
            working = true
            problem = nil
            Task {
                do { try await OnPhoneSpeech.download(language) } catch { problem = error.localizedDescription }
                languages = await OnPhoneSpeech.languages()
                working = false
            }
        }
        .disabled(working)
    }

    // MARK: Cards

    private var cardsSection: some View {
        Section {
            Toggle("Cards that come up by themselves", isOn: $kept.cards).onChange(of: kept.cards) { save() }
        } footer: {
            Text("Off, no card is made, and of what is heard only what you say after \u{201C}\(WakePhrase.shared.spoken)\u{201D}, and what you have translated where Apple's translation does not do it, is sent as it is said. On, every sentence that is heard near you goes to \(kept.ai.provider.label), all day, and most of what this costs comes from it. Cards stop when four fifths of the day's limit are used up.")
        }
    }

    // MARK: Languages

    @ViewBuilder
    private var languagesSection: some View {
        Section {
            ForEach(PhoneMind.tongues.keys.filter { $0 != "en" }.sorted { PhoneMind.name($0) < PhoneMind.name($1) }, id: \.self) { code in
                TongueRow(code: code, speech: languages?.first { $0.id == PhoneMind.tongues[code] }?.state, listed: languages != nil, account: setup.usesAccount) {
                    languages = await OnPhoneSpeech.languages()
                }
            }
            NavigationLink("Every language") { TonguesView() }
        } header: {
            Text("Translation")
        } footer: {
            Text("Each language needs two things on this phone: turning its speech into text, and translating it. Both come from Apple. What Apple cannot translate is asked of your AI provider. Pick the language in the Glasses tab, under \u{201C}Always translate\u{201D}, or leave it at any language: that tells apart those whose speech is on this phone.")
        }
    }
}

/// One language: what is there of it, and getting what is not.
struct TongueRow: View {
    let code: String
    /// What the recogniser calls it, where it is not one of `PhoneMind.tongues`.
    var id: String?
    let speech: OnPhoneSpeech.State?
    let listed: Bool
    let account: Bool
    let changed: () async -> Void
    @State private var words: PhoneTranslation.State?
    @State private var working = false
    @State private var problem: String?
    /// Counted up to have Apple's sheet come up.
    @State private var fetching = 0

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(PhoneMind.name(code))
            Text(line).font(.footnote).foregroundStyle(Theme.dim)
            if speech == .needsDownload {
                Button(working ? "Getting it from Apple" : "Get speech from Apple") { getSpeech() }.disabled(working).buttonStyle(.borderless)
            }
            if words == .needsDownload {
                Button("Get translation from Apple") { fetching += 1 }.buttonStyle(.borderless)
            }
            if let problem { Text(problem).font(.footnote).foregroundStyle(.red) }
        }
        .task { await look() }
        .background { if #available(iOS 26, *) { Fetch(code: AnyTongue.apple(code), times: fetching) { await look() } } }
    }

    private var line: String {
        let hears = switch speech {
        case .ready: "Speech: ready."
        case .needsDownload: "Speech: not on this phone yet."
        case nil: listed ? "Speech: this phone cannot do it." : "Looking"
        }
        let says = switch words {
        case .ready: " Translation: Apple's, on this phone."
        case .needsDownload: account ? " Translation: your AI provider, until you get Apple's." : " Translation: not on this phone yet."
        case .some(.none): account ? " Translation: your AI provider." : " Translation: needs an AI key."
        case nil: ""
        }
        return hears + says
    }

    private func look() async { words = await PhoneTranslation().state(from: AnyTongue.apple(code), to: "en") }

    private func getSpeech() {
        guard let id = id ?? PhoneMind.tongues[code] else { return }
        working = true
        problem = nil
        Task {
            do { try await OnPhoneSpeech.download(id) } catch { problem = error.localizedDescription }
            await changed()
            working = false
        }
    }

    /// Apple's own sheet asks before it fetches a language for translation.
    @available(iOS 26, *)
    private struct Fetch: View {
        let code: String
        let times: Int
        let done: @MainActor @Sendable () async -> Void
        @State private var wanted: TranslationSession.Configuration?

        var body: some View {
            Color.clear
                .onChange(of: times) {
                    if wanted == nil { wanted = .init(source: .init(identifier: code), target: .init(identifier: "en")) } else { wanted?.invalidate() }
                }
                .translationTask(wanted) { @Sendable session in
                    try? await session.prepareTranslation()
                    await done()
                }
        }
    }
}

/// The key, the models and a try of them.
private struct AccountSection: View {
    @Binding var kept: PhoneSetup.Kept
    let save: () -> Void
    @State private var typed = ""
    @State private var there = false
    @State private var ending = ""
    @State private var says = ""
    @State private var working = false
    @State private var models: [String] = []

    private var setup: PhoneSetup { PhoneBrain.shared.setup }
    private var own: Bool { kept.ai.provider == .compatible }

    var body: some View {
        Section {
            if own {
                TextField("Address", text: $kept.ai.baseURL, prompt: Text("http://192.168.1.20:11434/v1"))
                    .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                    .onSubmit(changed)
            }
            if there {
                LabeledContent("Key", value: ending.isEmpty ? "Kept on this phone" : "Kept, ends in \(ending)")
                Button("Remove the key", role: .destructive) { keep(nil) }
            } else {
                SecureField(own ? "Key, if it needs one" : "\(kept.ai.provider.label) API key", text: $typed)
                    .textInputAutocapitalization(.never).autocorrectionDisabled()
                    .onSubmit(keepTyped)
                Button("Keep the key", action: keepTyped).disabled(typed.isEmpty)
            }
        } header: {
            Text(own ? "Your own AI server" : "Your \(kept.ai.provider.label) account")
        } footer: {
            Text((own ? "Any server that speaks OpenAI's Chat Completions, such as Ollama or LM Studio. " : "You make a key on the provider's website. It is an account that you pay for by use, apart from any subscription to its app. ")
                 + "The key is kept in this iPhone's keychain. It is in no backup, and goes nowhere but to \(own ? "this server" : "\(kept.ai.provider.label)").")
        }
        .onAppear(perform: look)
        .onChange(of: kept.ai.provider) {
            (typed, says, models) = ("", "", [])
            look()
        }
        Section {
            name(.smart, "For answers")
            name(.fast, "For quick jobs")
            Button("Show the models I can use") { run { models = try await setup.client(kept.ai).models(); return "" } }.disabled(working)
            if kept.ai.provider == .openai || kept.ai.provider == .gemini {
                Toggle("May search the web", isOn: $kept.ai.search).onChange(of: kept.ai.search) { save() }
            }
            Button("Check") {
                changed()
                run {
                    try await setup.client(kept.ai).check()
                    return "It works: the key and the model\(kept.ai.model(.smart) == kept.ai.model(.fast) ? "" : "s") answered."
                }
            }
            .disabled(working)
            if working { ProgressView() }
            if !says.isEmpty { Text(says).font(.callout) }
        } header: {
            Text("Models")
        } footer: {
            Text("Quick jobs are telling what a question needs, looking at the web and cards. Check sends one or two tiny requests, which cost next to nothing. \(prices)")
        }
    }

    /// One model: typed, or taken from the provider's own list.
    @ViewBuilder
    private func name(_ tier: AIRequest.Tier, _ title: String) -> some View {
        let typed = Binding(get: { kept.ai.models[tier.rawValue] ?? "" }, set: { kept.ai.models[tier.rawValue] = $0 })
        let usual = { var plain = kept.ai; plain.models[tier.rawValue] = nil; return plain.model(tier) }()
        HStack {
            Text(title)
            TextField(title, text: typed, prompt: Text(usual.isEmpty ? "Name of the model" : usual))
                .multilineTextAlignment(.trailing).font(Theme.readout(.footnote))
                .textInputAutocapitalization(.never).autocorrectionDisabled()
                .onSubmit(changed)
            if !models.isEmpty {
                Menu {
                    if !usual.isEmpty { Button("The usual one: \(usual)") { typed.wrappedValue = ""; changed() } }
                    ForEach(models, id: \.self) { one in Button(one) { typed.wrappedValue = one; changed() } }
                } label: {
                    Image(systemName: "list.bullet").accessibilityLabel("Choose the model \(title.lowercased())")
                }
            }
        }
    }

    private var prices: String {
        let all = setup.meter.prices
        let unknown = Set([kept.ai.model(.smart), kept.ai.model(.fast)]).filter { !$0.isEmpty && all.price($0) == nil }.sorted()
        return unknown.isEmpty ? "" : "Lens does not know the price of \(unknown.joined(separator: " or ")), so it counts requests instead of dollars: \(setup.meter.cap.requests) a day at most."
    }

    private func changed() {
        save()
        look()
    }

    private func look() {
        let key = try? setup.keys.key(kept.ai.keyName)
        there = key != nil
        ending = key?.lastFour ?? ""
    }

    private func keepTyped() {
        guard let key = SecretKey(typed) else {
            says = "That does not look like a key."
            return
        }
        keep(key)
    }

    private func keep(_ key: SecretKey?) {
        do {
            try setup.keys.keep(key, as: kept.ai.keyName)
            says = key == nil ? "The key is gone from this phone." : ""
        } catch {
            says = error.localizedDescription
        }
        typed = ""
        changed()
    }

    private func run(_ work: @escaping @MainActor () async throws -> String) {
        working = true
        says = ""
        Task {
            do { says = try await work() } catch { says = error.localizedDescription }
            working = false
        }
    }
}

/// What was used today, what it came to, and the limit.
private struct UsageSection: View {
    @State private var cap = PhoneBrain.shared.setup.meter.cap
    private var meter: UsageMeter { PhoneBrain.shared.setup.meter }

    var body: some View {
        let today = meter.today
        Section {
            LabeledContent("Today", value: "\(Self.dollars(today.dollars)), \(today.requests) request\(today.requests == 1 ? "" : "s")")
            ForEach(AIRequest.Purpose.allCases, id: \.self) { one in
                if let spent = today.by[one.rawValue], spent > 0 { LabeledContent(Self.name(one), value: Self.dollars(spent)).font(.footnote) }
            }
            LabeledContent("The last 30 days", value: Self.dollars(meter.days.filter { $0.day >= Self.monthAgo }.reduce(0) { $0 + $1.dollars }))
            Toggle("Stop at a limit", isOn: Binding(get: { cap.off != true }, set: { cap.off = $0 ? nil : true }))
            if cap.off != true {
                Stepper(value: $cap.dollars, in: 0.25...50, step: cap.dollars < 2 ? 0.25 : 1) { LabeledContent("At most a day", value: Self.dollars(cap.dollars)) }
            }
        } header: {
            Text("Use and cost")
        } footer: {
            VStack(alignment: .leading, spacing: 8) {
                Text("An estimate, from what the providers say each answer took and the prices on their own pages on \(meter.prices.date). They can change; what the provider bills you is what counts. \(cap.off == true ? "Without a limit here, only one you set at the provider stops it. " : "At the limit nothing more is sent until midnight. ")Setting a limit at the provider as well is wise.")
                ForEach((meter.prices.sources ?? [:]).sorted { $0.key < $1.key }, id: \.key) { one, page in
                    if let url = URL(string: page), let provider = AISettings.Provider(rawValue: one) { Link("Prices of \(provider.label)", destination: url) }
                }
            }
        }
        .onChange(of: cap) { _, now in meter.cap = now }
    }

    private static var monthAgo: String {
        let day = Calendar(identifier: .gregorian).dateComponents([.year, .month, .day], from: Date() - 29 * 86_400)
        return String(format: "%04d-%02d-%02d", day.year ?? 0, day.month ?? 0, day.day ?? 0)
    }

    private static func dollars(_ amount: Double) -> String { amount > 0 && amount < 0.01 ? "under $0.01" : String(format: "$%.2f", amount) }

    private static func name(_ purpose: AIRequest.Purpose) -> String {
        switch purpose {
        case .cards: "Cards"
        case .ask: "Questions"
        case .translate: "Translation"
        case .reminders: "Reminders from cards"
        case .days: "Writing up the day"
        case .meetings: "Meetings written up"
        }
    }
}
