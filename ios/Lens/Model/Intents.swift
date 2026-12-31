import AppIntents

/// Shortcuts and Siri actions, so a meeting can start from the Action button without finding the app.
struct StartMeetingIntent: AppIntent {
    static let title: LocalizedStringResource = "Start Meeting Notes"
    static let description = IntentDescription("Starts recording a meeting in Lens.")
    // Recording has to begin with the app in front; it then carries on with the phone locked.
    static let openAppWhenRun = true

    @MainActor
    func perform() async throws -> some IntentResult {
        await MeetingRecorder.shared.start()
        return .result()
    }
}

struct StartListeningIntent: AppIntent {
    static let title: LocalizedStringResource = "Start Listening"
    static let description = IntentDescription("Starts all-day listening in Lens.")
    static let openAppWhenRun = true

    @MainActor
    func perform() async throws -> some IntentResult {
        await MeetingRecorder.shared.start(ambient: true)
        return .result()
    }
}

struct StopMeetingIntent: AppIntent {
    static let title: LocalizedStringResource = "Stop Meeting Notes"
    static let description = IntentDescription("Stops the recording and writes up the meeting.")
    static let openAppWhenRun = false

    @MainActor
    func perform() async throws -> some IntentResult & ProvidesDialog {
        guard MeetingRecorder.shared.phase == .recording else {
            return .result(dialog: "No meeting is being recorded.")
        }
        await MeetingRecorder.shared.stop()
        return .result(dialog: "Meeting saved.")
    }
}

struct PauseListeningIntent: AppIntent {
    static let title: LocalizedStringResource = "Pause Listening"
    static let description = IntentDescription("Keeps nothing Lens hears by itself for a while. A meeting you are recording carries on.")
    static let openAppWhenRun = false

    @Parameter(title: "Minutes", default: 30, inclusiveRange: (1, 720))
    var minutes: Int

    @MainActor
    func perform() async throws -> some IntentResult & ProvidesDialog {
        ListeningPause.shared.pause(minutes: minutes)
        guard let until = ListeningPause.shared.until else { return .result(dialog: "Lens is listening.") }
        return .result(dialog: "Paused until \(until.formatted(date: .omitted, time: .shortened)).")
    }
}

struct ResumeListeningIntent: AppIntent {
    static let title: LocalizedStringResource = "Resume Listening"
    static let description = IntentDescription("Ends a pause, so Lens keeps what it hears again.")
    static let openAppWhenRun = false

    @MainActor
    func perform() async throws -> some IntentResult & ProvidesDialog {
        guard ListeningPause.shared.isPaused else { return .result(dialog: "Lens was not paused.") }
        ListeningPause.shared.resume()
        return .result(dialog: "Listening again.")
    }
}

struct AskIntent: AppIntent {
    static let title: LocalizedStringResource = "Ask Lens"
    static let description = IntentDescription("Asks your AI provider a question and gives a short answer.")
    static let openAppWhenRun = false

    @Parameter(title: "Question")
    var question: String

    func perform() async throws -> some IntentResult & ProvidesDialog & ReturnsValue<String> {
        guard let brain = Brain.current else { throw RelayError.badURL }
        let answer = try await brain.ask(question)
        return .result(value: answer, dialog: "\(answer)")
    }
}

struct DriveIntent: AppIntent {
    static let title: LocalizedStringResource = "Drive To"
    static let description = IntentDescription("Starts driving directions on the glasses.")
    // Finding where the phone is and following the route starts with the app in front.
    static let openAppWhenRun = true

    @Parameter(title: "Place", requestValueDialog: "Where to?")
    var place: String

    @MainActor
    func perform() async throws -> some IntentResult {
        await Navigator.shared.start(place, by: .driving)
        return .result()
    }
}

struct LensShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(intent: StartMeetingIntent(), phrases: ["Start meeting notes in \(.applicationName)"],
                    shortTitle: "Start Meeting", systemImageName: "record.circle")
        AppShortcut(intent: StartListeningIntent(), phrases: ["Start listening in \(.applicationName)"],
                    shortTitle: "Listen All Day", systemImageName: "ear")
        AppShortcut(intent: StopMeetingIntent(), phrases: ["Stop meeting notes in \(.applicationName)"],
                    shortTitle: "Stop Meeting", systemImageName: "stop.circle")
        AppShortcut(intent: PauseListeningIntent(), phrases: ["Pause listening in \(.applicationName)"],
                    shortTitle: "Pause Listening", systemImageName: "pause.circle")
        AppShortcut(intent: ResumeListeningIntent(), phrases: ["Resume listening in \(.applicationName)"],
                    shortTitle: "Resume Listening", systemImageName: "play.circle")
        AppShortcut(intent: DriveIntent(), phrases: ["Drive with \(.applicationName)", "Directions on \(.applicationName)"],
                    shortTitle: "Drive To", systemImageName: "car")
        AppShortcut(intent: AskIntent(), phrases: ["Ask \(.applicationName)"],
                    shortTitle: "Ask", systemImageName: "questionmark.bubble")
    }
}
