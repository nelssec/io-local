import Foundation

/// The briefing, the evening summary, the nudge and the card before a meeting with no relay. The cases of the rules are the relay's own
/// (relay/test/ahead.test.mjs), with made-up days.

private let here = Calendar.current
private func at(_ day: Int, _ hour: Int, _ minute: Int = 0) -> Date { here.date(from: DateComponents(year: 2026, month: 3, day: day, hour: hour, minute: minute))! }
private func key(_ day: Int) -> String { String(format: "2026-03-%02d", day) }
private let vendor = "Sign the vendor contract with Northwind before the ninth of January, because legal will not let anything ship without it and Dana is waiting"

private final class Now: @unchecked Sendable {
    private let lock = NSLock()
    private var kept: Date
    init(_ date: Date) { kept = date }
    var date: Date {
        get { lock.withLock { kept } }
        set { lock.withLock { kept = newValue } }
    }
}

private final class Switch: @unchecked Sendable {
    private let lock = NSLock()
    private var on = true
    var value: Bool {
        get { lock.withLock { on } }
        set { lock.withLock { on = newValue } }
    }
}

private struct Desk {
    let folder = FileManager.default.temporaryDirectory.appendingPathComponent("ahead-\(UUID().uuidString)")
    let now: Now
    let words = Switch()
    let text: KeptText
    let store: DayStore
    let mind: PhoneAhead

    init(_ date: Date, day: PhoneDay = .init(), done: [(title: String, at: Date)] = [], ai: PhoneFirst = PhoneFirst(account: client())) throws {
        let now = Now(date), words = words, text = try KeptText(folder: folder)
        (self.now, self.text, store) = (now, text, DayStore(folder: folder))
        mind = PhoneAhead(.init(ai: { ai }, settings: { .init(words: words.value, terms: ["Northwind"]) }, day: { day },
                                heard: { try text.lines(from: $0, to: $1) }, done: { done }, store: store, now: { now.date }))
    }

    func hear(_ day: Int, _ hour: Int, _ count: Int = 12) throws {
        for one in 0..<count { try text.add(.init(at: at(day, hour, one), text: "marker line \(one) about the vendor contract and the demo units")) }
    }
    func keep(_ days: DayNotes...) throws { try store.change { $0.days += days } }
}

private let wrote: JSONValue = [
    "gist": ["You settled the pilot.", "The contract still waits for legal.", "A third that is one too many."],
    "mine": [["task": "Order the demo units", "due": "", "from": "Dana"]], "others": [["who": "Dana", "task": "Chase the hardware quote", "due": "Friday"]],
    "decisions": ["The pilot starts with twelve units"], "dates": [["what": "Pilot review", "when": "March 20"]],
    "necessary": [["what": "Get the vendor contract signed", "when": "January 9"]], "people": [["name": "Dana", "note": "Driving the contract"]],
]

