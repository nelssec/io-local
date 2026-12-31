import AppIntents

// The steps of the shortcut "Lens Reply" that are Lens's. None opens Lens, and all run on a locked iPhone.

/// Whom a reply goes to and what it says, as the shortcut passes them on.
struct ReplyToSend: TransientAppEntity {
    static let typeDisplayRepresentation: TypeDisplayRepresentation = "Reply from the Glasses"

    @Property(title: "Person")
    var person: String
    @Property(title: "Message")
    var message: String

    init() {}

    var displayRepresentation: DisplayRepresentation { DisplayRepresentation(title: "\(message)") }
}

struct TakeReplyIntent: AppIntent {
    static let title: LocalizedStringResource = "Get Reply from the Glasses"
    static let description = IntentDescription("Gives the reply just chosen on the glasses, once. Fails when none is waiting.")
    static let openAppWhenRun = false
    static let authenticationPolicy: IntentAuthenticationPolicy = .alwaysAllowed

    func perform() async throws -> some IntentResult & ReturnsValue<ReplyToSend> {
        let waiting = try await ReplyCenter.shared.desk.take()
        let reply = ReplyToSend()
        reply.person = waiting.to.title
        reply.message = waiting.text
        return .result(value: reply)
    }
}

struct CheckReplyIntent: AppIntent {
    static let title: LocalizedStringResource = "Check Who Gets the Reply"
    static let description = IntentDescription("Stops the shortcut unless exactly one contact was found.")
    static let openAppWhenRun = false
    static let authenticationPolicy: IntentAuthenticationPolicy = .alwaysAllowed

    @Parameter(title: "Contacts Found")
    var count: Int

    static var parameterSummary: some ParameterSummary { Summary("Go on if \(\.$count) contact was found") }

    func perform() async throws -> some IntentResult {
        try await ReplyCenter.shared.desk.found(count)
        return .result()
    }
}

struct ReplySentIntent: AppIntent {
    static let title: LocalizedStringResource = "Reply Was Sent"
    static let description = IntentDescription("Tells the glasses. Put it last, after Send Message.")
    static let openAppWhenRun = false
    static let authenticationPolicy: IntentAuthenticationPolicy = .alwaysAllowed

    func perform() async throws -> some IntentResult {
        try await ReplyCenter.shared.desk.sent()
        return .result()
    }
}
