import Foundation

/// Following a script by voice: what a recogniser could make of somebody reading aloud, against `ScriptAligner`.
private let speech = """
    Good evening, and thank you all for coming out on a night like this one.

    When we started, there were four of us in a room with one window. We had a kettle, a borrowed table and no idea what we were doing.

    Tonight there are three hundred of you. So first, a few words of thanks. To my wife, who heard every version of this. And to \
    everyone who asked the same question twice, because the second time we listened.

    In 1998 Priya Kowalczyk lent us 1,250 dollars at 21 Garden Street. She never asked for it back, and we never forgot the \
    kindness of a stranger on a cold morning in February.
    """

@MainActor private struct Reader {
    var aligner: ScriptAligner
    let words: [String]
    var clock = 0.0
    var places: [Int] = []
    private var said: [String] = []

    init(_ text: String = speech, language: String = "en-US") {
        words = ScriptAligner.words(of: Array(text.utf8))
        aligner = ScriptAligner(words: words, language: language)
    }

    var at: Int { aligner.position }

    /// Said a word at a time, each shown as it is made out, and settled at the end. As fast as 130 words a minute.
    mutating func say(_ text: some Sequence<String>, settle: Bool = true) {
        for word in text {
            said.append(word)
            clock += 60 / 130.0
            _ = aligner.hear(said.joined(separator: " "), settled: false, at: clock)
            places.append(at)
        }
        if settle { self.settle() }
    }

    mutating func say(_ text: String) { say(text.split(separator: " ").map(String.init)) }
    mutating func read(_ range: Range<Int>) { say(words[range].map(Self.bare)) }

    /// The recogniser thinks again: this is what it has now.
    mutating func revise(_ text: String) {
        said = text.split(separator: " ").map(String.init)
        _ = aligner.hear(text, settled: false, at: clock)
        places.append(at)
    }

    mutating func settle() {
        _ = aligner.hear(said.joined(separator: " "), settled: true, at: clock)
        said = []
        places.append(at)
    }

    /// As recognisers write: no punctuation to speak of.
    static func bare(_ word: String) -> String { word.trimmingCharacters(in: .punctuationCharacters).lowercased() }

    func find(_ word: String) -> Int { words.firstIndex { Self.bare($0) == word.lowercased() }! }

    func never(back from: Int = 0) throws {
        for (one, next) in zip(places[from...], places[from...].dropFirst()) { try expect(next >= one, "went back from \(one) to \(next): \(places)") }
    }
}