@MainActor func aheadTests() async {
    await test("ahead: a line fits the lens in bytes, and a job told twice is one") {
        try same(AheadRules.fit("Call Dana", .shared), "Call Dana")
        let accented = String(repeating: "R\u{E9}server le caf\u{E9} pr\u{E9}f\u{E9}r\u{E9} de Zo\u{EB} pr\u{E8}s de la gare, d\u{E9}j\u{E0} not\u{E9}, ", count: 3)
        for line in [vendor, accented] {
            let made = AheadRules.fit(line, .shared)
            try expect(made.utf8.count <= 120 && made.utf8.count > 40, "\(made.utf8.count) bytes: \(made)")
        }
        try expect(AheadRules.sameJob("Book the venue for the offsite", "Book the offsite venue"), "told in another order")
        try expect(!AheadRules.sameJob("Call the plumber", "Call the dentist"), "two calls are not one")
        try expect(AheadRules.sameJob("Passport", "Renew the passport"), "one word and nearly nothing else")
        try expect(!AheadRules.sameJob("Passport", "Renew the passport before the Lisbon flight"), "one word of many")
    }

    await test("ahead: what is still open is a day old, not done, not answered, and dated from its first telling") {
        let days = [
            DayNotes(day: key(11), mine: [.init(task: "Order the demo units")]),
            DayNotes(day: key(9), mine: [.init(task: "Send Sam the capacity numbers", due: "Monday", from: "sam"), .init(task: "Book the venue for the offsite")],
                     necessary: [.init(what: "Get the vendor contract signed")], people: [.init(name: "Sam")]),
            DayNotes(day: key(7), mine: [.init(task: "Renew the passport"), .init(task: "Send the capacity numbers to Sam")]),
        ]
        let now = at(12, 10)
        let done = [(title: "Book the offsite venue", at: at(11, 9))]
        let open = AheadRules.open(days, done: done, settled: [:], now: now, most: .max)
        try same(open.map(\.text), ["Send Sam the capacity numbers", "Get the vendor contract signed", "Renew the passport"])
        try same(open[0].since, at(7, 0))
        try same(open[0].who, "Sam")
        func left(_ action: AheadRules.Settled.Action, _ when: Date) -> Int {
            AheadRules.open(days, done: done, settled: ["x": .init(action: action, at: when, text: "Renew the passport")], now: now, most: .max).count
        }
        try same([left(.done, at(8, 9)), left(.drop, at(8, 9)), left(.later, at(12, 9)), left(.later, at(11, 9))], [2, 2, 2, 3])
    }

    await test("briefing: with nothing written up it is made of Reminders, the calendar and the weather, and nothing is sent") {
        Stub.lay()
        let iso = { (date: Date) in JSONValue.string(PhoneMind.stamp(date)) }
        let day = PhoneDay(weather: .init(temperature: 61, unit: "F", condition: "Clear", at: at(12, 7)),
                           events: [.init(title: "Lunch", start: at(12, 12), end: at(12, 13)), .init(title: "Stand-up", start: at(12, 9, 30), end: at(12, 10)), .init(title: "Fair", start: at(13, 9), end: at(13, 10))],
                           reminders: [["title": "Pay rent", "due": iso(at(10, 9))], ["title": "Call Ann", "due": iso(at(12, 16))], ["title": "Milk", "due": .null], ["title": "Next week", "due": iso(at(19, 9))]])
        let desk = try Desk(at(12, 7), day: day)
        desk.words.value = false
        try desk.hear(11, 10)
        try same(await desk.mind.briefing().lines, ["Pay rent \u{B7} overdue 1d", "Call Ann \u{B7} 4:00 PM", "First: Stand-up \u{B7} 9:30 AM", "61\u{B0}F Clear"])
        try same(Stub.asked.count, 0, "something was sent with the switch off")
        // The same all day.
        desk.now.date = at(12, 11)
        try same(await desk.mind.briefing().lines.count, 4)
        try same(await desk.mind.briefing().at, at(12, 7))
    }

    await test("briefing: yesterday is written up once, with the switch on, and what is due goes between it") {
        Stub.play { _ in .json(Say.claude(wrote.text)) }
        let desk = try Desk(at(12, 7), day: .init(reminders: [["title": "Pay rent", "due": .string(PhoneMind.stamp(at(12, 9)))], ["title": "Order demo units", "due": .string(PhoneMind.stamp(at(12, 10)))]]))
        try desk.hear(11, 10)
        try desk.hear(12, 6)
        try same(await desk.mind.briefing().lines, ["Pay rent \u{B7} 9:00 AM", "Get the vendor contract signed (January 9)", "Order demo units \u{B7} 10:00 AM"])
        try same(Stub.asked.count, 1)
        let body = Stub.asked[0].body
        try expect(body.text.contains("[10:00] marker line 0"), "the text was not sent")
        try expect(!body.text.contains("[06:"), "today's text went along")
        try expect(!body.text.contains("Pay rent"), "Reminders were sent")
        _ = await desk.mind.briefing()
        await desk.mind.keepUp()
        try same(Stub.asked.count, 1, "written up again")
        // A good deal more of yesterday came late, from the glasses.
        try desk.hear(11, 15, 25)
        desk.now.date = at(12, 8)
        await desk.mind.keepUp()
        try same(Stub.asked.count, 2, "what came late is not in it")
        try same(try desk.store.now.days.count, 1)
    }

    await test("a day that cannot be written up is tried again later, and the briefing comes without it") {
        Stub.play { _ in .json(["type": "error", "error": ["type": "invalid_request_error", "message": "x"]], 400) }
        let desk = try Desk(at(12, 7), day: .init(events: [.init(title: "Lunch", start: at(12, 12), end: at(12, 13))]))
        try desk.hear(11, 10)
        try same(await desk.mind.briefing().lines, ["First: Lunch \u{B7} 12:00 PM"])
        let tried = Stub.asked.count
        await desk.mind.keepUp()
        try same(Stub.asked.count, tried, "asked again at once")
        Stub.play { _ in .json(Say.claude(wrote.text)) }
        desk.now.date = at(12, 8)
        try same(await desk.mind.briefing().lines.first, "Get the vendor contract signed (January 9)")
        // Apple's model is never given a day.
        Stub.lay()
        let phone = FakePhone()
        let bare = try Desk(at(12, 7), ai: PhoneFirst(phone: phone))
        try bare.hear(11, 10)
        try same(await bare.mind.briefing().lines, [])
        try same(phone.asked.count, 0)
    }

    await test("evening: promises, what was promised, decisions, dates, two lines on the day, and tomorrow") {
        Stub.play { _ in .json(Say.claude(wrote.text)) }
        let desk = try Desk(at(12, 20), day: .init(events: [.init(title: "Lunch", start: at(13, 12), end: at(13, 13))], reminders: [["title": "Pay rent", "due": .string(PhoneMind.stamp(at(12, 9)))]]))
        try desk.hear(12, 10)
        let made = await desk.mind.evening()
        try same(made.lines, ["You said: Order the demo units", "Dana said: Chase the hardware quote (Friday)", "Decided: The pilot starts with twelve units", "March 20: Pilot review",
                              "You settled the pilot.", "The contract still waits for legal.", "Still to do: Pay rent", "Tomorrow: Lunch \u{B7} 12:00 PM"])
        _ = await desk.mind.evening()
        _ = await desk.mind.evening(again: true)
        try same(Stub.asked.count, 1, "the same text was sent twice")
        try same(await desk.mind.lastEvening, made)
        // Deleting the text takes this along.
        try await desk.mind.forget()
        try expect(await desk.mind.lastEvening == nil, "it is still there")
        try expect(try desk.store.now.days.isEmpty, "the notes are still there")
    }

    await test("a long day goes in parts that are put together, and what is too long is said to be cut") {
        Stub.play { _ in .json(Say.claude(wrote.text)) }
        let long = String(repeating: "word ", count: 400)
        let lines = (0..<50).map { KeptText.Line(at: at(11, 9, $0), text: long) }
        let writer = DayWriter(ai: PhoneFirst(account: client()), rules: .shared)
        let notes = try await writer.write(key(11), lines, now: at(12, 7))
        try same(Stub.asked.count, 4)
        try expect(!notes.part, "cut")
        try expect(Stub.asked.last!.body.text.contains("Part 3:"), "not put together")
        try same(DayWriter.cut((0..<200).map { "\($0) " + long }).joined(separator: "\n").components(separatedBy: "\n").count, 200, "lines were lost")
        try expect(try await writer.write(key(11), lines + lines + lines, now: at(12, 7)).part, "not said to be cut")
    }

    await test("nudges: three at most, answered with done, later or drop") {
        Stub.lay()
        let desk = try Desk(at(12, 10))
        try desk.keep(DayNotes(day: key(9), mine: ["Renew the passport", "Return the borrowed projector", "Book flights", "Paint the fence"].map { .init(task: $0) }))
        var open = await desk.mind.open()
        try same(open.map(\.text), ["Renew the passport", "Return the borrowed projector", "Book flights"])
        try same(try await desk.mind.settle(open[0].id, .done), "Renew the passport")
        try same(try await desk.mind.settle(open[1].id, .later), "Return the borrowed projector")
        try expect(try await desk.mind.settle(open[0].id, .done) == nil, "answered twice")
        open = await desk.mind.open()
        try same(open.map(\.text), ["Book flights", "Paint the fence"])
        desk.now.date = at(13, 11)
        try same(await desk.mind.open().map(\.text), ["Return the borrowed projector", "Book flights", "Paint the fence"])
        // Told a fortnight ago, it is let be.
        desk.now.date = at(25, 11)
        try same(await desk.mind.open().count, 0)
        try same(Stub.asked.count, 0)
    }

    await test("before a meeting: who, where, and what was kept of them; nothing for an entry with nobody and nothing") {
        let desk = try Desk(at(12, 10))
        try desk.keep(DayNotes(day: key(9), mine: [.init(task: "Send the numbers", due: "Monday", from: "Sam Reed")], others: [.init(who: "Dana", task: "Chase the hardware quote")],
                               decisions: ["Launch planning: the pilot starts with twelve units", "The dog is called Rex"], people: [.init(name: "Samuel", note: "somebody else")]))
        try same(await desk.mind.before("Launch planning", people: ["Sam Reed", "Dana Cole", "x@example.com"], place: "Room 4"),
                 ["With Sam Reed, Dana Cole and 1 more", "At Room 4", "Mar 9: decided, Launch planning: the pilot starts with twelve units", "You said: Send the numbers (Monday)", "Dana said: Chase the hardware quote"])
        try same(await desk.mind.before("Weekly sync", people: [], place: "https://example.com/call"), [])
        try same(await desk.mind.before("Dentist", people: [], place: "Main Street 3"), [])
        try same(await desk.mind.before("Weekly sync", people: ["a@example.com", "b@example.com"], place: "https://example.com/call"), ["With 2 others"])
        try same(AheadRules.before("Budget round two", people: [], place: nil, days: [], past: [.init(day: key(2), title: "Budget round two", lines: ["Decided: ten percent less"])]), ["Decided: ten percent less"])
    }
}

