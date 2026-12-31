import Foundation

/// How taking down one spoken prompt is getting on, for the glasses to say.
enum Hearing: Sendable, Equatable {
    /// The glasses' microphone is open: what is said from now on is heard.
    case open
    /// The speaker has finished, and it is being turned into text.
    case over
}

/// When one prompt spoken to the glasses has ended, looked at about ten times a second.
///
/// The glasses send sound only while somebody speaks, and a second and a half after that
/// (`TAIL_FRAMES` in `mic_stream.rs`): a silence longer than that is never heard here, it is only
/// that nothing more comes. So a prompt ends at a pause that was heard, or where the sound stops.
struct SpokenPrompt {
    /// A pause this long ends what is being said, in seconds of sound.
    static let pause = 1.3
    /// So does nothing more coming for this long, when it had already gone quiet.
    static let ended = (quiet: 0.6, still: 0.7)
    /// The link has stopped in the middle of a word: what there is of it is taken.
    static let stalled = 4.0
    /// Nobody has said anything, counted from when the microphone was open.
    static let nobody = 8.0
    static let longest = 40.0
    /// How long the glasses are given to open their microphone.
    static let opening = 6.0

    enum State: Sendable, Equatable { case opening, listening, said, nobody, closed }

    /// The longest it may run, counted from when the microphone was open.
    var most = SpokenPrompt.longest

    private var openAt: Double?
    private var held = 0.0
    private var cameAt = 0.0

    /// `at` is seconds since listening was asked for; `capturing` what the glasses last said of
    /// their microphone; the rest is `LiveMicrophone.Moment`.
    mutating func look(at: Double, capturing: Bool, spoke: Bool, seconds: Double, quiet: Double) -> State {
        guard let openAt = openAt ?? (capturing || spoke ? at : nil) else { return at >= Self.opening ? .closed : .opening }
        self.openAt = openAt
        guard spoke else { return at - openAt >= Self.nobody ? .nobody : .listening }
        if seconds != held { (held, cameAt) = (seconds, at) }
        let still = at - cameAt
        let over = quiet >= Self.pause || (quiet >= Self.ended.quiet && still >= Self.ended.still) || still >= Self.stalled || at - openAt >= most
        return over ? .said : .listening
    }

    /// Nobody spoke. After an answer that is not worth a word.
    struct Nobody: LocalizedError, Sendable {
        var errorDescription: String? { "I heard nobody speak. Press to try again." }
    }

    /// Why the glasses do not listen, from their own word for it (`GlassesAudio.Status.why`).
    static func closed(_ why: String?) -> RNLink.Failure {
        let words = switch why {
        case "folded", "still": "The glasses are resting. Put them on, then press again."
        case "update": "The glasses are updating. Try again after that."
        case "measuring": "The glasses are measuring your voice and do not listen until that ends."
        case "early": "The glasses have just started. Try again in a minute."
        default: "The glasses' microphone did not start. Press to try again."
        }
        return RNLink.Failure(words)
    }
}
