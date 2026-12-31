import MessageUI
import SwiftUI

/// The ready replies, and the shortcut that sends them.
struct RepliesView: View {
    @State private var center = ReplyCenter.shared
    @State private var replies = ReadyReplies.kept + Array(repeating: "", count: ReadyReplies.most - ReadyReplies.kept.count)
    @State private var person = ""
    @State private var testing = false
    @State private var result: String?
    @State private var mayNotify = true
    @Environment(\.openURL) private var openURL

    var body: some View {
        Form {
            Section {
                ForEach(replies.indices, id: \.self) { at in
                    TextField("Reply \(at + 1)", text: Binding(
                        get: { replies[at] },
                        set: { replies[at] = ReadyReplies.fitted($0); ReadyReplies.kept = replies }
                    ))
                }
            } header: {
                Text("Ready replies")
            } footer: {
                Text("Turn the crown down while a message shows on the glasses (a long one moves to its end first), or open it in Notifications there, then choose Reply. Up to 40 letters each. Emoji are sent but not shown on the glasses.")
            }

            Section {
                Label(status, systemImage: alone ? "paperplane" : "hand.tap")
                if !mayNotify {
                    Button("Allow notifications") { Task { mayNotify = await ReplyCenter.askToNotify() } }
                }
            } header: {
                Text("How a reply goes out")
            } footer: {
                Text("iOS does not let Lens send a message, so a reply waits on this iPhone as a notification: tap it to send.")
            }

            Section {
                Toggle("Send without a tap", isOn: Binding(get: { center.handsFree }, set: { center.setHandsFree($0) }))
                    .disabled(!center.handsFree && !center.rules(mayNotify: mayNotify).offered)
                if ReplyCenter.canAutomate {
                    LabeledContent("Group messages", value: center.marksGroups ? "Seen as groups" : "Not seen yet")
                    LabeledContent("Tests that went through", value: "\(center.tries[0]) of \(center.tries[1])")
                }
            } footer: {
                Text("A reply to a group may go to one person alone if the iPhone does not mark the group, and \"Given to Messages\" is not proof of delivery. "
                     + (ReplyCenter.canAutomate
                        ? "Needs the shortcut below and a test that went through. Until Lens has once seen a group message marked as one, every reply still waits for your tap; so do those to a group, WhatsApp and Telegram."
                        : "Needs iOS 27."))
            }

            Section {
                ForEach(Array(steps.enumerated()), id: \.offset) { at, step in
                    HStack(alignment: .firstTextBaseline, spacing: 10) {
                        Text("\(at + 1)").font(.footnote.monospacedDigit()).foregroundStyle(Theme.dim)
                        Text(step)
                    }
                }
                if let shortcuts = URL(string: "shortcuts://create-shortcut") {
                    Button("Open Shortcuts") { openURL(shortcuts) }
                }
            } header: {
                Text("Make the shortcut")
            } footer: {
                Text("The shortcut looks the name up in your contacts and sends only if exactly one contact has it. Lens is told how many were found, not who.")
            }

            Section {
                TextField("Your own name, as in Contacts", text: $person).textContentType(.name)
                Button(testing ? "Testing..." : ReplyCenter.canAutomate ? "Test: lock the iPhone after this" : "Test") { test() }
                    .disabled(testing || person.trimmingCharacters(in: .whitespaces).isEmpty)
                if let result { Text(result).font(.footnote).foregroundStyle(Theme.dim) }
            } header: {
                Text("Test it")
            } footer: {
                Text("This sends a real message, \"A test of replies from the glasses\", to the contact you name here. Name yourself."
                     + (ReplyCenter.canAutomate ? " It begins after ten seconds, so that you can lock the iPhone, as it will be when you wear the glasses. A test that fails switches Send without a tap off." : ""))
            }
        }
        .onBackdrop()
        .navigationTitle("Answer messages")
        .task { mayNotify = await ReplyCenter.mayNotify() }
    }

    private var status: String {
        if !mayNotify { return "Off: Lens may not show notifications" }
        return alone ? "By your shortcut, without a tap" : "It waits on this iPhone for a tap"
    }

    private var alone: Bool { center.handsFree && center.marksGroups && mayNotify && center.rules(mayNotify: mayNotify).offered }

    private var steps: [String] {
        let start = ReplyCenter.canAutomate ? [
            "In Shortcuts, make a new shortcut and name it \(ReplyCenter.shortcut).",
            "Add the automation Notification, choose Lens, and add a filter: Title contains \(ReplyCenter.ringTitle). Have it run without asking.",
        ] : ["In Shortcuts, make a new shortcut and name it \(ReplyCenter.shortcut)."]
        let end = ReplyCenter.canAutomate ? ["Open the shortcut's details, then Privacy, and switch on Allow Running When Locked."] : []
        return start + [
            "Add Get Reply from the Glasses (Lens).",
            "Add Find Contacts, with the filter: Name is Person, of the step before.",
            "Add Count, and count the Contacts.",
            "Add Check Who Gets the Reply (Lens), with the Count.",
            "Add Send Message: the Message of step \(start.count + 1), to the Contacts found. Tap its arrow and switch off Show When Run.",
            "Add Reply Was Sent (Lens). It has to be the last.",
        ] + end
    }

