import UIKit

/// Keeps Lens running while something the wearer asked for on the glasses is being heard or answered.
///
/// With the phone in a pocket iOS lets Lens run for a few seconds after the glasses send something.
/// They send nothing while nobody speaks, which is just when an answer is waited for: Lens was put
/// to sleep then, and the answer came when somebody next spoke.
@MainActor
final class AskAwake {
    private var task = UIBackgroundTaskIdentifier.invalid

    static func during<T: Sendable>(_ work: @MainActor () async throws -> T) async rethrows -> T {
        let awake = AskAwake()
        awake.task = UIApplication.shared.beginBackgroundTask(withName: "Ask") { MainActor.assumeIsolated { awake.end() } }
        // A little longer: what was heard is shown for a moment before it is asked, and an answer has to reach the glasses.
        defer { Task { try? await Task.sleep(for: .seconds(4)); awake.end() } }
        return try await work()
    }

    private func end() {
        guard task != .invalid else { return }
        UIApplication.shared.endBackgroundTask(task)
        task = .invalid
    }
}

/// What went wrong, in the few words the glasses have room for.
enum LensWords {
    static func short(_ error: any Error) -> any Error {
        switch error {
        case let error as AIError: RNLink.Failure(error.lens)
        case RelayError.unreachable: RNLink.Failure("Can't reach your relay.")
        case RelayError.server(502, let words) where words.isEmpty, RelayError.server(503, let words) where words.isEmpty,
             RelayError.server(504, let words) where words.isEmpty: RNLink.Failure("The relay is not answering.")
        default: error
        }
    }
}
