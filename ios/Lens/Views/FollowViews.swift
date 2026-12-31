import SwiftUI

enum FollowWords {
    static let data = "Your voice comes from the glasses' microphone and is turned into words on this iPhone. Those words are not kept and go nowhere. While you read a script this way, what is heard makes no cards and is not saved."
}

/// In a script: whether the glasses follow the wearer's voice, and in which language.
struct FollowChoice: View {
    @Binding var script: ScriptFiles.Script
    private var voice: VoiceFollow { .shared }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Toggle("Follow my voice", isOn: Binding(get: { script.follow == true }, set: { on in
                script.follow = on ? true : nil
                // iOS asks for speech recognition here, the first time: the line below says what it is for.
                if on { Task { await PhoneBrain.askForSpeech(); await voice.look() } }
            }))
            if script.follow == true {
                Picker("On the glasses", selection: Binding(get: { script.lines == true }, set: { script.lines = $0 ? true : nil })) {
                    Text("Scrolling").tag(false)
                    Text("Line by line").tag(true)
                }
                .pickerStyle(.segmented)
                Text(script.lines == true
                    ? "One line at a time, large. The next comes when you have said it, and waits if you say something else. Turn the crown for a line back or forward, press it to pause."
                    : "The text moves along with your voice. The crown takes over by hand.")
                    .font(.footnote).foregroundStyle(Theme.dim)
                Picker("Language", selection: $script.language) {
                    Text("As it is written").tag(String?.none)
                    ForEach(choices, id: \.self) { Text(VoiceFollow.name($0)).tag(String?.some($0)) }
                }
                if !script.text.allSatisfy(\.isWhitespace), let why = voice.whyNotHere(script) {
                    Text(why).font(.footnote).foregroundStyle(.orange)
                }
                Text(FollowWords.data).font(.footnote).foregroundStyle(Theme.dim)
            }
        }
        .task { await voice.look() }
    }

    /// Those this phone can hear now, and the one chosen before.
    private var choices: [String] {
        let ready = (voice.languages ?? []).filter { $0.state == .ready }.map(\.id)
        return ready + [script.language].compactMap { $0 }.filter { !ready.contains($0) }
    }
}

/// A script with the word that is said next marked, on the phone: to see how following works, with the glasses'
/// microphone or by typing.
struct FollowPractice: View {
    let script: ScriptFiles.Script
    @Environment(\.dismiss) private var dismiss
    @State private var typed = ""
    @State private var listens = false
    private var voice: VoiceFollow { .shared }

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 12) {
                if voice.reading?.slot != nil {
                    Text(voice.reading?.script == script.id ? "The glasses follow this script now." : "The glasses follow another script now. Take over with the crown first.").font(.callout)
                } else {
                    Toggle("Listen through the glasses", isOn: $listens)
                        .onChange(of: listens) { _, on in
                            typed = ""
                            voice.practise(script, listen: on)
                            if on, voice.reading == nil { listens = false }
                        }
                }
                if let problem = voice.problem { ProblemBanner(text: problem) }
                if let now = voice.reading, now.script == script.id {
                    Text(now.place >= now.words.count ? "The end" : now.hears ? "Following" : listens ? "Waiting for your voice" : "Waiting for words")
                        .font(Theme.label).foregroundStyle(now.hears ? Theme.signal : Theme.dim)
                    ScriptPlace(paragraphs: paragraphs, place: now.place) { if now.slot == nil { voice.move(to: $0) } }
                } else {
                    Spacer()
                }
                if !listens, voice.reading?.slot == nil {
                    TextField("Type words of the script", text: $typed)
                        .textFieldStyle(.roundedBorder).autocorrectionDisabled()
                        .onChange(of: typed) { _, text in voice.typed(text, done: false) }
                        .onSubmit {
                            voice.typed(typed, done: true)
                            typed = ""
                        }
                }
                Text("Read aloud with the glasses on, or type as if you were speaking. Leave a sentence out, or read one again, and see where it goes. Tap a paragraph to go there.")
                    .font(.footnote).foregroundStyle(Theme.dim)
            }
            .padding()
            .background(Theme.ink)
            .navigationTitle("Practise following")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        .task {
            await voice.look()
            voice.practise(script, listen: false)
        }
        .onDisappear { voice.endPractice() }
    }

    /// The words of each paragraph, counted as the glasses count them.
    private var paragraphs: [ScriptPlace.Paragraph] {
        let text = (try? PrompterWire.Ready(name: script.name, text: script.text))?.text ?? []
        var from = 0
        return text.split(separator: 0x0A).compactMap { line in
            let words = ScriptAligner.words(of: Array(line))
            defer { from += words.count }
            return words.isEmpty ? nil : ScriptPlace.Paragraph(id: from, words: words)
        }
    }
}

private struct ScriptPlace: View {
    struct Paragraph: Identifiable {
        /// Its first word.
        let id: Int
        let words: [String]
    }

    let paragraphs: [Paragraph]
    let place: Int
    let go: (Int) -> Void

    var body: some View {
        let current = paragraphs.last { $0.id <= place }?.id
        ScrollViewReader { reader in
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 14) {
                    ForEach(paragraphs) { one in
                        text(one).font(.title3).frame(maxWidth: .infinity, alignment: .leading).contentShape(Rectangle())
                            .onTapGesture { go(one.id) }
                    }
                }
            }
            .onChange(of: current) { _, now in if let now { withAnimation { reader.scrollTo(now, anchor: .top) } } }
        }
    }

    private func text(_ one: Paragraph) -> Text {
        let at = place - one.id
        guard at >= 0, at < one.words.count else {
            return Text(one.words.joined(separator: " ")).foregroundStyle(at < 0 ? AnyShapeStyle(.primary) : AnyShapeStyle(Theme.dim))
        }
        let said = Text(one.words[..<at].map { $0 + " " }.joined()).foregroundStyle(Theme.dim)
        let next = Text(one.words[at]).foregroundStyle(Theme.signal).bold().underline()
        return Text("\(said)\(next)\(Text(one.words[(at + 1)...].map { " " + $0 }.joined()))")
    }
}