// MARK: Any language

private final class Tongues: Recogniser, @unchecked Sendable {
    let longest = 300.0
    private let lock = NSLock()
    private var kept: [String] = []
    /// By language, what it makes of the sound that begins with that number.
    let said: [Int16: [String: (String, Double)]]
    init(_ said: [Int16: [String: (String, Double)]]) { self.said = said }
    var asked: [String] {
        get { lock.withLock { kept } }
        set { lock.withLock { kept = newValue } }
    }
    func session(language: String, vocabulary: [String]) async throws -> any RecogniserSession {
        lock.withLock { kept.append(language) }
        return Session(said.compactMapValues { $0[language] })
    }
    private final class Session: RecogniserSession, @unchecked Sendable {
        let results: AsyncThrowingStream<Recognised, any Error>
        private let out: AsyncThrowingStream<Recognised, any Error>.Continuation
        private let said: [Int16: (String, Double)]
        init(_ said: [Int16: (String, Double)]) {
            self.said = said
            (results, out) = AsyncThrowingStream<Recognised, any Error>.makeStream()
        }
        func feed(_ pcm: [Int16]) {
            if let (text, sure) = pcm.first.flatMap({ said[$0] }) { out.yield(.settled([HeardWord(text: text, start: 0, end: 2, sureness: sure)])) }
        }
        func end() { out.finish() }
        func cancel() { out.finish() }
    }
}

