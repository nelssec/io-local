import Foundation

/// What thinks for Lens: the relay on a computer, or this phone (`PhoneBrain`). Both give the same results, so the code which
/// draws cards, sets timers and shows translations is one. The requests are the relay's own, word for word.
protocol LensBrain: Sendable {
    func transcribe(_ audio: Data, type: String) async throws -> String
    /// `talk`: the conversation the question goes on, oldest first, empty when it begins one; nil for a question by itself.
    func ask(_ question: String, talk: [AskTurn]?) async throws -> String
    func proactive(_ audio: Data, meeting: String?, known: Bool, own: String?) async throws -> Relay.Proactive
    func proactiveLater(_ id: String) async throws -> Relay.Proactive
    /// `heard` is told the words of a finished sentence when they are there before their translation.
    func translate(_ audio: Data, _ how: Translating, heard: @escaping @Sendable (String) -> Void) async throws -> Relay.Translation
    func vocabulary() async throws -> [String]
    func saveVocabulary(_ terms: [String]) async throws -> [String]
    func glance() async throws -> GlanceFeed
    func agents() async throws -> [AgentInfo]
    func recent() async throws -> [RecentMeeting]
    func todoDone(_ title: String) async throws
}

extension LensBrain {
    func ask(_ question: String) async throws -> String { try await ask(question, talk: nil) }
}

extension Relay: LensBrain {}

/// How one sentence is to be translated.
struct Translating: Sendable {
    /// The language spoken: "de", "auto", or "de-en" for a conversation both ways.
    var from: String
    /// The sentence is still being said.
    var partial = false
    /// How to say the wearer's own aloud is wanted too.
    var say = false
    /// With `from` "auto", this run of Translate, for which the pair is worked out and kept.
    var session: String?
    /// Where in the sentence the wearer was speaking (`GlassesAudio.ownQuery`).
    var own: String?
    /// For the relay's log: how long this sentence waited to be taken for finished, and how long the
    /// last one's translation took to reach the glasses, in milliseconds.
    var waited: Int?
    var shown: Int?
    /// On this phone alone: what has been listening while the sentence was being said.
    var hearing: LiveHearing?
}

enum Brain {
    /// The one that is set, or nil while there is no relay address and Lens is not set to work on this phone.
    static var current: (any LensBrain)? { BrainMode.isPhone ? PhoneBrain.shared : Relay.current }
}
