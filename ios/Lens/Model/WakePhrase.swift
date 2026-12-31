import Foundation
import Observation

/// What the wearer says to ask something while Lens listens all day: "Hey Claude" ("Hey Assistant"
/// where the relay asks another model), or a phrase chosen in Settings. The desktop finds it in what was heard and keeps its own copy; the one
/// here is the last it accepted, for showing and for telling a desktop that has lost it.
@MainActor
@Observable
final class WakePhrase {
    static let shared = WakePhrase()

    /// What the assistant is called: "Claude", or the name the relay gives.
    private(set) var assistant = WakePhrase.named
    /// The phrase when none was chosen.
    var usual: String { assistant.usualPhrase }

    /// The phrase in force.
    private(set) var phrase = WakePhrase.kept
    /// What may be said, to stand between quotation marks: "Hey Claude" calls an assistant that goes by no name
    /// of its own as well (`wake` in shared/prompts/rules.mjs).
    var spoken: String { phrase == AssistantName.otherPhrase ? "\(phrase)\u{201D} or \u{201C}\(AssistantName.claudePhrase)" : phrase }
    /// What came of the last change, for under the field: saved, or why not.
    private(set) var status = ""
    private(set) var saving = false
    @ObservationIgnored private var started = false

    /// On this phone alone the name goes with the AI that is set, and is not written down: the one kept is the relay's.
    private static var named: AssistantName { BrainMode.isPhone ? AssistantName(name: PhoneBrain.shared.setup.name) : .saved() }
    private static var kept: String { BrainMode.isPhone ? AssistantName.typedPhrase() ?? named.usualPhrase : AssistantName.phrase() }

    /// Lens works with the other one now, or another AI was set for this phone.
    func modeChanged() {
        assistant = Self.named
        phrase = Self.kept
        status = ""
        Task { _ = await settled() }
    }

    /// Tells the desktop the phrase once it can be reached. With none chosen on this phone, a new
    /// install for one, the desktop's is taken instead.
    func start() {
        guard !started else { return }
        started = true
        Task {
            while !Task.isCancelled {
                if await settled() { return }
                try? await Task.sleep(for: .seconds(60))
            }
        }
    }

    /// Asks the relay what the assistant is called. Without an answer it stays what it was.
    @discardableResult
    func learnName() async -> Bool {
        guard let relay = Relay.current, let health = try? await relay.health() else { return false }
        let name = AssistantName(health)
        name.save()
        if assistant != name { assistant = name }
        return true
    }

    private func settled() async -> Bool {
        guard await learnName(), let relay = Relay.current, !saving else { return false }
        let chosen = AssistantName.typedPhrase()
        do {
            let answer = if let chosen { try await relay.saveWakePhrase(chosen) } else { try await relay.wakePhrase() }
            // Changed by hand meanwhile: that one is to be the last the desktop hears.
            guard !saving, chosen == AssistantName.typedPhrase() else { return false }
            keep(answer, typed: chosen != nil)
            return true
        } catch RelayError.server(400, let why) {
            status = why
            return true
        } catch {
            return false
        }
    }

    /// Asks the desktop to use another phrase; nothing typed is the usual one. A refusal leaves the old one.
    func choose(_ typed: String) async {
        guard !saving else { return }
        saving = true
        defer { saving = false }
        let wanted = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        do {
            if BrainMode.isPhone {
                if wanted.isEmpty {
                    // The relay, if it is used again, goes back to its usual one as well.
                    if AssistantName.typedPhrase() != nil { AssistantName.keepPhrase(AssistantName.saved().usualPhrase, typed: false) }
                } else {
                    switch WakeWords.check(wanted) {
                    case .phrase(let accepted): AssistantName.keepPhrase(accepted, typed: true)
                    case .refused(let why): throw RelayError.server(400, why)
                    }
                }
                phrase = Self.kept
                status = "Saved. Say \u{201C}\(phrase)\u{201D}."
                return
            }
            guard let relay = Relay.current else { throw RelayError.badURL }
            keep(try await relay.saveWakePhrase(wanted.isEmpty ? usual : wanted), typed: !wanted.isEmpty)
            status = "Saved. Say \u{201C}\(phrase)\u{201D}."
        } catch where RelayCall.calledOff(error) {
        } catch {
            let why = if case RelayError.server(404, _) = error {
                "Your relay is too old for this. Restart it and try again."
            } else {
                error.localizedDescription
            }
            status = "\(why) It is still \u{201C}\(phrase)\u{201D}."
        }
    }

    private func keep(_ accepted: String, typed: Bool) {
        phrase = accepted
        AssistantName.keepPhrase(accepted, typed: typed)
    }
}

extension Relay {
    func wakePhrase() async throws -> String {
        let reply: [String: String] = try await send(request("/api/wake-phrase"), timeout: 20)
        return reply["phrase"] ?? AssistantName.saved().usualPhrase
    }

    /// Returns the phrase as the desktop keeps it. One it will not have is a 400 with the reason.
    func saveWakePhrase(_ phrase: String) async throws -> String {
        var request = try request("/api/wake-phrase", method: "PUT")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        let reply: [String: String] = try await send(request, body: try JSONEncoder().encode(["phrase": phrase]), timeout: 20)
        return reply["phrase"] ?? phrase
    }
}
