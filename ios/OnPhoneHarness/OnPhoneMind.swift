import Foundation

/// The brain on the phone from sound to reply, with a recogniser, a provider and a translation that are played. What is
/// expected of it is what the relay's own tests expect (relay/test/ask, proactive and translate.test.mjs).

/// Hears what it was told each language makes of a sound: the first sample says which sound it is.
private final class Script: Recogniser, @unchecked Sendable {
    let longest = 300.0
    private let lock = NSLock()
    private var said: [String: [Int16: (String, Double)]] = [:]
    private var next: Int16 = 0
    private(set) var asked: [String] = []
    private(set) var words: [String] = []

    /// A sentence, as each language hears it, and how surely.
    func sound(_ text: String, _ others: [String: (String, Double)] = [:]) -> HeardSentence {
        lock.withLock {
            next += 1
            said["en-US", default: [:]][next] = others["en-US"] ?? (text, 0.9)
            for (language, heard) in others { said[language, default: [:]][next] = heard }
            return HeardSentence(number: Int(next), samples: [Int16](repeating: next, count: 32_000), began: Date())
        }
    }

    func session(language: String, vocabulary: [String]) async throws -> any RecogniserSession {
        lock.withLock {
            asked.append(language)
            words = vocabulary
            return Session(said: said[language] ?? [:])
        }
    }

    private final class Session: RecogniserSession, @unchecked Sendable {
        let results: AsyncThrowingStream<Recognised, any Error>
        private let out: AsyncThrowingStream<Recognised, any Error>.Continuation
        private let said: [Int16: (String, Double)]
        init(said: [Int16: (String, Double)]) {
            self.said = said
            (results, out) = AsyncThrowingStream<Recognised, any Error>.makeStream()
        }
        func feed(_ pcm: [Int16]) {
            guard let (text, sure) = pcm.first.flatMap({ said[$0] }), !text.isEmpty else { return }
            out.yield(.volatile([HeardWord(text: "...", start: 0, end: 1)]))
            out.yield(.settled([HeardWord(text: text, start: 0, end: 2, sureness: sure)]))
        }
        func end() { out.finish() }
        func cancel() { out.finish() }
    }
}

private struct FakeTranslation: PhoneTranslating {
    /// "de>en": "..."; what is not in here it does not know.
    var knows: [String: String] = [:]
    func state(from: String, to: String) async -> PhoneTranslation.State { knows["\(from)>\(to)"] == nil ? .none : .ready }
    func translate(_ text: String, from: String, to: String) async throws -> String { knows["\(from)>\(to)"] ?? "" }
}

private final class Watch: @unchecked Sendable {
    private let lock = NSLock()
    private var at = Calendar.current.date(from: DateComponents(year: 2026, month: 3, day: 12, hour: 11, minute: 4))!
    var now: Date { lock.withLock { at } }
    func pass(_ seconds: Double) { lock.withLock { at += seconds } }
}

private struct Bench {
    let ears = Script()
    let clock = Watch()
    let mind: PhoneMind

    init(_ ai: PhoneFirst = PhoneFirst(account: client()), settings: PhoneMind.Settings = .init(), day: PhoneDay = .init(), translation: FakeTranslation = .init()) {
        let (ears, clock) = (ears, clock)
        mind = PhoneMind(.init(recogniser: { _ in ears }, ai: { ai }, translation: translation, settings: { settings }, day: { day }, now: { clock.now }))
    }

    func say(_ text: String) async throws -> JSONValue { try await mind.heard(ears.sound(text)) }
    func later(_ reply: JSONValue) async -> JSONValue { await mind.rest(reply["pending"]?.string ?? "") }
}

private func call(_ name: String, _ input: JSONValue) -> JSONValue {
    ["content": [["type": "tool_use", "name": .string(name), "input": input]], "stop_reason": "tool_use", "usage": ["input_tokens": 10, "output_tokens": 7]]
}

private func system(_ body: JSONValue) -> String { body["system"]?.string ?? body["system"]?[0]?["text"]?.string ?? "" }
private func user(_ body: JSONValue) -> String { body["messages"]?[0]?["content"]?.string ?? "" }
private let prompts = AskPrompts(rules: .shared)
private let nothing: JSONValue = ["card": "", "kind": ""]

