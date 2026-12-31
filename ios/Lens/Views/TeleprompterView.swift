import SwiftUI

/// Scripts to read from the glasses: written, pasted or shared to Lens, kept on the glasses and
/// started from here or there.
struct TeleprompterView: View {
    @Environment(GlassesLink.self) private var link
    @State private var prompter = Teleprompter.shared
    @State private var editing: ScriptFiles.Script?
    @State private var deleting: ScriptFiles.Script?
    @State private var practising: ScriptFiles.Script?
    private var voice: VoiceFollow { .shared }

    var body: some View {
        Screen {
            if let problem = prompter.problem { Panel { ProblemBanner(text: problem) } }
            if let place = prompter.place, link.connected, place.running { playing(place) }
            if let now = voice.reading, now.slot != nil { followed(now) }
            if let why = cannotFollow { Panel { Text(why).font(.callout).foregroundStyle(Theme.dim) } }

            Panel {
                Button { editing = ScriptFiles.Script(name: "", text: "") } label: {
                    RowLabel(symbol: "plus", title: "New script", detail: NavigateView.sharing ? "Write or paste it here, or share text to Lens from another app" : "Write or paste it here", leads: false)
                }
                .buttonStyle(.plain)
                ForEach(prompter.scripts) { script in
                    Rule()
                    row(script)
                }
            }

            if link.connected, !prompter.onlyThere.isEmpty {
                GroupName("Only on the glasses")
                Panel {
                    ForEach(prompter.onlyThere) { slot in
                        if slot.id != prompter.onlyThere.first?.id { Rule() }
                        HStack {
                            title(slot.name, PrompterWire.minutes(letters: slot.length, speed: prompter.speed))
                            Button("Take off", role: .destructive) { Task { await prompter.remove(slot.id) } }
                                .font(.callout.weight(.semibold)).disabled(prompter.working)
                        }
                    }
                }
            }

            Text("On the glasses the scripts are under Teleprompter in the menu, and need no phone. Press to scroll or pause. While it scrolls, the crown sets the speed; while it is paused, each click is one line. Tap the temple to go back a paragraph.")
                .font(.footnote).foregroundStyle(Theme.dim).padding(.horizontal, 6)
            Text("A script can also follow your voice: edit it and switch that on. A press on the glasses then follows instead of scrolling, and any turn or press of the crown takes over by hand. Or have it line by line: one line at a time, and the next when you have said it. \(FollowWords.data)")
                .font(.footnote).foregroundStyle(Theme.dim).padding(.horizontal, 6)
        }
        .navigationTitle("Teleprompter")
        .navigationBarTitleDisplayMode(.inline)
        .sheet(item: $editing) { script in ScriptEditor(script: script) { prompter.save($0) } }
        .sheet(item: $practising) { FollowPractice(script: $0) }
        .task { await voice.look() }
        .confirmationDialog("Delete \"\(deleting?.name ?? "")\"?", isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                            titleVisibility: .visible, presenting: deleting) { script in
            Button("Delete from this iPhone", role: .destructive) { prompter.delete(script) }
            if link.connected, let slot = prompter.onGlasses(script) ?? prompter.older(script) {
                Button("Delete here and on the glasses", role: .destructive) {
                    Task {
                        await prompter.remove(slot.id)
                        if prompter.problem == nil { prompter.delete(script) }
                    }
                }
            }
        }
        .onChange(of: prompter.arrived, initial: true) { _, script in
            guard let script else { return }
            prompter.arrived = nil
            editing = script
        }
    }

    /// Why the scripts that are to follow the voice cannot now: once, for the first of them.
    private var cannotFollow: String? {
        if let problem = voice.problem { return problem }
        if voice.tooOld { return "The firmware on these glasses cannot follow your voice, so the script scrolls. Install a newer one under Maintenance." }
        return prompter.scripts.filter { $0.follow == true }.lazy.compactMap { voice.why($0) }.first
    }

    private func followed(_ now: VoiceFollow.Reading) -> some View {
        Panel {
            title(prompter.scripts.first { $0.id == now.script }?.name ?? "Script",
                  (now.hears ? "Following your voice" : "Waiting for your voice") + ", word \(min(now.place + 1, now.words.count)) of \(now.words.count)")
        }
    }

