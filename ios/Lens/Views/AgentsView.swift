import SwiftUI

/// What the Agents page of the glasses needs, what is there of it now, and how to add an agent.
struct AgentsView: View {
    @State private var state: Relay.AgentsState?
    @State private var problem = ""
    @State private var looking = false
    @State private var servers: Relay.OrcaServers?
    @State private var adding = false
    @State private var removing: Relay.OrcaServer?
    @State private var serverProblem = ""

    var body: some View {
        Form {
            Section {
                if let state {
                    LabeledContent("Relay", value: "Reached")
                    LabeledContent("Herdr", value: !state.herdr ? "Not found" : state.running ? "Running" : "Found, not running")
                    if let orca = state.orca { LabeledContent("Orca", value: orca ? "Found" : "Not found") }
                    if state.running || state.orca == true {
                        LabeledContent("Agents", value: "\(state.agents)")
                        if state.needsYou > 0 { LabeledContent("Waiting for you", value: "\(state.needsYou)") }
                    }
                }
                if !words.isEmpty { Text(words).font(.callout) }
                Button(looking ? "Checking" : "Check again") { Task { await look() } }.disabled(looking)
            } header: {
                Text("Now")
            }
            if let servers, servers.orca { orcaSection(servers.servers) }
            Section {
                step(1, "Install Herdr on the computer your relay runs on. It is a program that keeps coding agents in terminal panes.")
                step(2, "Open a terminal on that computer and type herdr.")
                step(3, "In a pane of Herdr, start your agent as you always do: type claude, codex or opencode.")
                if let site = URL(string: "https://herdr.dev") { Link("herdr.dev", destination: site) }
            } header: {
                Text("Add an agent in Herdr")
            } footer: {
                Text("The agent then shows by itself, on this page and under Agents on the glasses. An agent in another terminal window does not show. If you use Orca on that computer there is nothing to set up: its agents show as well.")
            }
            Section {
                Text("Agents that run in a terminal can be shown: Claude Code, Codex, OpenCode and others that Herdr or Orca knows. A chat in Orca can be read and spoken to, and what it asks is answered in Orca.")
                Text("The ChatGPT app, and chats in a browser, cannot. They do not run in a terminal, so the relay has no way to read or answer them.")
            } header: {
                Text("Which agents")
            } footer: {
                Text("You can speak to an agent, and answer its questions, from the glasses. Some questions, such as those of OpenCode, are only shown there: answer them on the computer.")
            }
        }
        .onBackdrop()
        .navigationTitle("Coding agents")
        .navigationBarTitleDisplayMode(.inline)
        .sheet(isPresented: $adding) { AddOrcaServerView { servers = $0 } }
        .confirmationDialog("Remove \"\(removing?.name ?? "")\"?", isPresented: Binding(get: { removing != nil }, set: { if !$0 { removing = nil } }),
                            titleVisibility: .visible, presenting: removing) { server in
            Button("Remove", role: .destructive) { Task { await remove(server) } }
        } message: { _ in
            Text("Orca on the computer of your relay forgets this server too. The server and its agents go on as they are. To add it again you need a new link.")
        }
        .task { await look() }
    }

    private func orcaSection(_ all: [Relay.OrcaServer]) -> some View {
        Section {
            ForEach(all) { server in
                LabeledContent {
                    Text(Self.standing(server))
                } label: {
                    Text(server.name)
                }
                .swipeActions(edge: .trailing, allowsFullSwipe: false) {
                    if !server.local { Button("Remove", role: .destructive) { removing = server } }
                }
            }
            if !serverProblem.isEmpty { Text(serverProblem).font(.callout) }
            Button("Add a server") { adding = true }
        } header: {
            Text("Orca servers")
        } footer: {
            Text("The servers that Orca on the computer of your relay is paired with. One that you add in the Orca app there, under Settings, Remote Orca Servers, shows here too. If the address of a server changed, remove it and add it with a new link. Swipe one to the left to remove it.")
        }
    }