private struct Words: PhoneTranslating {
    var knows: [String: String] = [:]
    func state(from: String, to: String) async -> PhoneTranslation.State { knows["\(from)>\(to)"] == nil ? .none : .ready }
    func translate(_ text: String, from: String, to: String) async throws -> String { knows["\(from)>\(to)"] ?? "" }
}

@MainActor func anyTongueTests() async {
    let german = "Wo ist denn hier der n\u{E4}chste Bahnhof?", spanish = "\u{BF}D\u{F3}nde est\u{E1} la estaci\u{F3}n de tren?"
    let ears: [Int16: [String: (String, Double)]] = [
        1: ["en-US": ("Vote is den here", 0.3), "de-DE": (german, 0.9), "es-ES": ("Voy es den", 0.3)],
        2: ["en-US": ("Where can I buy a ticket?", 0.95), "de-DE": ("Wer kann ei bei", 0.3), "es-ES": ("Hueca", 0.2)],
        3: ["en-US": ("Don this", 0.3), "de-DE": ("Dann des", 0.35), "es-ES": (spanish, 0.9)],
        4: ["en-US": ("In Spanish.", 0.95), "de-DE": ("Spanisch", 0.4)],
        5: ["en-US": ("Say it in Polish: good morning", 0.95)],
    ]
    let phone: [OnPhoneSpeech.Language] = [.init(id: "de-AT", state: .ready, dictation: false), .init(id: "de-DE", state: .ready, dictation: false), .init(id: "en-US", state: .ready, dictation: false),
                                           .init(id: "es-ES", state: .ready, dictation: false), .init(id: "fr-FR", state: .needsDownload, dictation: false)]
    let translated = Words(knows: ["de>en": "Where is the nearest station?", "es>en": "Where is the train station?", "en>de": "Wo kann ich eine Fahrkarte kaufen?"])
    func bench(_ ai: PhoneFirst = PhoneFirst()) -> (Tongues, PhoneMind) {
        let hears = Tongues(ears)
        return (hears, PhoneMind(.init(recogniser: { _ in hears }, ai: { ai }, translation: translated, settings: { .init() }, day: { .init() }, languages: { phone })))
    }
    func sound(_ number: Int16) -> HeardSentence { HeardSentence(number: Int(number), samples: [Int16](repeating: number, count: 32_000), began: Date()) }
    let how = TranslateOptions(from: "auto", session: "a")
    let far = "100." + String(repeating: "0", count: 25), loud = "100." + String(repeating: "f", count: 25)

    await test("any language: learnt from what they say, and the wearer's English then comes back in it, with no key and nothing sent") {
        Stub.lay()
        let (hears, mind) = bench()
        let early = try await mind.translate(sound(2), how)
        try same([early["english"], early["hint"], early["pair"]], ["Where can I buy a ticket?", .string(BrainRules.shared.text("prompt", "said.languageHint")), nil])
        let theirs = try await mind.translate(sound(1), how)
        try same(theirs, ["heard": .string(german), "english": "Where is the nearest station?", "spoken": "de", "learnt": true, "pair": "German"])
        hears.asked = []
        let mine = try await mind.translate(sound(2), how)
        try same(mine, ["heard": "Where can I buy a ticket?", "english": "Wo kann ich eine Fahrkarte kaufen?", "pair": "German"])
        try same(hears.asked, ["en-US", "de-DE"], "the others were tried though it was plain")
        hears.asked = []
        _ = try await mind.translate(sound(2), how, own: loud)
        try same(hears.asked, ["en-US"], "plainly the wearer")
        // Their English is shown as it is.
        try same(try await mind.translate(sound(2), how, own: far)["theirs"], true)
        try same(try await mind.translate(sound(1), .init(from: "auto", partial: true)), ["heard": "", "english": ""])
        try same(Stub.asked.count, 0)
    }

    await test("any language: another one has to be heard twice before the pair changes, and a new run begins afresh") {
        let (_, mind) = bench()
        _ = try await mind.translate(sound(1), how)
        let once = try await mind.translate(sound(3), how)
        try same([once["spoken"], once["english"], once["pair"]], ["es", "Where is the train station?", "German"])
        try same(try await mind.translate(sound(3), how)["pair"], "Spanish")
        try expect(try await mind.translate(sound(2), .init(from: "auto", session: "b"))["pair"] == nil, "kept from the run before")
    }

    await test("any language: named aloud, and how to say it asked of the account") {
        let polish = "{\"spoken\": \"en\", \"translation\": \"Dzie\u{144} dobry\", \"phrases\": [{\"text\": \"Dzie\u{144} dobry\", \"say\": \"jen DOH-bri\", \"means\": \"good morning\"}]}"
        Stub.play { _ in .json(Say.claude(polish)) }
        let (_, mind) = bench(PhoneFirst(account: client()))
        let named = try await mind.translate(sound(4), how)
        try same([named["command"], named["pair"], named["english"]], [true, "Spanish", ""])
        try same(Stub.asked.count, 0)
        let made = try await mind.translate(sound(5), .init(from: "auto", say: true, session: "a"))
        try same([made["heard"], made["pair"], made["spoken"], made["native"], made["say"]], ["good morning", "Polish", "en", "Dzie\u{144} dobry", "jen DOH-bri"])
        try same(made["cards"]?.array?.count, 1)
        try expect(Stub.asked[0].body.text.contains("Polish"), "the language was not named")
        try expect(!Stub.asked[0].body.text.contains("audio"), "sound was sent")
        // With no key, a language Apple does not translate says what it needs.
        let error = try await failure { _ = try await bench().1.translate(sound(5), how) }
        try expect(error.kind == .noKey && error.message.contains("Polish"), error.message)
    }

    await test("the languages: one for each, those on the phone first, and which cannot be heard at all") {
        try same(AnyTongue.heard(phone).map(\.id), ["de-DE", "es-ES"])
        let rows = TongueList.rows(phone + [.init(id: "nb-NO", state: .needsDownload, dictation: true), .init(id: "or-IN", state: .needsDownload, dictation: false), .init(id: "mul-IN", state: .ready, dictation: false)])
        func speech(_ code: String) -> String?? { rows.first { $0.code == code }.map(\.speech) }
        try same(speech("de"), .some("de-DE"))
        try same(speech("no"), .some("nb-NO"))
        try same(speech("cy"), .some(nil))
        try expect(rows.contains { $0.code == "or" } && !rows.contains { $0.code == "mul" || $0.code == "en" }, "\(rows.map(\.code))")
        // What this Mac's own system says, for the notes; the iPhone's can differ.
        let all = TongueList.rows(await OnPhoneSpeech.languages())
        log("     not heard by this system: \(all.filter { $0.speech == nil }.map(\.name).joined(separator: ", "))")
    }
}

