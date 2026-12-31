import Foundation
import os

/// Lens without a relay: what the relay does with a sentence, a question and a translation, done here. Its replies are
/// the relay's own, as JSON, so the code that shows cards, sets timers and writes reminders is the same for both.
///
/// What it takes from the app it is given in `Parts`: what listens, what answers, the settings and the day. It keeps
/// nothing on disk, and what it remembers of a conversation is gone after a while.
///
/// Looking back over the past is `PhoneMemory`. Not here, and said so when asked for: meetings and voices.
actor PhoneMind {
    struct Settings: Sendable, Equatable {
        /// What it is called on the glasses: "Claude", or "Assistant".
        var name = "Claude"
        var phrase = WakeWords.usual
        var cards = false
        var terms: [String] = []
        /// The one the wearer speaks: "en-US".
        var language = "en-US"
    }

    struct Parts: Sendable {
        var recogniser: @Sendable (String) async throws -> any Recogniser
        var ai: @Sendable () -> PhoneFirst
        var translation: any PhoneTranslating
        var settings: @Sendable () -> Settings
        var day: @Sendable () async -> PhoneDay
        var now: @Sendable () -> Date = { Date() }
        /// What this phone can turn into text, for finding out which language is spoken (`AnyTongue`).
        var languages: @Sendable () async -> [OnPhoneSpeech.Language] = { [] }
        /// Told of each live sentence, so that kept sound makes way (`KeptSound`).
        var live = LiveTurn()
        /// Whether what was heard is television, radio or a recording (`MediaEar`): then no card is made of it.
        var media: @Sendable (HeardSentence, String) async -> Bool = { _, _ in false }
        /// Answers a question about the past, given what the sorting made of it (`PhoneMemory.reply`).
        var past: (@Sendable (String, JSONValue) async throws -> JSONValue)?
    }

    static let noPast = "Looking back needs your own relay."
    static let pickLanguage = "Pick the language they speak in Lens, or get its speech in Settings, This phone."

    private let parts: Parts
    private let rules: BrainRules
    private let prompts: AskPrompts
    private let tongue: AnyTongue

    /// What was heard lately, for cards only, and the cards shown.
    private var lines: [String] = []
    private var cards: [String] = []
    private var looking: [String] = []
    private var lastHeard = Date.distantPast
    private var waiting: WakeWords.Waiting?
    /// Work a sentence started that outlasts its reply.
    private var later: [String: Task<JSONValue, Never>] = [:]
    private var last: JSONValue = .null
    /// The conversation being translated.
    private var spoken = (lines: [String](), at: Date.distantPast, from: "")
    /// Sentences are taken one after another, in the order heard.
    private var queue: Task<Void, Never>?
    /// Their cards too, in a line of their own: writing one takes seconds, and a call to the assistant does not wait for it.
    private var cardQueue: Task<Void, Never>?

    init(_ parts: Parts, rules: BrainRules = .shared) {
        self.parts = parts
        self.rules = rules
        prompts = AskPrompts(rules: rules)
        tongue = AnyTongue(parts, rules: rules)
    }

    /// Forgets the conversation, as when the mode or the account is changed.
    func forget() async {
        await tongue.forget()
        (lines, cards, looking, waiting, last) = ([], [], [], nil, .null)
        spoken = ([], .distantPast, "")
        for (_, job) in later { job.cancel() }
        later = [:]
    }

    // MARK: Listening

    func transcribe(_ sentence: HeardSentence) async throws -> String {
        try await hear(sentence, in: parts.settings().language).text
    }

    private func hear(_ sentence: HeardSentence, in language: String, _ hearing: LiveHearing? = nil) async throws -> HeardLine {
        try await Self.hear(sentence, in: language, parts, hearing)
    }

    static func hear(_ sentence: HeardSentence, in language: String, _ parts: Parts, _ hearing: LiveHearing? = nil) async throws -> HeardLine {
        // Most of it was made out while it was being said. With nothing from that it is heard again whole.
        if let hearing, hearing.language == language, let line = await hearing.finish(sentence.samples) { return line }
        let settings = parts.settings()
        parts.live.begin()
        defer { parts.live.end() }
        return try await OnPhoneSpeech.hear(sentence, by: try await parts.recogniser(language), language: language, vocabulary: [settings.phrase] + settings.terms)
    }

    /// One sentence heard while listening: `Relay.proactive`. The wake phrase is answered; anything else goes nowhere,
    /// unless cards are on.
    func heard(_ sentence: HeardSentence) async throws -> JSONValue {
        let before = queue
        let job = Task {
            await before?.value
            let (reply, lines) = try await self.take(sentence)
            return self.carded(reply, lines)
        }
        queue = Task { _ = try? await job.value }
        return await (try await job.value).value
    }

    /// The reply with the card for the last of `lines`; nil: it gets none.
    private func carded(_ reply: [String: JSONValue], _ lines: [String]?) -> Task<JSONValue, Never> {
        guard let lines else { return Task { .object(reply) } }
        let before = cardQueue
        let job = Task {
            await before?.value
            return await self.withCard(reply, lines)
        }
        cardQueue = Task { _ = await job.value }
        return job
    }

    /// What is said back at once, and the lines to make a card from, if one may come of it.
    private func take(_ sentence: HeardSentence) async throws -> ([String: JSONValue], [String]?) {
        let settings = parts.settings()
        let heard = try await hear(sentence, in: settings.language).text
        guard !heard.isEmpty else { return (["heard": "", "card": "", "kind": ""], nil) }
        let now = parts.now()
        // A new conversation after ten quiet minutes: the old one's lines and cards no longer bear on it.
        if now.timeIntervalSince(lastHeard) > 600 { (lines, cards) = ([], []) }
        lastHeard = now
        let media = await parts.media(sentence, heard)
        // Kept only for as long as there are cards to be made with them.
        if !media { lines = settings.cards ? (lines + [heard]).suffix(40) : [] }
        let called = WakeWords.wake(heard, waiting: waiting, now: now, phrase: settings.phrase)
        waiting = called.waiting
        var reply: [String: JSONValue] = ["heard": .string(heard), "card": "", "kind": ""]
        if media { reply["media"] = true }
        if !called.question.isEmpty {
            // A mark is answered at once: there is nothing to think about.
            if rules("markSaid", .string(called.question)).isNothing {
                let said = JSONValue.string(prompts.thinking(settings.name))
                (reply["pushes"], reply["call"]) = ([said], ["question": .string(called.question), "said": said])
            }
            reply["pending"] = .string(keep { await self.answered(called.question) })
            return (reply, nil)
        }
        if called.waiting != nil {
            let said = JSONValue.string(prompts.goOn(settings.name))
            (reply["pushes"], reply["call"]) = ([said], ["question": "", "said": said])
            return (reply, nil)
        }
        return (reply, settings.cards && !media ? lines : nil)
    }

    private func withCard(_ reply: [String: JSONValue], _ lines: [String]) async -> JSONValue {
        var reply = reply
        do {
            let (made, query) = try await card(lines)
            if let query {
                reply["pending"] = .string(keep { await self.lookedUp(lines, query) })
            } else if let made {
                reply["card"] = .string(made.text)
                reply["kind"] = .string(made.kind)
                // A job or something to remember goes into Reminders too.
                if made.kind != "card" { reply["pending"] = .string(keep { await self.reminder(made.text) }) }
            }
        } catch {
            OnPhoneLog.note("cards: none, \((error as? AIError)?.kind.rawValue ?? "failed")")
        }
        return .object(reply)
    }

    /// What a sentence left to be finished, once it is: `Relay.proactiveLater`.
    func rest(_ id: String) async -> JSONValue {
        guard let job = later[id] else { return Self.nothing }
        defer { later[id] = nil }
        return await job.value
    }

    private static let nothing: JSONValue = ["card": "", "kind": ""]

    private func keep(_ work: @escaping @Sendable () async -> JSONValue) -> String {
        let id = UUID().uuidString
        later[id] = Task { await work() }
        return id
    }

    // MARK: A question

    /// A question called out: its answer as a line for the glasses, with what it asked the phone to do.
    private func answered(_ question: String) async -> JSONValue {
        var reply: [String: JSONValue] = ["card": "", "kind": ""]
        do {
            let made = try await answer(question)
            reply["pushes"] = [made["answer"] ?? ""]
            if let item = made["captured"] { reply["reminders"] = [item] }
            if let timer = made["timer"] { reply["timers"] = [timer] }
            if let mark = made["mark"] { reply["mark"] = mark }
        } catch {
            reply["pushes"] = [.string((error as? AIError)?.lens ?? prompts.failed)]
        }
        return .object(reply)
    }

    private enum Way {
        case keep(JSONValue), web(String), past(JSONValue), plain
        /// Nobody could say.
        case unsorted
    }

    /// relay/server.mjs, `answer`: { answer, from, captured?, timer? }, and `mark` { at, note } for the app to keep.
    /// `talk` is the conversation it is part of, [{ question, answer }], oldest first; nil for a question by itself.
    func answer(_ question: String, talk: JSONValue? = nil) async throws -> JSONValue {
        let before = talk.map(prompts.before) ?? "", manner = talk == nil ? "" : prompts.talk
        let now = parts.now()
        let alarm = rules("alarmSaid", .string(question), .number(now.timeIntervalSince1970 * 1000))
        let timed = alarm.isNothing ? rules("timerSaid", .string(question)) : alarm
        if !timed.isNothing {
            var made: [String: JSONValue] = ["answer": timed["answer"] ?? "", "from": "timer"]
            if var timer = timed["timer"]?.object {
                timer["at"] = .string(Self.stamp(now))
                made["timer"] = .object(timer)
            }
            return .object(made)
        }
        let marked = rules("markSaid", .string(question))
        if !marked.isNothing {
            return ["answer": rules("markedAt", .time(now)), "from": "mark", "mark": ["at": .string(Self.stamp(now)), "note": marked["note"] ?? ""]]
        }
        let ai = parts.ai()
        let day = await parts.day()
        let place = day.place(now, rules)
        let capture = rules("isCapture", .string(question)).bool
        // Begun before it is known to be wanted, so a plain question waits for nothing. What is plainly to be kept is not answered.
        let back = ai.account == nil && (Self.asksPast(question) || (parts.past != nil && MemoryQuestion.isPast(question)))
        let begun = capture || back ? nil : Task { try await self.plain(question, place, ai, before, manner) }
        let way = ai.account == nil ? .unsorted : await sorted(question, now, ai, before)
        func plainly() async throws -> String {
            if let begun { return try await begun.value }
            return try await plain(question, place, ai, before, manner)
        }
        let made: JSONValue
        switch way {
        case .keep(let input):
            made = kept(rules("todoOf", input), now, day.reminders)
        case .past(let hint):
            made = try await past(question, hint)
        case .web(let query):
            made = try await fromWeb(question, query, place, now, ai, before, manner, plainly)
        case .plain:
            made = ["answer": .string(fit(try await plainly())), "from": "general"]
        case .unsorted:
            // Without a model that can tell, only what is plain from the words is acted on.
            if Self.asksPast(question) || (parts.past != nil && MemoryQuestion.isPast(question)) {
                made = try await past(question, [:])
            } else if capture {
                // Put on the list in the wearer's own words: a day or time stays in them, and no alarm is set, because
                // without a model there is no being sure which day was meant.
                made = kept(["title": .string(String(Self.title(of: question).prefix(80))), "due": .null], now, day.reminders, alarm: false)
            } else {
                let words = try await plainly()
                made = ["answer": .string(fit(Self.needsToday(question, placeKnown: !place.isEmpty) ? prompts.notLookedUp(words) : words)), "from": "general"]
            }
        }
        let words = made["answer"]?.string ?? ""
        guard !words.isEmpty else { throw AIError(kind: .garbled, message: prompts.failed) }
        last = ["at": .string(Self.stamp(now)), "question": .string(question), "answer": .string(words)]
        OnPhoneLog.note("ask: \(made["from"]?.string ?? "general"), \(words.utf8.count) bytes")
        return made
    }

    private func past(_ question: String, _ hint: JSONValue) async throws -> JSONValue {
        guard let past = parts.past else { return ["answer": .string(Self.noPast), "from": "general"] }
        return try await past(question, hint)
    }

    /// The last answer is on the dashboard: when text is deleted, it may be made of it.
    func forgetAnswer() { last = .null }

    private func fit(_ text: String) -> String { rules.text("fitAnswer", .string(text)) }

    private func plain(_ question: String, _ place: String, _ ai: PhoneFirst, _ before: String, _ manner: String) async throws -> String {
        // It is waited for on the lens: one more try, and not for ever.
        try await ai.ask(AIRequest(purpose: .ask, tier: .smart, system: prompts.ask + manner, user: before + prompts.ask(question, place: place), maxTokens: 2000, timeout: .seconds(30), retries: 1)).words()
    }

    private func sorted(_ question: String, _ now: Date, _ ai: PhoneFirst, _ before: String) async -> Way {
        guard let made = try? await ai.ask(AIRequest(
            purpose: .ask, tier: .fast, system: prompts.sort, user: before + prompts.sort(question, now), maxTokens: 300,
            quickly: true, cache: true, tools: prompts.tools, timeout: .seconds(8)
        )) else { return .unsorted }
        let way = rules("sortedAs", .array(made.calls.map { ["name": .string($0.name), "input": $0.input] }), .string(question))
        return switch way["kind"]?.string {
        case "keep": .keep(way["input"] ?? [:])
        case "memory": .past(way["input"] ?? [:])
        case "web": .web(way["query"]?.string ?? question)
        default: .plain
        }
    }

    private func fromWeb(_ question: String, _ query: String, _ place: String, _ now: Date, _ ai: PhoneFirst, _ before: String, _ manner: String, _ plainly: () async throws -> String) async throws -> JSONValue {
        if ai.account?.can.contains(.web) == true {
            do {
                let answer = fit(try await search(ai, .ask, prompts.web + manner, before + prompts.web(question, query, place: place, now)))
                return ["answer": .string(answer.isEmpty ? prompts.lookupFailed : answer), "from": "web"]
            } catch let error as AIError where error.kind == .noWeb {
                // The model turned out to have no search, which is known from here on.
            }
        }
        // Answered from what the model knows, and said to be so.
        return ["answer": .string(fit(prompts.notLookedUp(try await plainly()))), "from": "general"]
    }

    private func search(_ ai: PhoneFirst, _ purpose: AIRequest.Purpose, _ system: String, _ user: String) async throws -> String {
        let made = try await ai.ask(AIRequest(purpose: purpose, tier: .fast, system: system, user: user, maxTokens: 1500, webSearches: 2, timeout: .seconds(45)))
        return made.stop == .refusal ? "" : made.text
    }

    /// Something said to be kept, unless it is on the list already. The app puts it into Reminders.
    private func kept(_ item: JSONValue, _ now: Date, _ open: [JSONValue], alarm: Bool = true) -> JSONValue {
        guard let title = item["title"]?.string, !title.isEmpty else { return ["answer": "Nothing to add.", "from": "capture"] }
        if let same = open.compactMap({ $0["title"]?.string }).first(where: { $0.lowercased() == title.lowercased() }) {
            return ["answer": .string(fit("Already on your list: \(same)")), "from": "capture"]
        }
        let said = alarm ? rules.text("todoSaid", item, .time(now)) : fit("Added, with no alarm: \(title)")
        return ["answer": .string(said), "from": "capture", "captured": item]
    }

    /// What to call it: what was said without the order around it.
    static func title(of said: String) -> String {
        let polite = "^(?:(?:hey|ok|okay|so|and|um|uh|please)[,.]?\\s+)*(?:(?:can|could|would|will) you\\s+(?:please\\s+)?|i need you to\\s+|i want you to\\s+)?(?:please\\s+)?"
        let order = "^(?:remind me (?:to|that|about)|remember(?: to| that)?|don['’]t let me forget(?: to| about)?|(?:make a note|take a note|note down|jot down|write down|note)(?: that| to| of)?"
            + "|(?:set|create|make|add) (?:a |an |me a )?(?:reminder|to-?do|to do|task)(?: to| for| that)?|(?:new )?(?:to-?do|to do|task)|(?:add|put))\\b[,:]?\\s+"
        var text = said.trimmingCharacters(in: .whitespacesAndNewlines)
        for pattern in [polite, order, "\\s+(?:to|on|onto) (?:my|the) (?:to-?do |to do |task )?list\\b[.!?]*$", "[.!?\\s]+$"] {
            text = text.replacingOccurrences(of: pattern, with: "", options: [.regularExpression, .caseInsensitive])
        }
        return text.isEmpty ? said : text.prefix(1).uppercased() + text.dropFirst()
    }

    /// "Remind me what we agreed": a question, though it opens like an order.
    private static func asksPast(_ question: String) -> Bool {
        question.range(of: "^\\W*(?:please )?remind me (?:what|who|when|where|how|why|if|whether|which)\\b", options: [.regularExpression, .caseInsensitive]) != nil
    }

    /// Words that ask for what can only be known by looking today, for when no model could say so.
    static func needsToday(_ question: String, placeKnown: Bool) -> Bool {
        let weather = "weather|forecast|temperature|rain|raining|snow|snowing"
        let all = "today|tonight|tomorrow|yesterday|now|currently|current|latest|recent|recently|news|score|scores|price|prices|cost|costs|open|closed|stock|stocks|who won|this week|this year|look up|search|near me|nearby"
        func has(_ words: String) -> Bool { question.range(of: "\\b(?:\(words))\\b", options: [.regularExpression, .caseInsensitive]) != nil }
        if has(weather) { return !placeKnown || has("tomorrow|in \\w+") }
        return has(all)
    }

    // MARK: Cards

    private func quick(_ system: String, _ user: String, _ maxTokens: Int) async throws -> String {
        let made = try await parts.ai().ask(AIRequest(purpose: .cards, tier: .fast, system: system, user: user, maxTokens: maxTokens, quickly: true, cache: true, timeout: .seconds(8)))
        return made.stop == .refusal ? "" : made.text
    }

    /// relay/server.mjs, `proactiveCard`: a card for the last line, or what to look up to make one.
    private func card(_ lines: [String]) async throws -> ((text: String, kind: String)?, String?) {
        let text = try await quick(prompts.card(parts.settings().terms), prompts.card(lines, shown: cards, looking: looking), 120)
        let query = rules.text("lookupIn", .string(text))
        guard !query.isEmpty else { return (await shown(text), nil) }
        // With nothing to look it up with, a card that needs it is no card: it would be a guess.
        return (nil, parts.ai().account?.can.contains(.web) == true ? query : nil)
    }

    /// What was written, as a card the lens can show, or nil for none and for one already shown.
    private func shown(_ written: String) async -> (text: String, kind: String)? {
        func tidy(_ text: String) -> String { text.split(whereSeparator: \.isWhitespace).joined(separator: " ") }
        var text = tidy(written)
        guard !rules("isNone", .string(text)).bool else { return nil }
        if prompts.tooLong(text) {
            if let shorter = (try? await quick(prompts.shorter, text, 100)).map(tidy), !shorter.isEmpty, shorter.count < text.count { text = shorter }
            text = rules.text("fitCard", .string(text))
        }
        guard !text.isEmpty, !cards.contains(where: { $0.lowercased() == text.lowercased() }) else { return nil }
        cards = (cards + [text]).suffix(20)
        return (text, rules.text("cardKind", .string(text)))
    }

    private func lookedUp(_ lines: [String], _ query: String) async -> JSONValue {
        looking = (looking + [query]).suffix(4)
        defer { looking.removeAll { $0 == query } }
        guard let found = try? await search(parts.ai(), .cards, prompts.lookup, prompts.lookup(query, prompts.card(lines, shown: cards, looking: looking))), let made = await shown(found) else { return Self.nothing }
        // Whatever kind it reads as, something found on the web is an answer.
        return ["card": .string(made.text), "kind": "card"]
    }

    /// relay/server.mjs, `remind`.
    private func reminder(_ card: String) async -> JSONValue {
        guard let text = try? await parts.ai().ask(AIRequest(purpose: .reminders, tier: .smart, system: prompts.reminder, user: prompts.reminder(card, parts.now()),
                                                            maxTokens: 1000, timeout: .seconds(30))).words() else { return Self.nothing }
        let item = rules("reminderIn", .string(text))
        guard item["title"]?.string?.isEmpty == false else { return Self.nothing }
        return ["card": "", "kind": "", "reminders": [item]]
    }

    // MARK: Translation

    /// The languages that can be picked, by the letters Lens has for them, and what each is to the recogniser.
    static let tongues = ["de": "de-DE", "es": "es-ES", "fr": "fr-FR", "hi": "hi-IN", "it": "it-IT", "mr": "mr-IN", "en": "en-US"]
    static func name(_ code: String) -> String { Locale(identifier: "en").localizedString(forLanguageCode: code) ?? code }

    /// `Relay.translate`. The phone's own translation is asked first, which sends nothing anywhere; the account where that
    /// does not know the languages, and always for how to say something. `own` is where the wearer was speaking, by the glasses.
    /// `hearing` has been listening while the sentence was being said (`listen`), and `heard` is told the words of a
    /// finished sentence before they are translated.
    func translate(_ sentence: HeardSentence, _ how: TranslateOptions, own: String? = nil, hearing: LiveHearing? = nil,
                   heard: (@Sendable (String) -> Void)? = nil) async throws -> JSONValue {
        let clock = ContinuousClock(), began = clock.now
        let words = OSAllocatedUnfairLock(initialState: ContinuousClock.Instant?.none)
        let made = try await translated(sentence, how, own, hearing) { text in
            words.withLock { $0 = clock.now }
            heard?(text)
        }
        guard how.timed, !how.partial, var reply = made.object else { return made }
        let end = clock.now, at = words.withLock { $0 } ?? end
        reply["ms"] = ["heard": .int(Self.ms(at - began)), "translated": .int(Self.ms(end - at))]
        return .object(reply)
    }

    private static func ms(_ time: Duration) -> Int { Int(time / .milliseconds(1)) }

    /// Listens to a sentence while it is still being said, once it is known in which language: `own` says whose voice it is so far.
    /// `words` is told what has been made out, each time that changes. Nil while the language is not known.
    func listen(_ how: TranslateOptions, own: String?, words: @escaping @Sendable (String) -> Void) async -> LiveHearing? {
        let whose = own.flatMap(Self.share).map { rules.text("ownVerdict", ["frames": .int($0.frames), "own": .int($0.own)]) } ?? ""
        let pair = how.from.split(separator: "-").map(String.init)
        let language: String? = if how.from == "auto" {
            await tongue.ear(session: how.session, whose: whose)
        } else if pair.count == 2, whose != "other" {
            whose == "wearer" ? parts.settings().language : nil
        } else {
            pair.first.flatMap { Self.tongues[$0] }
        }
        return language.map { LiveHearing($0, parts, words: words) }
    }

    /// The same for one thing said in the wearer's own language, with nothing translated.
    func listen(words: @escaping @Sendable (String) -> Void) -> LiveHearing { LiveHearing(parts.settings().language, parts, words: words) }

    private func translated(_ sentence: HeardSentence, _ how: TranslateOptions, _ own: String?, _ hearing: LiveHearing?,
                            _ told: @escaping @Sendable (String) -> Void) async throws -> JSONValue {
        if how.partial, let hearing { return try await draft(hearing) }
        if how.from == "auto" {
            // Not known from a sentence so far, unless it is being listened to: which language it is in is only told from the whole.
            if how.partial { return ["heard": "", "english": ""] }
            return try await tongue.translate(sentence, say: how.say, session: how.session, own: own, hearing: hearing, heard: told)
        }
        let pair = how.from.split(separator: "-").map(String.init)
        guard let code = pair.first, let language = Self.tongues[code] else { throw AIError(kind: .settings, message: Self.pickLanguage) }
        let now = parts.now()
        if now.timeIntervalSince(spoken.at) > 120 || how.from != spoken.from { spoken.lines = [] }
        spoken.from = how.from
        if how.partial { return try await draft(sentence, code, language, both: pair.count == 2) }

        let (heard, english) = pair.count == 2 ? try await either(sentence, language, own, hearing) : (try await hear(sentence, in: language, hearing).text, code == "en")
        guard !heard.isEmpty else { return ["heard": "", "english": ""] }
        told(heard)
        let made = try await render(heard, code, english: english, both: pair.count == 2, say: how.say)
        spoken.lines = (spoken.lines + [heard]).suffix(6)
        spoken.at = parts.now()
        return made
    }

    /// The words made out so far, in English, only where the phone can do that by itself. The words are not given: they are
    /// on the glasses already.
    private func draft(_ hearing: LiveHearing) async throws -> JSONValue {
        let words = hearing.words, code = AnyTongue.apple(AnyTongue.code(hearing.language))
        guard code != "en", !words.isEmpty, let english = try await onPhone(words, code, "en") else { return ["heard": "", "english": ""] }
        return ["heard": "", "english": .string(english)]
    }

    /// The sentence so far, only where the phone can do all of it: it is asked for twice a second.
    private func draft(_ sentence: HeardSentence, _ code: String, _ language: String, both: Bool) async throws -> JSONValue {
        guard !both, code != "en", await parts.translation.state(from: code, to: "en") == .ready else { return ["heard": "", "english": ""] }
        let heard = try await hear(sentence, in: language).text
        return ["heard": "", "english": .string(heard.isEmpty ? "" : try await parts.translation.translate(heard, from: code, to: "en"))]
    }

    /// What was said in a conversation both ways, and whether it was in English. The wearer speaks English: plainly
    /// their voice, or plainly not, settles it, and otherwise it is the language the recogniser is surer of.
    private func either(_ sentence: HeardSentence, _ language: String, _ own: String?, _ hearing: LiveHearing?) async throws -> (String, Bool) {
        let mine = parts.settings().language
        let settled: Bool? = switch own.flatMap(Self.share).map({ rules.text("ownVerdict", ["frames": .int($0.frames), "own": .int($0.own)]) }) {
        case "wearer": true
        case "other": false
        default: nil
        }
        if let settled {
            let heard = try await hear(sentence, in: settled ? mine : language, hearing).text
            if !heard.isEmpty { return (heard, settled) }
        }
        let theirs = try await hear(sentence, in: language)
        let ours = try await hear(sentence, in: mine)
        let english = theirs.text.isEmpty || (!ours.text.isEmpty && ours.sureness > theirs.sureness)
        return english ? (ours.text, true) : (theirs.text, false)
    }

    /// How much of a sentence the glasses marked as the wearer's: "<20 ms pieces>.<a bit each, in hex>" (relay/own.mjs).
    static func share(_ marks: String) -> (frames: Int, own: Int)? {
        // What the bone-conduction pickup said, after a "~", is for the relay's transcript only.
        let halves = marks.prefix { $0 != "~" }.split(separator: ".", omittingEmptySubsequences: false)
        guard halves.count == 2, let frames = Int(halves[0]), (1...30_000).contains(frames), halves[1].count == (frames + 3) / 4 else { return nil }
        let digits = halves[1].compactMap(\.hexDigitValue)
        guard digits.count == halves[1].count else { return nil }
        return (frames, (0..<frames).count { digits[$0 / 4] >> (3 - $0 % 4) & 1 == 1 })
    }

    private func render(_ heard: String, _ code: String, english: Bool, both: Bool, say: Bool) async throws -> JSONValue {
        guard both, english else {
            if english { return ["heard": .string(heard), "english": .string(heard)] }
            var made: [String: JSONValue] = ["heard": .string(heard)]
            if both { made["spoken"] = .string(code) }
            if let own = try? await onPhone(heard, code, "en") {
                made["english"] = .string(own)
                return .object(made)
            }
            let text = try await ask(both ? code : "", heard, needs: "Translating \(Self.name(code))")
            made["english"] = .string(text)
            return .object(made)
        }
        let drawn = rules("SAID")[code]?["drawn"]?.bool ?? false
        let plain: JSONValue? = if say || !drawn { nil } else { (try? await onPhone(heard, "en", code)).map { ["heard": .string(heard), "english": .string($0)] } }
        if let plain { return plain }
        do {
            guard say || !drawn else { return ["heard": .string(heard), "english": .string(try await ask(code, heard, needs: "Translating into \(Self.name(code))"))] }
            return try await said(heard, code)
        } catch let error as AIError {
            // Without the account there is no telling how to say it, but the phone may still know what it is.
            guard drawn, let own = try? await onPhone(heard, "en", code) else { throw error }
            return ["heard": .string(heard), "english": .string(own)]
        }
    }

    private func onPhone(_ text: String, _ from: String, _ to: String) async throws -> String? {
        guard await parts.translation.state(from: from, to: to) == .ready else { return nil }
        let made = try await parts.translation.translate(text, from: from, to: to).trimmingCharacters(in: .whitespacesAndNewlines)
        return made.isEmpty ? nil : made
    }

    private func put(_ system: String, _ heard: String, needs: String) async throws -> String {
        let ai = parts.ai()
        guard ai.account != nil else { throw AIError(kind: .noKey, message: "\(needs) needs an AI key, or Apple's translation of it: see Settings, This phone.") }
        return try await ai.ask(AIRequest(purpose: .translate, tier: .smart, system: system, user: prompts.translate(line: heard, after: spoken.lines), maxTokens: 1500, timeout: .seconds(25), retries: 1)).words()
    }

    private func ask(_ other: String, _ heard: String, needs: String) async throws -> String {
        let text = try await put(prompts.translate(other, parts.settings().terms), heard, needs: needs)
        return rules("isNone", .string(text)).bool ? "" : text
    }

    /// The wearer's English in the other language, with how to say it (relay/translate.mjs).
    private func said(_ heard: String, _ code: String) async throws -> JSONValue {
        var reply = ""
        var made = JSONValue.null
        for turn in 0..<2 {
            reply = try await put(prompts.say(code, parts.settings().terms, again: turn > 0), heard, needs: "How to say it in \(Self.name(code))")
            made = rules("sayParsed", .string(reply), .string(code))
            // Asked once more, plainly, when Marathi came back as Hindi or Hindi as Marathi.
            guard made["spoken"]?.string == "en", rules("wrongTongue", made["translation"] ?? "", .string(code)).bool else { break }
        }
        let rendering = made["translation"] ?? ""
        switch made["spoken"]?.string {
        case nil: return ["heard": .string(heard), "english": .string(rules("isNone", .string(reply)).bool ? "" : reply)]
        case "none": return ["heard": .string(heard), "english": "", "spoken": "none"]
        case "en": break
        case let other?: return ["heard": .string(heard), "english": rendering, "spoken": .string(other)]
        }
        let phrases = made["phrases"]?.array ?? []
        let cards = rules("sayCards", .array(phrases), .string(code))
        var whole: [String: JSONValue] = ["heard": .string(heard), "english": rendering, "spoken": "en", "native": rendering]
        if cards.array?.isEmpty == false {
            func all(_ part: String) -> String { phrases.compactMap { $0[part]?.string }.filter { !$0.isEmpty }.joined(separator: " ") }
            whole["say"] = .string(all("say"))
            whole["gloss"] = .string(all("means").isEmpty ? heard : all("means"))
            whole["cards"] = cards
        }
        return .object(whole)
    }

    // MARK: The dashboard

    /// `Relay.glance`, as far as the phone knows it: the weather, the calendar, Reminders and the last answer.
    func glance() async -> JSONValue {
        let day = await parts.day()
        return day.glance(last: last, parts.now())
    }

    static func stamp(_ date: Date) -> String { date.formatted(Date.ISO8601FormatStyle(includingFractionalSeconds: true)) }
}

/// The phone's own translation, or a stand-in for it.
protocol PhoneTranslating: Sendable {
    func state(from: String, to: String) async -> PhoneTranslation.State
    func translate(_ text: String, from: String, to: String) async throws -> String
}

extension PhoneTranslation: PhoneTranslating {}

/// As `Relay.translate` takes them.
struct TranslateOptions: Sendable, Equatable {
    /// The language spoken, "de", "de-en" for a conversation both ways, or "auto" for any language, both ways.
    var from: String
    /// The sentence is still being said.
    var partial = false
    /// How to say it in the other language is wanted too.
    var say = false
    /// One run of Translate: what was learnt of the language is kept for that long.
    var session = ""
    /// How long it took is wanted in the reply too, as `ms`.
    var timed = false
}