    private static func standing(_ server: Relay.OrcaServer) -> String {
        if !server.online { return server.local ? "Not running" : "No answer" }
        if server.needsYou > 0 { return "\(server.agents), \(server.needsYou) waiting for you" }
        return server.agents == 1 ? "1 agent" : "\(server.agents) agents"
    }

    private func remove(_ server: Relay.OrcaServer) async {
        do {
            guard let relay = Relay.current else { throw RelayError.badURL }
            servers = try await relay.removeOrcaServer(server.id)
            serverProblem = ""
        } catch is CancellationError {
        } catch {
            serverProblem = error.localizedDescription
        }
    }

    private func step(_ number: Int, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Text("\(number)").font(.body.weight(.semibold)).foregroundStyle(Theme.signal)
            Text(text)
        }
        .accessibilityElement(children: .combine)
    }

    /// What to do next, from what is there now.
    private var words: String {
        guard let state else { return problem }
        // Somebody who uses Orca needs no Herdr.
        if state.orca == true { return state.agents == 0 ? "No agent is open now. Start one in Orca or Herdr and it shows here." : "" }
        if !state.herdr { return "Herdr was not found on the computer of your relay. Start with step 1. If it is installed in a place of its own, set GLASSES_HERDR for the relay to its path. Orca works as well: install it there, or set GLASSES_ORCA to its path." }
        if !state.running { return "Herdr is installed but does not answer. Go on with step 2." }
        if state.agents == 0 { return "Herdr runs, with no agent in it. Go on with step 3." }
        return ""
    }

    private func look() async {
        guard !looking else { return }
        looking = true
        defer { looking = false }
        do {
            guard let relay = Relay.current else { throw RelayError.badURL }
            let now = try await relay.agentsState()
            state = now
            problem = ""
            // A server that is off takes some seconds, so the rest of the page does not wait for it.
            if now.orca == true {
                do {
                    servers = try await relay.orcaServers()
                    serverProblem = ""
                } catch is CancellationError {
                } catch {
                    serverProblem = error.localizedDescription
                }
            } else { servers = nil }
        } catch is CancellationError {
        } catch RelayError.server(404, _) {
            state = nil
            problem = "Your relay is older than this page. Update it to see here what is missing."
        } catch {
            state = nil
            problem = error.localizedDescription
        }
    }
}

/// Pairs the relay's Orca with one more server, by the link that Orca there gives.
private struct AddOrcaServerView: View {
    var added: (Relay.OrcaServers) -> Void
    @State private var name = ""
    @State private var link = ""
    @State private var problem = ""
    @State private var sending = false
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField("Name", text: $name, prompt: Text("Name, such as office"))
                        .autocorrectionDisabled()
                    TextField("Pairing link", text: $link, prompt: Text("orca://pair?\u{2026}"), axis: .vertical)
                        .lineLimit(1...4)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    if !problem.isEmpty { Text(problem).font(.callout) }
                } footer: {
                    Text("On the server, type orca pair --address and then an address that the computer of your relay can reach, such as its Tailscale address. On a Linux desktop the command is orca-ide instead of orca. Copy the link it prints. Leave out --mobile: that makes a link for another app. Whoever has the link can use that server, so send it to yourself only in a way you trust.")
                }
                Section {
                    Button(sending ? "Adding" : "Add") { Task { await add() } }
                        .disabled(sending || blank(name) || blank(link))
                }
            }
            .onBackdrop()
            .navigationTitle("Add a server")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.disabled(sending) } }
            .interactiveDismissDisabled(sending)
        }
    }

    private func blank(_ text: String) -> Bool { text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    private func add() async {
        sending = true
        defer { sending = false }
        do {
            guard let relay = Relay.current else { throw RelayError.badURL }
            added(try await relay.addOrcaServer(name: name.trimmingCharacters(in: .whitespacesAndNewlines), link: link.trimmingCharacters(in: .whitespacesAndNewlines)))
            dismiss()
        } catch is CancellationError {
        } catch {
            problem = error.localizedDescription
        }
    }
}