// MARK: Streets

@MainActor func streetTests() async {
    typealias Spot = PhoneStreets.Spot
    let start = Spot(lat: 39.78, lon: -89.65)
    func place(_ east: Double, _ north: Double) -> Spot { PhoneStreets.moved(PhoneStreets.moved(start, north, bearing: 0), east, bearing: 90) }
    // North for 400 m, then right for 400 m.
    let path = [start, place(0, 400), place(400, 400)], along = [0.0, 400, 800]

    await test("streets: the ways a turn does not take are asked for, and only at the turns just ahead") {
        let turns = PhoneStreets.turns(path, along, ends: [400, 800], from: 100)
        try same(turns.map(\.along), [400], "the arrival is no turn")
        try expect(abs(turns[0].out - 90) < 2 && min(turns[0].into, 360 - turns[0].into) < 2, "\(turns[0])")
        let ways = PhoneStreets.ways(turns[0]).map { PhoneStreets.metres($0, from: turns[0].at) }
        try expect(ways.count == 2 && abs(ways[0].north - 150) < 2 && abs(ways[1].east + 150) < 2, "straight on and left: \(ways)")
        try same(PhoneStreets.turns(path, along, ends: [400, 800], from: 450), [])
        try same(PhoneStreets.turns([], [], ends: [400], from: 0), [])
    }

    await test("streets: what of a short route is not the route itself becomes a line, thinned and reaching the corner") {
        let turn = PhoneStreets.turns(path, along, ends: [400], from: 100)[0]
        let streets = PhoneStreets.streets([place(0, 340), place(0, 400), place(1, 470), place(0, 550)], beside: path, near: turn)
        try same(streets.count, 1)
        let line = PhoneStreets.metres(streets[0], around: turn.at)
        try expect(line.count == 2 && abs(line[0][1]) <= 20 && abs(line[1][1] - 150) <= 2, "\(line)")
        try same(PhoneStreets.streets(path, beside: path, near: turn), [], "the route itself")
        try same(PhoneStreets.streets([], beside: path, near: turn), [])
        // Led round the block, only what is near stays.
        let round = PhoneStreets.streets([place(0, 400), place(-200, 400), place(-900, 400)], beside: path, near: turn)
        try expect(round.count == 1 && round[0].allSatisfy { PhoneStreets.distance($0, turn.at) < PhoneStreets.keep + 15 }, "\(round)")
    }

    await test("streets: with no route, short ways to each side of the wearer, and each street is kept once") {
        let foot = PhoneStreets.waysAround(start, heading: 90, riding: false).map { PhoneStreets.metres($0, from: start) }
        try expect(foot.count == 4 && abs(foot[0].east - 300) < 2 && abs(foot[1].north + 300) < 2 && abs(foot[2].north - 300) < 2 && abs(foot[3].east + 300) < 2, "\(foot)")
        try same(PhoneStreets.waysAround(start, heading: 90, riding: true).count, 3, "riding, not back")
        // Along the street to a corner and up; then the same street and down at the corner.
        var known: [[Spot]] = []
        for line in [[start, place(100, 0), place(100, 300)], [start, place(100, 0), place(100, -300)], [start, place(100, 0), place(100, 200)]] {
            known += PhoneStreets.streets(line, beside: known, near: start, within: PhoneStreets.keepAround)
        }
        try same(known.count, 2, "the third has nothing new")
        let second = PhoneStreets.metres(known[1], around: start)
        try expect(second.allSatisfy { abs($0[0] - 100) <= 2 } && abs(second[0][1]) <= 20 && abs(second[second.count - 1][1] + 300) <= 2, "\(second)")
        // A way that leads far round is cut off.
        let far = PhoneStreets.streets([start, place(-2000, 0)], beside: [], near: start, within: PhoneStreets.keepAround)
        try expect(far.count == 1 && far[0].allSatisfy { PhoneStreets.distance($0, start) < 470 }, "\(far)")
    }
}

