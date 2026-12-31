import SwiftUI

/// Whether the question before the first listening is on the screen. `RootView` shows it.
@MainActor
@Observable
final class ListeningAsk {
    static let shared = ListeningAsk()
    var showing = false

    /// Something was asked for that needs listening, and it was never agreed to.
    func ask() { showing = true }

    /// Once by itself, as Lens first opens, after the question for the relay's address.
    func atOpening() {
        if ListeningConsent.shouldAsk() { showing = true }
    }

    func agree() {
        ListeningConsent.agree()
        showing = false
        // Just agreed to on a page that says what for: now is when iOS may ask.
        if BrainMode.isPhone { Task { await PhoneBrain.askForSpeech(); _ = await RemindersBridge.shared.allowed() } }
        ProactiveCards.shared.switchOn()
        GlassesLink.shared.listeningAgreed()
    }
}

/// What listening does, in plain words: asked once before the first listening, and to read again
/// under Settings.
struct ListeningWords: View {
    @State private var assistant = AssistantName.saved()
    @AppStorage(RelayAddress.key) private var relayAddress = ""
    @AppStorage(BrainMode.key) private var brain = ""
    private var alone: Bool { brain == BrainMode.phone.rawValue }

    var body: some View {
        Section {
            point("eyeglasses", "Lens listens through the microphone of the glasses. It never uses the microphone of this iPhone, so iOS shows no microphone sign.")
            point("person.2", "It hears you and the people around you. Tell them, or ask them, where the law says so.")
            if alone {
                point("iphone", "The sound goes to this iPhone. It is turned into text here, by Apple's speech recognition on the phone itself, and then deleted. iOS asks if Lens may use speech recognition. The sound of a meeting you record waits on this iPhone until its text is saved. \(KeptWords.text)")
                point("arrow.up.forward", "Where the text goes: \(PhoneBrain.shared.setup.goes) \(alonePart)")
            } else {
            point("desktopcomputer", "The sound goes to your own relay, the program on your own computer. It is turned into text there and is not kept. The text is kept there. While the relay cannot be reached, the sound waits on this iPhone or on the glasses.")
            point("arrow.up.forward", provider)
            }
            point("hand.raised", "The developer of Lens gets nothing and keeps nothing.")
            point("pause.circle", "It goes on, also with the phone locked, until you press Pause. Pause is in the Record tab and on the glasses. \u{201C}Listen all day\u{201D} in the Record tab turns it off.")
        }
        .task(id: relayAddress) {
            await WakePhrase.shared.learnName()
            assistant = .saved()
        }
    }

    private var alonePart: String {
        let setup = PhoneBrain.shared.setup
        guard setup.usesAccount else { return "You can set another one in Settings." }
        return (setup.kept.cards ? "Cards are on, so everything that is heard is sent there. So are your questions, what you have translated, and the text of a meeting you record, when it is over."
            : "Only what is said after \u{201C}\(WakePhrase.shared.spoken)\u{201D} is sent, what you ask or have translated, and the text of a meeting you record, when it is over.")
                + " When you ask about the past, passages of earlier talk that is kept on this iPhone are sent with the question. The names and terms you typed in Settings are sent with translations, cards and meetings."
                + (setup.kept.usesWords == true ? " Once a day, and again when more is added, the text of the day is sent too, to be written up: that is \u{201C}Use what was said\u{201D} in Settings." : "")
    }

    private var provider: String {
        relayAddress.isEmpty
            ? "Your relay sends the text to the AI provider that you choose when you set it up. That is Claude, from Anthropic, if you choose nothing else."
            : "Your relay sends the text to the AI provider that it is set to use: \(assistant.provider)."
    }

    private func point(_ symbol: String, _ words: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 14) {
            Image(systemName: symbol).foregroundStyle(Theme.signal).frame(width: 26).accessibilityHidden(true)
            Text(words)
        }
        .accessibilityElement(children: .combine)
    }
}

struct ListeningConsentView: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form {
                Section { Text("May Lens listen through your glasses?").font(Theme.heading) }
                ListeningWords()
                Section {
                    NavigationLink("Privacy statement") { PrivacyView() }
                }
            }
            .onBackdrop()
            .navigationTitle("Listening")
            .navigationBarTitleDisplayMode(.inline)
            // Always in sight, however long the words are.
            .safeAreaInset(edge: .bottom, spacing: 0) {
                VStack(spacing: 10) {
                    Button("Start listening") { ListeningAsk.shared.agree() }.buttonStyle(SignalButton())
                    Button("Not now") { dismiss() }.buttonStyle(QuietButton())
                    Text("Nothing is listened to until you agree. You can start it later in the Record tab.")
                        .font(.footnote).foregroundStyle(Theme.dim).multilineTextAlignment(.center)
                }
                .padding(.horizontal, 18).padding(.vertical, 12)
                .background(Theme.ink.ignoresSafeArea(edges: .bottom))
            }
        }
        .tint(Theme.signal)
    }
}

/// The same words under Settings, with nothing to press.
struct ListeningReadView: View {
    var body: some View {
        Form { ListeningWords() }
            .onBackdrop()
            .navigationTitle("What listening does")
            .navigationBarTitleDisplayMode(.inline)
    }
}

/// The privacy statement that comes with Lens: PRIVACY.md, the same text as on the web.
struct PrivacyView: View {
    static let address = "https://github.com/nelssec/io-local/blob/main/PRIVACY.md"
    private let statement = Bundle.main.url(forResource: "PRIVACY", withExtension: "md")
        .flatMap { try? String(contentsOf: $0, encoding: .utf8) }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                if let statement { SummaryText(markdown: statement) }
                VStack(alignment: .leading, spacing: 6) {
                    Text("The same statement on the web:").font(.footnote).foregroundStyle(Theme.dim)
                    Text(verbatim: Self.address).font(.footnote).textSelection(.enabled)
                }
            }
            .padding(20)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(Backdrop())
        .navigationTitle("Privacy")
        .navigationBarTitleDisplayMode(.inline)
    }
}