    private func test() {
        testing = true
        result = ReplyCenter.canAutomate ? "Lock the iPhone now, and look again in half a minute." : nil
        Task {
            if ReplyCenter.canAutomate, !(await ReplyCenter.mayNotify()) { mayNotify = await ReplyCenter.askToNotify() }
            if !ReplyCenter.canAutomate, let link = ReplyCenter.shortcutLink { openURL(link) }
            let name = person.trimmingCharacters(in: .whitespaces)
            result = switch await center.test(name, automatic: ReplyCenter.canAutomate, wait: ReplyCenter.canAutomate ? 10 : 0) {
            case .given: "It works: Messages took it. Look there that it arrived."
            case .notSent(let why): "Not sent. \(why)"
            case .unknown: "The shortcut got as far as Send Message and no further. Check that Show When Run is off and that Reply Was Sent comes last."
            }
            testing = false
        }
    }
}

/// A reply that waited on the iPhone, opened by a tap on its notification.
struct FinishReplyView: View {
    let reply: WaitingReply
    @State private var composing = false
    @State private var problem: String?
    @State private var sending = false
    @Environment(\.openURL) private var openURL
    @Environment(\.dismiss) private var dismiss

    private var app: ReplyApp { ReplyApp.of(reply.to.app) ?? .messages }
    /// A sender not in the contacts is a number already.
    private var number: String? {
        let title = reply.to.title
        return title.contains(where: \.isNumber) && !title.contains(where: \.isLetter) ? title : nil
    }

    var body: some View {
        NavigationStack {
            Form {
                Section(reply.to.group ? "To the group \(reply.name) wrote in" : "To \(reply.name)") {
                    Text(reply.text).textSelection(.enabled)
                }
                Section {
                    if reply.to.group, app == .messages {
                        Button("Copy the words") { UIPasteboard.general.string = reply.text; finish() }
                    } else if app == .messages {
                        if reply.canGoAlone, ReplyCenter.shared.shortcutWorks, let link = ReplyCenter.shortcutLink {
                            Button("Send to \(reply.name) by shortcut") { byShortcut(link) }.disabled(sending)
                        }
                        Button("Open in Messages") { composing = true }.disabled(sending || !MFMessageComposeViewController.canSendText())
                    } else if let link = app.link(reply.text) {
                        Button("Open in \(app.name)") {
                            openURL(link) { opened in if opened { finish() } else { problem = "\(app.name) did not open." } }
                        }
                    }
                    Button("Do not send", role: .destructive) { finish() }.disabled(sending)
                } footer: {
                    Text(problem ?? note)
                }
            }
            .onBackdrop()
            .navigationTitle("Reply")
            .navigationBarTitleDisplayMode(.inline)
            .sheet(isPresented: $composing) {
                MessageComposer(to: number, text: reply.text) { sent in
                    composing = false
                    if sent { finish() }
                }
                .ignoresSafeArea()
            }
        }
    }

    private var note: String {
        if reply.to.group, app == .messages { return "No app can open a group conversation. Copy the words and paste them there." }
        return number != nil ? "The message opens filled in." : "The message opens with these words. Choose \(reply.name) yourself: Lens does not read your contacts."
    }

    private func byShortcut(_ link: URL) {
        sending = true
        openURL(link)
        Task {
            switch await ReplyCenter.shared.finishByShortcut(reply) {
            case .given: finish()
            case .notSent(let why): problem = "Not sent. \(why)"
            case .unknown: problem = "It may not have been sent. Look in Messages."
            }
            sending = false
        }
    }

    private func finish() {
        ReplyCenter.shared.withdraw()
        dismiss()
    }
}

/// Apple's own page to send a message, filled in. Only a press on its Send sends it.
private struct MessageComposer: UIViewControllerRepresentable {
    let to: String?
    let text: String
    let done: @MainActor (Bool) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(done: done) }

    func makeUIViewController(context: Context) -> MFMessageComposeViewController {
        let page = MFMessageComposeViewController()
        page.messageComposeDelegate = context.coordinator
        page.recipients = to.map { [$0] }
        page.body = text
        return page
    }

    func updateUIViewController(_ page: MFMessageComposeViewController, context: Context) {}

    final class Coordinator: NSObject, @preconcurrency MFMessageComposeViewControllerDelegate {
        let done: @MainActor (Bool) -> Void
        init(done: @escaping @MainActor (Bool) -> Void) { self.done = done }

        @MainActor
        func messageComposeViewController(_ controller: MFMessageComposeViewController, didFinishWith result: MessageComposeResult) {
            done(result == .sent)
        }
    }
}