    private func playing(_ place: PrompterWire.Place) -> some View {
        Panel {
            HStack {
                title(prompter.state?.slot(place.slot)?.name ?? "Script", "Scrolling, \(place.speed) words a minute")
                Button("Pause") { Task { await prompter.run(false) } }.font(.callout.weight(.semibold))
            }
        }
    }

    private func row(_ script: ScriptFiles.Script) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Button { editing = script } label: { title(script.name, detail(script)) }.buttonStyle(.plain).accessibilityHint("Edit")
                Menu {
                    Button("Edit", systemImage: "pencil") { editing = script }
                    Button("Practise following", systemImage: "waveform") { practising = script }
                    Button("Send to glasses", systemImage: "arrow.up.forward") { Task { await prompter.send(script) } }
                        .disabled(!link.connected || prompter.working || prompter.onGlasses(script) != nil)
                    if let slot = prompter.onGlasses(script) ?? prompter.older(script) {
                        Button("Take off the glasses", systemImage: "eyeglasses") { Task { await prompter.remove(slot.id) } }
                            .disabled(!link.connected || prompter.working)
                    }
                    Button("Delete", systemImage: "trash", role: .destructive) { deleting = script }
                } label: { Image(systemName: "ellipsis").frame(width: 44, height: 44).contentShape(Rectangle()) }
                    .accessibilityLabel("More for \(script.name)")
                Button("Start") { Task { await prompter.start(script) } }
                    .font(.callout.weight(.semibold))
                    .disabled(!link.connected || prompter.working)
                    .accessibilityHint(script.follow == true ? "Opens it on the glasses. It follows your voice." : "Opens it on the glasses. It scrolls after three seconds.")
            }
            if let sending = prompter.sending, sending.id == script.id {
                ProgressView(value: sending.progress) { Text("The glasses are storing it. Just after a start that takes up to 75 seconds.").font(.footnote) }
            }
        }
    }

    private func detail(_ script: ScriptFiles.Script) -> String {
        let time = PrompterWire.minutes(letters: script.text.utf8.count, speed: prompter.speed) + (script.follow == true ? (script.lines == true ? ", line by line with your voice" : ", follows your voice") : "")
        guard link.connected, prompter.state != nil else { return time }
        if prompter.onGlasses(script) != nil { return time + ", on the glasses" }
        return prompter.older(script) == nil ? time : time + ", changed since it was sent"
    }

    private func title(_ name: String, _ detail: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(name).lineLimit(1)
            Text(detail).font(.footnote).foregroundStyle(Theme.dim)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }
}

/// One script, to be written.
private struct ScriptEditor: View {
    @State var script: ScriptFiles.Script
    let save: (ScriptFiles.Script) -> Void
    @Environment(\.dismiss) private var dismiss
    @FocusState private var writing: Bool
    @State private var problem: String?

    var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: 12) {
                TextField("Name", text: $script.name).font(Theme.heading).submitLabel(.next).onSubmit { writing = true }
                Divider()
                FollowChoice(script: $script)
                Divider()
                if let problem { ProblemBanner(text: problem) }
                TextEditor(text: $script.text).focused($writing).scrollContentBackground(.hidden)
                    .overlay(alignment: .topLeading) {
                        if script.text.isEmpty { Text("Write or paste the script").foregroundStyle(Theme.dim).padding(.top, 8).padding(.leading, 5).allowsHitTesting(false) }
                    }
                    .accessibilityLabel("Script")
            }
            .padding()
            .background(Theme.ink)
            .navigationTitle(script.name.isEmpty ? "New script" : script.name)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        // Said here, where it can be made shorter.
                        do { _ = try PrompterWire.Ready(name: script.name, text: script.text) } catch { problem = error.localizedDescription; return }
                        save(script)
                        dismiss()
                    }
                    .disabled(script.text.allSatisfy(\.isWhitespace))
                }
            }
        }
        .interactiveDismissDisabled(!script.text.isEmpty)
    }
}