@MainActor func followTests() async {
    await test("following: a clean reading is followed word by word to the end, and never goes back") {
        var reader = Reader()
        reader.read(0..<reader.words.count)
        try reader.never()
        try same(reader.at, reader.words.count)
        for (said, place) in reader.places.enumerated() where said > 2 && said < reader.words.count { try expect(abs(place - said - 1) <= 2, "after \(said + 1) words it is at \(place)") }
        try expect((110...150).contains(reader.aligner.pace ?? 0), "the pace: \(reader.aligner.pace ?? 0)")
    }

    await test("following: a sentence left out is caught up with within six words") {
        var reader = Reader()
        let from = reader.find("we"), to = reader.find("tonight")
        reader.read(0..<(from + 12))
        let before = reader.places.count
        reader.read(to..<(to + 9))
        try same(reader.at, to + 9)
        let caught = reader.places[before...].firstIndex { $0 > to }! - before + 1
        try expect(caught <= 6, "after \(caught) words")
        try reader.never()
        // A longer way, past the usual window: slower, but it gets there.
        var far = Reader()
        far.read(0..<8)
        let last = far.find("she")
        try expect(last - 8 > ScriptAligner.Limits.window, "not far")
        far.read(last..<(last + 16))
        try same(far.at, last + 16)
    }

    await test("following: fifteen words of the wearer's own move it hardly at all, and it goes on after them") {
        for own in ["by the way does anybody know whose car is parked across the gate out there tonight",
                    "sorry I have to say the coffee in this place is a lot better than it was",
                    "and you know what that reminds me of the time we all went to the lake in"] {
            for stop in [5, 15, 24, 33, 44, 60] {
                var reader = Reader()
                reader.read(0..<stop)
                let here = reader.at
                try expect(abs(here - stop) <= 1, "at \(here), not \(stop)")
                let before = reader.places.count
                reader.say(own)
                try expect(reader.places[before...].allSatisfy { $0 >= here && $0 <= here + 3 }, "from \(here): \(reader.places[before...])")
                reader.read(stop..<(stop + 6))
                try same(reader.at, stop + 6, own)
            }
        }
    }

    await test("following: a line read again is gone back to, and a few words said twice are not") {
        var reader = Reader()
        let here = reader.find("doing") + 1
        reader.read(0..<here)
        let line = here - 13
        reader.read(line..<here)
        try expect(reader.places.suffix(14).min()! < here - 6, "it stayed: \(reader.places.suffix(14))")
        try same(reader.at, here)
        reader.read(here..<(here + 5))
        try same(reader.at, here + 5)
        // A stumble.
        var other = Reader()
        let had = other.find("had")
        other.read(0..<(had + 2))
        other.say("we had a we had a kettle a")
        other.say("a borrowed um borrowed table and no")
        try other.never()
        try same(other.at, other.find("no") + 1)
    }

    await test("following: what the recogniser takes back and hears otherwise does not move it to and fro") {
        var reader = Reader()
        reader.revise("good")
        reader.revise("good even")
        reader.revise("good evening and")
        reader.revise("could evening and thank")
        reader.revise("good evening and thank you all")
        reader.revise("good evening and thanks")
        reader.revise("good evening and thank you")
        reader.revise("good evening and thank you all four")
        reader.revise("good evening and thank you all for coming out")
        reader.revise("good evening")
        reader.revise("good evening and thank you all for coming out on a night")
        try reader.never()
        try same(reader.at, reader.find("night") + 1)
        // Settled, and then given in the next stretch from nothing again.
        reader.settle()
        reader.revise("like")
        reader.revise("like this one when we")
        reader.revise("like this one when we started")
        try reader.never()
        try same(reader.at, reader.find("started") + 1)
    }

    await test("following: numbers and names the recogniser gets wrong are passed by") {
        for heard in ["In nineteen ninety eight pre a call check lent us one thousand two hundred and fifty dollars at twenty one garden street she never asked",
                      "in 1998 Prayer Kovalchik lent us $1250 at 21 garden street she never asked",
                      "in 98 Maria lent us twelve fifty at Garden Street she never asked"] {
            var reader = Reader()
            let from = reader.find("in", after: reader.find("listened"))
            reader.aligner.move(to: from)
            reader.say(heard)
            try same(reader.at, reader.find("asked", after: from) + 1, heard)
            try reader.never()
        }
        var reader = Reader("We need twenty-five chairs, 3.5 tables & everyone's help by 10:30 on the 21st -- well-known facts.")
        reader.say("we need 25 chairs three point five tables and every ones help by ten thirty on the twenty first well known facts")
        try same(reader.at, reader.words.count)
    }

    await test("following: a phrase that is in the script twice") {
        let text = """
            We will build it here. We will build it together, with our own hands and our own time, whatever the winter brings and whoever comes to help. \
            And when it stands, we will remember that nobody believed us. We will build it here. We will build it again if we have to, because this is home.
            """
        // Read through, each time is its own.
        var reader = Reader(text)
        reader.read(0..<reader.words.count)
        try reader.never()
        for (said, place) in reader.places.enumerated() where said > 2 && said < reader.words.count { try expect(abs(place - said - 1) <= 2, "after \(said + 1) words it is at \(place)") }
        // Said in between, with one behind and one ahead alike: it waits for the word that tells them apart.
        var other = Reader(text)
        let middle = other.find("winter")
        other.read(0..<middle)
        let before = other.places.count
        other.say("we will build it")
        try expect(other.places[before...].allSatisfy { abs($0 - middle) <= 1 }, "\(other.places[before...])")
        other.say("again if we have")
        try same(other.at, other.find("again") + 4)
    }

    await test("following: silence, other talk and other languages move nothing") {
        var reader = Reader()
        reader.read(0..<20)
        let here = reader.at
        for text in ["", "   ", "\u{2026}", "\u{1F600}"] { try same(reader.aligner.hear(text, settled: false, at: 100), .nothing) }
        reader.say("ich wei\u{DF} nicht was soll es bedeuten dass ich so traurig bin")
        reader.say("the of and to a in is it you that he was for on are with as")
        try expect(reader.at - here <= 2, "\(here) to \(reader.at)")
        var none = ScriptAligner(words: [], language: "en-US")
        try same(none.hear("hello there", settled: true, at: 0), .nothing)
        var signs = ScriptAligner(words: ["--", "\u{2026}"], language: "en-US")
        try same(signs.hear("hello there", settled: true, at: 0), .nothing)
    }

    await test("following: moved by hand, it goes on from there and not from what was said before") {
        var reader = Reader()
        reader.say(reader.words[0..<30].map(Reader.bare), settle: false)
        reader.aligner.move(to: 14)
        try same(reader.at, 14)
        // The recogniser goes on with the same stretch.
        reader.say(["when"], settle: false)
        try expect(reader.at <= 15, "\(reader.at)")
        reader.say(reader.words[15..<20].map(Reader.bare))
        try same(reader.at, 20)
        reader.aligner.move(to: 9_999)
        try same(reader.at, reader.words.count)
        reader.aligner.move(to: 0)
        reader.read(0..<5)
        try same(reader.at, 5)
    }

    await test("following line by line: one last word not made out counts, a pause or other talk does not") {
        func due(_ heard: [(text: String, fits: Bool, settled: Bool)]) -> Bool {
            var last = LastWord()
            for (at, one) in heard.enumerated() { last.heard(one.text, fits: one.fits, settled: one.settled, at: Double(at) * 0.4) }
            let end = Double(heard.count - 1) * 0.4
            guard last.due(at: end + 5) else { return false }
            let soon = last.due(at: end)
            last.told()
            return !soon && !last.due(at: end + 9)
        }
        try expect(due([("thank you", true, false), ("thank you ball", false, false)]), "the last word wrong")
        try expect(due([("thank you", true, true), ("ball", false, false)]), "in the next stretch")
        try expect(due([("thank you", true, false), ("thank you ball", false, false), ("Thank you, ball.", false, true)]), "settled")
        try expect(!due([("thank you", true, false)]), "a pause")
        try expect(!due([("thank you", true, false), ("Thank you.", false, true)]), "a pause, settled")
        try expect(!due([("thank you", true, false), ("thank you by", false, false), ("thank you by the way", false, false)]), "other talk")
        try expect(!due([("hello", false, false)]), "nothing before it")
        try expect(!due([("thank you", true, false), ("thank you ball", false, false), ("thank you all", true, false)]), "made out after all")
    }

    await test("following: accents, other languages, and scripts whose words cannot be counted") {
        var reader = Reader("Sch\u{F6}nen guten Abend. Wir haben 25 St\u{FC}hle f\u{FC}r unsere G\u{E4}ste, und \u{FC}ber 1.000 Freunde.", language: "de-DE")
        reader.say("schonen guten Abend wir haben f\u{FC}nfundzwanzig St\u{FC}hle fur unsere Gaste und \u{FC}ber tausend Freunde")
        try same(reader.at, reader.words.count)
        try expect(!ScriptAligner.canFollow(["\u{4ECA}\u{65E5}\u{306F}\u{3001}\u{304A}\u{96C6}\u{307E}\u{308A}\u{3044}\u{305F}\u{3060}\u{304D}\u{3001}\u{3042}\u{308A}\u{304C}\u{3068}\u{3046}\u{3054}\u{3056}\u{3044}\u{307E}\u{3059}\u{3002}"]) && !ScriptAligner.canFollow([]), "words without spaces")
        try expect(ScriptAligner.canFollow(reader.words), "German")
        try same(ScriptAligner.names(in: Reader().words), ["Priya", "Kowalczyk", "Garden", "Street", "February"])
        // Split as the firmware splits them.
        try same(ScriptAligner.words(of: Array(" a\tb\n\nc\u{A0}d  -- e\r\n".utf8)), ["a", "b", "c\u{A0}d", "--", "e"])
    }

    await test("following: the longest script takes no time worth counting") {
        let words = (0..<2600).map { "word\($0 % 700)x" }
        var aligner = ScriptAligner(words: words, language: "en-US")
        let began = Date()
        for at in 0..<200 { _ = aligner.hear(words[max(0, at - 10)...at].joined(separator: " "), settled: false, at: Double(at)) }
        let each = Date().timeIntervalSince(began) / 200 * 1000
        log(String(format: "     %.2f ms for each word heard", each))
        try expect(each < 20, "\(each) ms")
    }

    guard #available(macOS 26, *), await englishIsHere() else { return log("SKIPPED following Apple's recogniser: no English model on this Mac") }

    /// Reads 25 seconds of the passage at the speed it is said, and tells how long after each word the place was past it.
    func passage(quick: Bool) async throws -> [Double] {
        let words = ScriptAligner.words(of: Array(try String(contentsOfFile: "OnPhoneHarness/passage.txt", encoding: .utf8).utf8))
        var aligner = ScriptAligner(words: words, language: "en-US")
        var gate = SilenceGate()
        gate.after = Int(2.5 * Double(SilenceGate.rate))
        let chain = SpeechChain(try await OnPhoneSpeech.recogniser(for: "en-US", quick: quick), gate: gate)
        let events = try await chain.start(language: "en-US", vocabulary: ScriptAligner.names(in: words))
        let clip = Toy.hush(1) + Array(try Spoken.sound("passage").prefix(16_000 * 25)) + Toy.hush(3)
        let began = Date()
        let feeding = Task.detached {
            // In quarters of a second, as the glasses send it.
            for at in stride(from: 0, to: clip.count, by: 4000) {
                try? await Task.sleep(for: .seconds(max(began.addingTimeInterval(Double(at + 4000) / 16_000).timeIntervalSinceNow, 0)))
                chain.feed(Array(clip[at..<min(at + 4000, clip.count)]))
            }
            await chain.finish()
        }
        var moves: [(at: Double, place: Int)] = [(0, 0)], said: [HeardWord] = []
        for await event in events {
            let (line, settled) = switch event { case .partial(let line): (line, false); case .final(let line): (line, true); case .failed(let why): throw why }
            let now = Date().timeIntervalSince(began)
            _ = aligner.hear(line.text, settled: settled, at: now)
            if settled { said += line.words }
            if aligner.position != moves.last!.place { moves.append((now, aligner.position)) }
        }
        await feeding.value
        for (one, next) in zip(moves, moves.dropFirst()) { try expect(next.place >= one.place, "from \(one) to \(next)") }
        try expect(aligner.position > 55, "it got to word \(aligner.position)")
        // When each word was said: the settled words have their times.
        var truth = ScriptAligner(words: words, language: "en-US")
        var late: [Double] = []
        for word in said {
            let was = truth.position
            _ = truth.hear(word.text, settled: true, at: word.end)
            guard truth.position > was, let past = moves.first(where: { $0.place >= truth.position }) else { continue }
            late.append(past.at - word.end)
        }
        late.sort()
        // Line by line the glasses are sent each new place, looked at every 150 ms and no sooner than a third of a second after the last (`FollowPace`).
        var sent = 0, told = (at: -1.0, place: 0)
        for clock in stride(from: 0, to: 25, by: 0.15) {
            let place = moves.last { $0.at <= clock }!.place
            if place != told.place, clock - told.at >= 1.0 / 3 { (sent, told) = (sent + 1, (clock, place)) }
        }
        log("     \(sent * 60 / 25) messages a minute to the glasses")
        let gaps = zip(moves.dropFirst(), moves.dropFirst(2)).map { $1.at - $0.at }.sorted()
        try expect(late.count > 30 && gaps.count > 5, "\(late.count) words timed, \(gaps.count) moves")
        log(String(format: "     %@: word %d in 25 s, %d moves; behind the voice by %.2f s in the middle, %.2f s for nine of ten; between moves %.2f s in the middle, %.2f s at most; %d words a minute",
                   quick ? "quick" : "usual", aligner.position, moves.count - 1, late[late.count / 2], late[late.count * 9 / 10], gaps[gaps.count / 2], gaps.last!, aligner.pace ?? 0))
        return late
    }

    await test("following: a passage read by the Mac's voice into a file, through Apple's recogniser, at the speed it is said") {
        _ = try await passage(quick: false)
        let late = try await passage(quick: true)
        try expect(late[late.count / 2] < 2.5, "too late to follow: \(late[late.count / 2])")
    }
}

private extension Reader {
    func find(_ word: String, after: Int) -> Int { words[(after + 1)...].firstIndex { Self.bare($0) == word.lowercased() }! }
}