/// Sorts as told, looks things up, and answers the rest.
private func relayLike(sorts: JSONValue = Say.claude("GENERAL"), answers: String = "Paris.") {
    Stub.play { body in
        if system(body) == prompts.sort { return .json(sorts) }
        if system(body) == prompts.web { return .json(Say.claude("61 F and clear.")) }
        return .json(Say.claude(answers))
    }
}

@MainActor func mindTests() async {
    await test("listening: with cards off nothing that was heard is sent, and the wake phrase is answered with the relay's own request") {
        relayLike(answers: "16 ounces.")
        let bench = Bench(day: PhoneDay(weather: .init(temperature: 61, unit: "F", condition: "Clear", at: Watch().now, place: "Springfield")))
        try same(try await bench.say("Lunch was good."), ["heard": "Lunch was good.", "card": "", "kind": ""])
        try same(try await bench.say(""), ["heard": "", "card": "", "kind": ""])
        try same(Stub.asked.count, 0, "something was sent")
        let reply = try await bench.say("So. Hey, Claude, how many ounces are in a pound?")
        try same(reply["pushes"], ["Claude: thinking..."])
        try same(reply["call"], ["question": "how many ounces are in a pound?", "said": "Claude: thinking..."])
        try same(await bench.later(reply), ["card": "", "kind": "", "pushes": ["16 ounces."]])
        let plain = Stub.asked.first { system($0.body) == prompts.ask }?.body
        try same(plain, ["model": "claude-opus-5-5", "max_tokens": 2000, "fallbacks": "default", "output_config": ["effort": "low"], "system": .string(prompts.ask),
                         "messages": [["role": "user", "content": "how many ounces are in a pound?\n\nThe wearer is in or near Springfield. The weather there, from their phone: 61 F, Clear."]]])
        let sort = Stub.asked.first { system($0.body) == prompts.sort }?.body ?? .null
        try same(sort["model"], "claude-haiku-5-5")
        try same(sort["tools"]?.array?.compactMap { $0["name"]?.string }, ["recall", "look_up", "add_todo"])
        try expect(user(sort).hasPrefix("It is 11:04 AM on Thu 2026-03-12, local time."), user(sort))
        try expect(!Stub.asked.contains { $0.body.text.contains("Lunch") }, "what was said before went along")
        try same(Stub.asked.count, 2)
    }

    await test("a question in two sentences is put together, and one of the wearer's own phrases calls too") {
        relayLike()
        let bench = Bench(settings: .init(name: "Assistant", phrase: "Hey Jarvis", terms: ["Priya"]))
        try same(try await bench.say("Hey Jervis, how far is")["pushes"], ["Assistant: go on..."])
        try same(bench.ears.words, ["Hey Jarvis", "Priya"], "not listened for")
        bench.clock.pass(5)
        let second = try await bench.say("the moon from here")
        try same(await bench.later(second)["pushes"], ["Paris."])
        try expect(Stub.asked.contains { user($0.body) == "how far is the moon from here" }, "the question")
    }

    await test("a timer needs no AI and no network") {
        Stub.lay()
        let bench = Bench(PhoneFirst())
        let made = try await bench.mind.answer("Set a timer for ten minutes")
        try same(made, ["answer": "Timer set for 10 minutes.", "from": "timer", "timer": ["seconds": 600, "label": "", "at": .string(PhoneMind.stamp(bench.clock.now))]])
        let rest = await bench.later(try await bench.say("Hey Claude, set a timer for three minutes for the pasta."))
        try same(rest["timers"]?[0]?["seconds"], 180)
        try same(try await bench.mind.answer("cancel the timer")["timer"]?["cancel"], true)
        try same(Stub.asked.count, 0)
    }

    await test("an alarm needs no AI and no network, and is told apart from a timer") {
        Stub.lay()
        let bench = Bench(PhoneFirst())
        let made = try await bench.mind.answer("Set an alarm for 6:30 on weekdays")
        try same(made, ["answer": "Alarm set for 6:30 AM on weekdays.", "from": "timer", "timer": ["alarm": ["minute": 390, "days": 31, "date": "", "label": ""], "at": .string(PhoneMind.stamp(bench.clock.now))]])
        let rest = await bench.later(try await bench.say("Hey Claude, cancel all my alarms."))
        try same(rest["timers"]?[0]?["alarm"]?["all"], true)
        try same(try await bench.mind.answer("cancel the timer")["timer"]?["cancel"], true)
        try same(Stub.asked.count, 0)
    }

    await test("a moment is marked with no AI and no network, and nothing is said to be thought about") {
        Stub.lay()
        let bench = Bench(PhoneFirst())
        let reply = try await bench.say("So it is forty. Hey Claude, mark that")
        try expect(reply["pushes"] == nil, reply.text)
        let rest = await bench.later(reply)
        try same(rest["pushes"], ["Marked 11:04"])
        try same(rest["mark"], ["at": .string(PhoneMind.stamp(bench.clock.now)), "note": ""])
        let noted = try await bench.mind.answer("Note: the blue one was better.")
        try same(noted["mark"]?["note"], "The blue one was better.")
        try same(noted["from"], "mark")
        // Without the pause it is something to do, as ever.
        try expect(try await bench.mind.answer("Note buy stamps")["mark"] == nil, "a to-do became a mark")
        try same(Stub.asked.count, 0)
    }

    await test("something to be kept goes to Reminders with its time, and never twice") {
        relayLike(sorts: call("add_todo", ["title": "Call the front desk", "due": "2026-03-13T16:00"]))
        let bench = Bench()
        let made = try await bench.mind.answer("Remind me to call the front desk tomorrow at four")
        try same(made["answer"], "Added: Call the front desk (tomorrow 4:00 PM)")
        try same(PhoneDay.date(PhoneMind.stamp(bench.clock.now)), bench.clock.now, "a time that cannot be read back")
        try same(made["captured"]?["due"]?.string.flatMap(PhoneDay.date), Calendar.current.date(from: DateComponents(year: 2026, month: 3, day: 13, hour: 16)))
        try same(Stub.asked.count, 1, "it was answered as a question too")
        let twice = try await Bench(day: .init(reminders: [["title": "call the front desk", "due": .null]])).mind.answer("Remind me to call the front desk tomorrow at four")
        try expect(twice["captured"] == nil && twice["answer"] == "Already on your list: call the front desk", twice.text)
        // Only the wearer's own words put something on the list.
        let not = try await bench.mind.answer("Remember when we went to Lisbon?")
        try expect(not["captured"] == nil && not["answer"]?.string == PhoneMind.noPast, not.text)
    }

    await test("a question about the past says that it needs a relay, and nothing is made up") {
        relayLike(sorts: call("recall", ["from": "", "to": "", "words": ["deadline"]]), answers: "Invented.")
        try same(try await Bench().mind.answer("What deadline did Dana give me?")["answer"], "Looking back needs your own relay.")
    }

    await test("what needs today's web is looked up where the provider can, and said not to be where it cannot") {
        relayLike(sorts: call("look_up", ["query": "Lisbon weather today"]))
        try same(try await Bench().mind.answer("What is the weather in Lisbon?"), ["answer": "61 F and clear.", "from": "web"])
        let searched = Stub.asked.first { system($0.body) == prompts.web }?.body ?? .null
        try same(searched["tools"]?[0]?["max_uses"], 2)
        try expect(user(searched).hasSuffix("What to look up: Lisbon weather today"), user(searched))
        // A server of one's own has no search: it says what it knows, and that it did not look.
        Stub.play { body in
            body["tools"] != nil ? .json(["choices": [["message": ["role": "assistant", "content": "", "tool_calls": [["type": "function", "function": ["name": "look_up", "arguments": "{\"query\":\"x\"}"]]]], "finish_reason": "tool_calls"]]])
                : .json(Say.own("Mild, I think."))
        }
        try same(try await Bench(PhoneFirst(account: client(ownServer))).mind.answer("What is the weather in Lisbon?"), ["answer": "Not looked up: Mild, I think.", "from": "general"])
    }

    await test("a question in a conversation goes with what was said before it, to the sorting and to the answer") {
        let turns: JSONValue = [["question": "How far is the moon?", "answer": "384,400 km. More?"]]
        let before = prompts.before(turns)
        try expect(before.contains("The wearer: How far is the moon?\nYou: 384,400 km. More?"), before)
        relayLike(answers: "And the sun 150 million.")
        try same(try await Bench().mind.answer("go on", talk: turns), ["answer": "And the sun 150 million.", "from": "general"])
        try same(Stub.asked.count, 2)
        try same(Stub.asked.filter { user($0.body).hasPrefix(before) }.count, 2)
        try same(Stub.asked.filter { system($0.body) == prompts.ask + prompts.talk }.count, 1)
        // The first of a conversation has nothing before it, and one by itself is asked as it always was.
        relayLike()
        _ = try await Bench().mind.answer("What is the capital of France?", talk: [])
        try same(Stub.asked.filter { system($0.body) == prompts.ask + prompts.talk }.map { user($0.body) }, ["What is the capital of France?"])
        // Looked up on the web, with the turns too.
        Stub.play { body in
            if system(body) == prompts.sort { return .json(call("look_up", ["query": "distance sun"])) }
            return .json(Say.claude("150 million km."))
        }
        try same(try await Bench().mind.answer("and the sun?", talk: turns)["from"], "web")
        try same(Stub.asked.filter { system($0.body) == prompts.web + prompts.talk && user($0.body).hasPrefix(before) }.count, 1)
        // Apple's model, with no key.
        Stub.lay()
        let phone = FakePhone(.success(AIReply(text: "150 million km.")))
        try same(try await Bench(PhoneFirst(phone: phone)).mind.answer("and the sun?", talk: turns)["answer"], "150 million km.")
        try same(phone.asked.map(\.user), [before + "and the sun?"])
        try same(phone.asked.map(\.system), [prompts.ask + prompts.talk])
        try same(Stub.asked.count, 0, "something left the phone")
    }

    await test("with no key Apple's model answers, says when it could not look, and to-dos are kept in the wearer's own words") {
        Stub.lay()
        let phone = FakePhone(.success(AIReply(text: "16.")), .success(AIReply(text: "About 60.")))
        let bench = Bench(PhoneFirst(phone: phone))
        try same(try await bench.mind.answer("How many ounces are in a pound?")["answer"], "16.")
        try same(try await bench.mind.answer("What is the latest price of gold?")["answer"], "Not looked up: About 60.")
        let kept = try await bench.mind.answer("Please remind me to call Bob tomorrow at five.")
        try same(kept["answer"], "Added, with no alarm: Call Bob tomorrow at five")
        try same(kept["captured"], ["title": "Call Bob tomorrow at five", "due": .null])
        try same(try await bench.mind.answer("Remind me what we agreed")["answer"]?.string, PhoneMind.noPast)
        try same(phone.asked.count, 2)
        try same(Stub.asked.count, 0, "something left the phone")
        for (said, title) in [("Add milk to my list", "Milk"), ("Don't let me forget to lock up", "Lock up"), ("Note: the gate is 4719", "The gate is 4719"), ("can you remind me about the bins?", "The bins"),
                              ("New task call Ann", "Call Ann"), ("make a note that Sam is off", "Sam is off"), ("Remember the milk", "The milk"), ("set a reminder to pay rent", "Pay rent")] {
            try same(PhoneMind.title(of: said), title, said)
        }
    }

    await test("with Apple's model and no relay what is heard is kept in Memory, a to-do is taken, and a question is answered from it") {
        Stub.lay()
        let defaults = UserDefaults(suiteName: "lens-onphone-\(UUID().uuidString)")!, clock = Watch(), ears = Script()
        let phone = FakePhone(.success(AIReply(text: "", data: ["found": true, "answer": "The valve is worn out.", "lines": [1], "agreed": []])))
        let setup = PhoneSetup(defaults: defaults, keys: KeysInMemory([:]), meter: freshMeter(), phone: phone)
        let text = try KeptText(folder: FileManager.default.temporaryDirectory.appendingPathComponent("lens-apple-\(UUID().uuidString)"))
        let memory = PhoneMemory(text: { text }, ai: { setup.ai() }, keeps: { setup.kept.keepsText == true }, now: { clock.now })
        let mind = PhoneMind(.init(recogniser: { _ in ears }, ai: { setup.ai() }, translation: FakeTranslation(), settings: { setup.mind(phrase: nil) },
                                   day: { .init() }, now: { clock.now }, past: { try await memory.reply($0, $1) }))
        /// As `PhoneBrain.proactive` does it.
        func hear(_ said: String) async throws -> JSONValue {
            let made = try await mind.heard(ears.sound(said))
            if let line = setup.kept.line(made, at: clock.now) { try text.add(line) }
            clock.pass(60)
            return made
        }
        // As it comes live talk is let go, whoever answers, and that is said.
        _ = try await hear("The boiler man said the pressure valve is worn out.")
        try same(try text.span() == nil, true, "kept without having been asked to")
        let none = try await mind.answer("What did the boiler man tell me?")["answer"]?.string ?? ""
        try expect(none.contains("Live talk is not kept"), none)
        // Switched on in the Memory tab while "This phone" was open with its older copy, where Apple's model is then chosen.
        var page = setup.kept
        setup.kept.keepsText = true
        setup.kept.usesWords = true
        page.account = false
        setup.answer(as: page)
        try expect(setup.kept.keepsText == true && setup.kept.usesWords == true && !setup.usesAccount, "choosing Apple's model switched it off")
        try same(PhoneSetup(defaults: defaults, keys: KeysInMemory([:]), meter: freshMeter(), phone: phone).kept, setup.kept, "after a restart")
        _ = try await hear("The boiler man said the pressure valve is worn out.")
        let asked = try await hear("Hey Assistant, remind me to call the boiler man.")
        try same(await mind.rest(asked["pending"]?.string ?? "")["reminders"], [["title": "Call the boiler man", "due": .null]])
        try same(try text.lines(from: .distantPast, to: .distantFuture).count, 2)
        let answer = try await mind.answer("What did the boiler man tell me about the valve?")
        try same(answer["from"], "memory")
        try expect(answer["answer"]?.string?.hasPrefix("The valve is worn out. (") == true, answer.text)
        try same(phone.asked.count, 1)
        try same(Stub.asked.count, 0, "something left the phone")
    }

    await test("no key and no Apple model is said plainly, in Lens and on the glasses, and nothing breaks") {
        Stub.lay()
        let phone = FakePhone()
        phone.missing = .switchedOff
        for ai in [PhoneFirst(), PhoneFirst(phone: phone), PhoneFirst(account: ProviderClient(AISettings(), keys: KeysInMemory(), meter: freshMeter()))] {
            let bench = Bench(ai)
            let error = try await failure { _ = try await bench.mind.answer("Who wrote Dune?") }
            try same(error.kind, .noKey)
            try expect(error.message.contains("Settings"), error.message)
            try same(await bench.later(try await bench.say("Hey Claude, who wrote Dune, please?"))["pushes"], ["No AI key yet"])
            try same(try await bench.say("Fine.")["heard"], "Fine.")
        }
        try same(Stub.asked.count, 0)
    }

    await test("the day's limit stops the account, Apple's model stands in, and with none it is said on the glasses") {
        relayLike()
        let meter = freshMeter()
        meter.cap = .init(dollars: 0)
        let account = client(meter: meter)
        try same(try await Bench(PhoneFirst(phone: FakePhone(.success(AIReply(text: "Herbert."))), account: account)).mind.answer("Who wrote Dune?")["answer"], "Herbert.")
        let bench = Bench(PhoneFirst(account: account))
        try same(await bench.later(try await bench.say("Hey Claude, who wrote Dune, please?"))["pushes"], ["Daily AI limit reached"])
        try same(Stub.asked.count, 0)
        meter.cap = .init(dollars: 0, off: true)
        try same(try await bench.mind.answer("Who wrote Dune?")["answer"], "Paris.")
        try expect(meter.today.dollars > 0, "it is counted all the same")
    }

    await test("a call to the assistant does not wait for the card of the sentence before it") {
        let written = DispatchSemaphore(value: 0)
        Stub.play { body in
            if user(body).contains("far is the moon") { _ = written.wait(timeout: .now() + 4) }
            return .json(Say.claude("384,400 km on average"))
        }
        let bench = Bench(settings: .init(cards: true))
        let began = Date()
        async let first = bench.say("How far is the moon?")
        try await Task.sleep(for: .milliseconds(300))
        let reply = try await bench.say("Hey Claude, who wrote Dune?")
        let took = Date().timeIntervalSince(began)
        written.signal()
        try same(reply["call"]?["question"], "who wrote Dune?")
        try expect(took < 2, "it waited \(took) s")
        try same(try await first["card"], "384,400 km on average")
        // Its answer too, or its requests are counted with the next test's.
        _ = await bench.later(reply)
    }

    await test("cards, when they are on: an answer, a task into Reminders, a look-up afterwards, nothing twice, and nothing over length") {
        let long = "The Moon is about 384,400 kilometres from Earth on average. It moves away by 3.8 centimetres every year, which was measured with mirrors left by astronauts."
        Stub.play { body in
            let (rules, line) = (system(body), user(body).components(separatedBy: "New line:\n").last ?? "")
            if rules == prompts.reminder { return .json(Say.claude("{\"title\": \"Send Sam the report\", \"due\": null}")) }
            if rules == prompts.lookup { return .json(Say.claude("61 F and clear in Lisbon.")) }
            if rules == prompts.shorter { return .json(Say.claude(long)) }
            if line.contains("far is the moon") { return .json(Say.claude("384,400 km on average")) }
            if line.contains("send Sam") { return .json(Say.claude("To do: send Sam the report by Friday")) }
            if line.contains("Lisbon") { return .json(Say.claude("LOOKUP: Lisbon weather today")) }
            if line.contains("tell me all") { return .json(Say.claude(long)) }
            return .json(Say.claude("NONE"))
        }
        let bench = Bench(settings: .init(cards: true, terms: ["Priya"]))
        let first = try await bench.say("How far is the moon?")
        try same([first["card"], first["kind"]], ["384,400 km on average", "card"])
        let asked = Stub.asked[0].body
        try same(system(asked), prompts.card(["Priya"]))
        try same(asked["system"]?[0]?["cache_control"]?["type"], "ephemeral")
        try same(try await bench.say("How far is the moon again?")["card"], "")
        let second = user(Stub.asked[1].body)
        try expect(second.contains("Cards already shown:\n- 384,400 km on average") && second.contains("How far is the moon?\n"), second)
        try same(try await bench.say("Nice day.")["card"], "")
        let task = try await bench.say("I'll send Sam the report.")
        try same(task["kind"], "task")
        try same(await bench.later(task)["reminders"], [["title": "Send Sam the report", "due": .null]])
        let looking = try await bench.say("What is it like in Lisbon?")
        try same(looking["card"], "")
        try same(await bench.later(looking), ["card": "61 F and clear in Lisbon.", "kind": "card"])
        try same(try await bench.say("Now tell me all of it")["card"], "The Moon is about 384,400 kilometres from Earth on average. It moves away by 3.8 centimetres every year")
        // Ten quiet minutes, and the conversation before has no bearing on the next.
        bench.clock.pass(601)
        _ = try await bench.say("Hello.")
        let last = Stub.asked.last!.body
        try expect(user(last).contains("(none yet)") && !last.text.contains("Lisbon"), "the old lines went along")
        // Without a key there are none, and that is no error.
        Stub.lay()
        try same(try await Bench(PhoneFirst(phone: FakePhone()), settings: .init(cards: true)).say("How far is the moon?")["card"], "")
    }

    await test("sentences are taken in the order they were said") {
        relayLike()
        let bench = Bench()
        let one = Task { try await bench.say("Hey Claude, how far is") }
        try await Task.sleep(for: .milliseconds(20))
        let two = Task { try await bench.say("the moon from here") }
        try same(try await one.value["pushes"], ["Claude: go on..."])
        let last = try await two.value
        try same(last["pushes"], ["Claude: thinking..."])
        try same(await bench.later(last)["pushes"], ["Paris."])
    }

    await test("translation: the phone's own first, with nothing sent, and the AI for what it does not know") {
        Stub.play { _ in .json(Say.claude("Where are you?")) }
        let bench = Bench(translation: .init(knows: ["fr>en": "Where is the station?"]))
        let french = bench.ears.sound("", ["fr-FR": ("O\u{F9} est la gare ?", 0.9)])
        try same(try await bench.mind.translate(french, .init(from: "fr")), ["heard": "O\u{F9} est la gare ?", "english": "Where is the station?"])
        try same(try await bench.mind.translate(french, .init(from: "fr", partial: true)), ["heard": "", "english": "Where is the station?"])
        try same(Stub.asked.count, 0)
        let marathi = bench.ears.sound("", ["mr-IN": ("\u{924}\u{942} \u{915}\u{941}\u{920}\u{947} \u{906}\u{939}\u{947}\u{938}?", 0.9)])
        try same(try await bench.mind.translate(marathi, .init(from: "mr", partial: true))["english"], "", "a draft is not paid for")
        try same(try await bench.mind.translate(marathi, .init(from: "mr"))["english"], "Where are you?")
        _ = try await bench.mind.translate(marathi, .init(from: "mr"))
        try same(system(Stub.asked[0].body), prompts.translate("", []))
        try expect(user(Stub.asked[1].body).hasPrefix("Earlier lines:\n"), "the lines before it")
        bench.clock.pass(121)
        _ = try await bench.mind.translate(marathi, .init(from: "mr"))
        try expect(!user(Stub.asked[2].body).hasPrefix("Earlier lines:\n"), "two quiet minutes")
        try same(try await failure { _ = try await bench.mind.translate(french, .init(from: "auto")) }.message, PhoneMind.pickLanguage)
        let bare = Bench(PhoneFirst())
        let none = try await failure { _ = try await bare.mind.translate(bare.ears.sound("", ["mr-IN": ("x", 1)]), .init(from: "mr")) }
        try expect(none.kind == .noKey && none.message.hasPrefix("Translating Marathi needs an AI key"), none.message)
    }

    let german = "{\"spoken\": \"en\", \"translation\": \"Wo ist der Bahnhof?\", \"phrases\": [{\"text\": \"Wo ist der Bahnhof?\", \"say\": \"voh ist dehr BAHN-hohf?\", \"means\": \"Where is the station?\"}]}"
    let (loud, far) = ("100." + String(repeating: "f", count: 25), "100." + String(repeating: "0", count: 25))
    await test("a conversation both ways: theirs in English, the wearer's in their language with how to say it") {
        Stub.play { _ in .json(Say.claude(german)) }
        let bench = Bench(translation: .init(knows: ["de>en": "It is over there.", "en>de": "Wo ist der Bahnhof?"]))
        let theirs = bench.ears.sound("", ["en-US": ("Does east door driven", 0.3), "de-DE": ("Das ist da dr\u{FC}ben.", 0.9)])
        try same(try await bench.mind.translate(theirs, .init(from: "de-en", say: true)), ["heard": "Das ist da dr\u{FC}ben.", "english": "It is over there.", "spoken": "de"])
        try same(Stub.asked.count, 0)
        let mine = bench.ears.sound("Where is the station?", ["de-DE": ("Wer ist die Station", 0.4)])
        let said = try await bench.mind.translate(mine, .init(from: "de-en", say: true))
        try same(said["cards"], [["top": "Wo ist der Bahnhof?", "under": "say: voh ist dehr BAHN-hohf?"]])
        try same([said["native"], said["say"], said["gloss"], said["spoken"]], ["Wo ist der Bahnhof?", "voh ist dehr BAHN-hohf?", "Where is the station?", "en"])
        try same(system(Stub.asked[0].body), prompts.say("de", [], again: false))
        // How it is said not wanted: the phone does it alone.
        try same(try await bench.mind.translate(mine, .init(from: "de-en")), ["heard": "Where is the station?", "english": "Wo ist der Bahnhof?"])
        try same(Stub.asked.count, 1)
        try same(try await bench.mind.translate(mine, .init(from: "de-en", partial: true))["english"], "")
    }

    await test("whose sentence it was, by the glasses, settles the language where it is plain") {
        Stub.play { _ in .json(Say.claude(german)) }
        let bench = Bench(translation: .init(knows: ["de>en": "Hello."]))
        // Both recognisers are as sure; only the marks tell them apart.
        let either = bench.ears.sound("Hello there", ["de-DE": ("Hallo da", 0.9)])
        try same(try await bench.mind.translate(either, .init(from: "de-en", say: true), own: loud)["spoken"], "en")
        try same(bench.ears.asked, ["en-US"], "one language is enough then")
        try same(try await bench.mind.translate(either, .init(from: "de-en", say: true), own: far)["spoken"], "de")
        try same(PhoneMind.share("6.f8")?.own, 5)
        try expect(PhoneMind.share("6.f") == nil && PhoneMind.share("x") == nil, "marks that are none")
    }

    await test("Marathi that comes back as Hindi is asked for again, and only its respelling goes to the glasses") {
        let hindi = "{\"spoken\":\"en\",\"translation\":\"\u{906}\u{92A} \u{915}\u{939}\u{93E}\u{901} \u{939}\u{948}\u{902} \u{914}\u{930} \u{915}\u{94D}\u{92F}\u{93E} \u{939}\u{948}\",\"phrases\":[]}"
        let marathi = "{\"spoken\":\"en\",\"translation\":\"\u{924}\u{941}\u{92E}\u{94D}\u{939}\u{940} \u{915}\u{941}\u{920}\u{947} \u{906}\u{939}\u{93E}\u{924}?\",\"phrases\":[{\"text\":\"\u{924}\u{941}\u{92E}\u{94D}\u{939}\u{940} \u{915}\u{941}\u{920}\u{947} \u{906}\u{939}\u{93E}\u{924}?\",\"say\":\"TUM-hee KU-the AA-haat?\",\"means\":\"Where are you?\"}]}"
        Stub.lay(.json(Say.claude(hindi)), .json(Say.claude(marathi)))
        let bench = Bench()
        let made = try await bench.mind.translate(bench.ears.sound("Where are you?"), .init(from: "mr-en", say: true), own: loud)
        try same(made["cards"], [["top": "say: TUM-hee KU-the AA-haat?", "under": "Where are you?"]])
        try expect(system(Stub.asked[1].body).contains("Your last answer was not Marathi."), "not told")
    }

    await test("how to say it without a key: German as it is written, and for Hindi a plain word that it needs one") {
        Stub.lay()
        let bench = Bench(PhoneFirst(), translation: .init(knows: ["en>de": "Guten Tag.", "en>hi": "x"]))
        let mine = bench.ears.sound("Good day.")
        try same(try await bench.mind.translate(mine, .init(from: "de-en", say: true)), ["heard": "Good day.", "english": "Guten Tag."])
        let error = try await failure { _ = try await bench.mind.translate(mine, .init(from: "hi-en", say: true)) }
        try expect(error.kind == .noKey && error.message.hasPrefix("How to say it in Hindi needs an AI key"), error.message)
    }

    await test("the dashboard has the weather, the calendar, Reminders and the last answer, from the phone alone") {
        relayLike()
        let now = Watch().now
        let iso = { (ahead: Double) in JSONValue.string(PhoneMind.stamp(now + ahead)) }
        let day = PhoneDay(weather: .init(temperature: 61, unit: "F", condition: "Clear", high: 68, low: 54, at: now, rainBars: "000120000000", place: "Springfield"),
                           events: [.init(title: "Lunch", start: now + 3600, end: now + 7200, travelMinutes: 10), .init(title: "Holiday", start: now - 9000, end: now + 90_000, allDay: true)],
                           reminders: [["title": "Milk", "due": .null], ["title": "Pay rent", "due": iso(-7300)], ["title": "Call Ann", "due": iso(26 * 3600)]])
        let bench = Bench(day: day)
        _ = try await bench.mind.answer("What is the capital of France?")
        let made = await bench.mind.glance()
        try same(made["weather"], "61\u{B0}F Clear \u{B7} H 68\u{B0} L 54\u{B0}")
        try same(made["nextEvent"], "Leave in 45 min \u{B7} Lunch")
        try same(made["agenda"]?.array?.count, 1)
        try same(made["nextReminder"], "Next: Call Ann \u{B7} Fri 1:04 PM (+1)")
        try same(made["todos"]?.array?.compactMap { $0["dueShort"]?.string }, ["overdue 2h", "tmrw", ""])
        try same([made["lastQuestion"], made["lastAnswer"]], ["What is the capital of France?", "Paris."])
        try same(made["rain"]?["bars"], "000120000000")
        try same(made["hasAgents"], JSONValue.bool(false))
        try expect(!Stub.asked.contains { $0.body.text.contains("Lunch") || $0.body.text.contains("Pay rent") }, "the calendar or Reminders were sent")
        var wet = day
        wet.weather?.rainStart = now + 1200
        try same(await Bench(day: wet).mind.glance()["weather"], "Rain in 20 min \u{B7} 61\u{B0}F")
        wet.weather?.at = now - 4 * 3600
        try same(await Bench(day: wet).mind.glance()["weather"], "")
    }

    await test("from sound to answer: spoken words, Apple's recogniser, the wake phrase, the question sent") {
        guard await englishIsHere() else { return log("     SKIPPED: no English model here") }
        relayLike(answers: "16.")
        let clip = FileManager.default.contents(atPath: "spoken/ask.wav")!.dropFirst(44 + 4096)
        let sound = clip.withUnsafeBytes { raw in (0..<(raw.count / 2)).map { raw.loadUnaligned(fromByteOffset: $0 * 2, as: Int16.self) } }
        let ai = PhoneFirst(account: client())
        let mind = PhoneMind(.init(recogniser: { try await OnPhoneSpeech.recogniser(for: $0) }, ai: { ai }, translation: FakeTranslation(), settings: { .init() }, day: { .init() }))
        let reply = try await mind.heard(HeardSentence(number: 1, samples: sound + Toy.hush(1), began: Date()))
        try same(await mind.rest(reply["pending"]?.string ?? "")["pushes"], ["16."])
        try expect(Stub.asked.contains { user($0.body) == "how many ounces are in a pound?" }, "the question")
    }
}