// MARK: Backup

@MainActor func backupTests() async {
    await test("a backup opens with its passphrase only, holds no key, and is put back without doubles") {
        let suite = "lens-backup-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!, fresh = UserDefaults(suiteName: suite + "b")!
        defer { defaults.removePersistentDomain(forName: suite); fresh.removePersistentDomain(forName: suite + "b") }
        defaults.set("de-en", forKey: "translateFrom")
        defaults.set(true, forKey: "aheadEvening")
        defaults.set("https://relay.example", forKey: "relayAddress")
        defaults.set(true, forKey: "listeningAgreed")
        var one = LensBackup(made: Date(timeIntervalSince1970: 1_772_000_000))
        one.settings = LensBackup.settings(of: defaults)
        one.lines = [.init(at: Date(timeIntervalSince1970: 1_771_000_000.123), text: "marker words", sure: true, late: false), .init(at: Date(timeIntervalSince1970: 1_771_000_010), text: "marker more", sure: false, late: true), .init(at: Date(timeIntervalSince1970: 1_771_000_020), text: "marker film", sure: true, late: false, mark: 1, own: true)]
        one.days.days = [DayNotes(day: "2026-02-13", gist: ["marker"])]
        one.dashboards = ["id": "{}"]
        one.glasses = .init(address: "020000000001", firmware: "x", parts: ["factory": Data(repeating: 1, count: 32)])
        let file = try one.sealed("correct horse battery", rounds: 1000)
        try expect(file.range(of: Data("marker".utf8)) == nil, "it can be read")
        try same(try LensBackup.open(file, "correct horse battery"), one)
        func problem(_ file: Data, _ words: String) -> LensBackup.Problem? { do { _ = try LensBackup.open(file, words); return nil } catch { return error as? LensBackup.Problem } }
        try same(problem(file, "correct horse batterz"), .locked)
        for at in [10, file.count - 1, file.count / 2] {
            var bent = file
            bent[at] ^= 1
            try same(problem(bent, "correct horse battery"), .locked, "changed at \(at)")
        }
        try same(problem(Data("PK something else altogether, and long enough to be one of these files".utf8), "correct horse battery"), .foreign)
        do { _ = try one.sealed("short"); throw Wrong(what: "a short passphrase was taken") } catch let error as LensBackup.Problem { try same(error, .short) }

        let back = try LensBackup.open(file, "correct horse battery")
        back.putSettings(in: fresh)
        try same(fresh.string(forKey: "translateFrom"), "de-en")
        try expect(fresh.bool(forKey: "aheadEvening"), "a switch was lost")
        try expect(fresh.object(forKey: "relayAddress") == nil && fresh.object(forKey: "listeningAgreed") == nil, "what must be asked anew came along")
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("backup-\(UUID().uuidString)")
        let text = try KeptText(folder: folder), store = DayStore(folder: folder)
        for _ in 0..<2 {
            try back.putLines(in: text)
            try back.putDays(in: store)
        }
        try same(try text.lines(from: .distantPast, to: .distantFuture).map(\.text), ["marker words", "marker more"])
        // What was taken for television comes back as that, and once.
        try same(try text.lines(from: .distantPast, to: .distantFuture, media: true).map(\.mark), [.none, .none, .media])
        try same(try text.lines(from: .distantPast, to: .distantFuture, media: true).map(\.own), [nil, nil, true])
        try same(try store.now.days.count, 1)
    }

    await test("locking a backup takes a while on purpose, and not too long") {
        let began = Date()
        _ = try LensBackup(made: Date()).sealed("correct horse battery")
        let took = Date().timeIntervalSince(began)
        log("     \(LensBackup.rounds) rounds: \(String(format: "%.2f", took)) s here")
        try expect(took < 5, "\(took) s")
    }
}
