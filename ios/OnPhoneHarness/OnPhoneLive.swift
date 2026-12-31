import Foundation

/// Translate without a relay, listening while a sentence is being said (`LiveHearing`): with the toy recogniser of the chain tests,
/// which hears exactly the sound it was given.
@MainActor func liveHearingTests() async {
    struct Words: PhoneTranslating {
        func state(from: String, to: String) async -> PhoneTranslation.State { from == "de" && to == "en" ? .ready : .none }
        func translate(_ text: String, from: String, to: String) async throws -> String { "<\(text)>" }
    }
    final class Told: @unchecked Sendable {
        private let lock = NSLock()
        private var lines: [String] = []
        func add(_ line: String) { lock.withLock { lines.append(line) } }
        var all: [String] { lock.withLock { lines } }
    }
    func bench(_ ears: ToyRecogniser, live: LiveTurn = LiveTurn()) -> PhoneMind {
        PhoneMind(.init(recogniser: { _ in ears }, ai: { PhoneFirst() }, translation: Words(), settings: { .init() }, day: { .init() },
                        languages: { [.init(id: "de-DE", state: .ready, dictation: false), .init(id: "en-US", state: .ready, dictation: false)] }, live: live))
    }
    func sentence(_ sound: [Int16]) -> HeardSentence { HeardSentence(number: 1, samples: sound, began: Date()) }
    /// Waits until it is so, for ten seconds at most: a busy Mac takes its time.
    func until(_ so: () -> Bool) async throws {
        for _ in 0..<1000 where !so() { try await Task.sleep(for: .milliseconds(10)) }
        try expect(so(), "it never came to that")
    }
    let sound = Toy.say(0..<6), whole = "alpha bravo charlie delta echo foxtrot"
    let (loud, far) = ("100." + String(repeating: "f", count: 25), "100." + String(repeating: "0", count: 25))

    await test("words come while the sentence is being said, and what is left at its end is only the last of it") {
        let ears = ToyRecogniser(), told = Told(), live = LiveTurn()
        let mind = bench(ears, live: live)
        guard let hearing = await mind.listen(.init(from: "de"), own: nil, words: { told.add($0) }) else { throw Wrong(what: "not listening") }
        try same(hearing.language, "de-DE")
        try expect(live.busy, "kept sound does not make way")
        // As the microphone is looked at: a tenth of a second at a time.
        // Until the recogniser is there the sound is kept and given to it in one piece, so it has to have the first before more comes.
        var ear = Toy.Ear()
        for end in stride(from: 1600, through: sound.count * 2 / 3, by: 1600) {
            let more = Array(sound[hearing.taken..<end])
            hearing.feed(more)
            ear.take(more)
            if end == 1600 { try await until { ears.samples == 1600 } }
        }
        // All that was fed has come back, so nothing of it is told later, when the count is taken.
        let far = HeardLine(words: ear.all).text
        try expect(far.hasPrefix("alpha bravo charlie"), far)
        try await until { told.all.last == far }
        try same(told.all.first, "al-")
        try expect(zip(told.all, told.all.dropFirst()).allSatisfy { $0 != $1 }, "the same words told twice")
        // So far in English, by the phone, and recognised no second time.
        let draft = try await mind.translate(sentence(Array(sound[0..<hearing.taken])), .init(from: "de", partial: true), hearing: hearing)
        try expect(draft["english"]?.string?.hasPrefix("<alpha bravo charlie") == true, "\(draft)")
        let before = told.all.count, early = Told()
        let made = try await mind.translate(sentence(sound), .init(from: "de", timed: true), hearing: hearing, heard: { early.add($0) })
        try same([made["heard"], made["english"]], [.string(whole), .string("<\(whole)>")])
        try same(early.all, [whole], "the words, before their translation")
        try expect((made["ms"]?["heard"]?.int ?? -1) >= 0 && (made["ms"]?["translated"]?.int ?? -1) >= 0, "\(made)")
        try same([ears.sessions, ears.samples], [1, sound.count], "sessions and sound given")
        try same(told.all.count, before, "told after the end")
        try await until { !live.busy }
    }

    await test("listening that breaks off or hangs costs nothing: the sentence is heard again whole") {
        for ears in [ToyRecogniser(breaks: [1: 8000]), ToyRecogniser(mute: [1])] {
            let mind = bench(ears)
            guard let hearing = await mind.listen(.init(from: "de"), own: nil, words: { _ in }) else { throw Wrong(what: "not listening") }
            hearing.feed(Array(sound[0..<16_000]))
            try same(try await mind.translate(sentence(sound), .init(from: "de"), hearing: hearing)["heard"], .string(whole))
            try same(ears.sessions, 2)
        }
        let ears = ToyRecogniser(hangs: [1]), parts = PhoneMind.Parts(recogniser: { _ in ears }, ai: { PhoneFirst() }, translation: Words(), settings: { .init() }, day: { .init() })
        let stuck = LiveHearing("de-DE", parts, patience: .milliseconds(100)) { _ in }
        try expect(await stuck.finish(sound) == nil, "words from one that hung")
        try expect(!parts.live.busy, "still in the way of kept sound")
    }

    await test("in a conversation the language is taken from whose voice it is, and nothing is guessed") {
        let mind = bench(ToyRecogniser())
        func language(_ from: String, _ own: String?) async -> String? {
            let made = await mind.listen(.init(from: from, session: "a"), own: own, words: { _ in })
            made?.cancel()
            return made?.language
        }
        try same([await language("de-en", loud), await language("de-en", far), await language("de-en", nil), await language("de-en", "8.ff")], ["en-US", "de-DE", nil, nil])
        try same([await language("auto", loud), await language("auto", far), await language("auto", nil)], ["en-US", nil, nil], "before their language is known")
        try same(await language("de", nil), "de-DE")
    }
}
