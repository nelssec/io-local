import Foundation
import NaturalLanguage

/// Translate with no language picked, on the phone alone: the other person's language is learnt from what they say, or the wearer
/// names it aloud, and what the wearer then says in English comes back in it. The relay does the same in `POST /api/translate`
/// with `two=1`, and the rules are the ones shared with it (`toldTongue`, `seenTongue`, `learnTongue`, `autoRules`).
///
/// One thing differs. The relay's Whisper writes down any language and says which it was. Apple's recogniser is made for one language at a
/// time, so here a sentence is given to that of each language on this phone, and the one that is surest of what it wrote is
/// taken. So only languages whose speech was fetched from Apple can be told apart, and iOS keeps few at a time.
actor AnyTongue {
    /// At most this many besides English are listened for. iOS lets an app hold five at once (`AssetInventory.maximumReservedLocales`), and
    /// with more, each sentence would have languages let go of and taken again.
    static let most = 4
    /// Below this the language that was expected was probably not the one spoken, and the others are tried.
    static let sure = 0.6

    private let parts: PhoneMind.Parts
    private let rules: BrainRules
    private let prompts: AskPrompts
    /// { tongue, rival, at }, as `learnTongue` keeps it.
    private var pair: JSONValue = [:]
    private var session = ""
    private var lines: [String] = []
    private var at = Date.distantPast

    init(_ parts: PhoneMind.Parts, rules: BrainRules) {
        (self.parts, self.rules) = (parts, rules)
        prompts = AskPrompts(rules: rules)
    }

    func forget() { (pair, lines, at) = ([:], [], .distantPast) }

    /// "de": "de-DE", of what is on this phone now, English left out. Of one language spoken in several countries the usual one is
    /// taken, or else the wearer's own country's, or the first.
    static func heard(_ all: [OnPhoneSpeech.Language]) -> [(code: String, id: String)] {
        let ready = all.filter { $0.state == .ready }
        let country = Locale.current.region?.identifier ?? ""
        var found: [String: String] = [:]
        for one in ready {
            let code = code(one.id)
            guard code != "en", code != "mul" else { continue }
            let better = one.id == PhoneMind.tongues[code] || (one.id.hasSuffix("-" + country) && found[code] != PhoneMind.tongues[code])
            if found[code] == nil || better { found[code] = one.id }
        }
        return found.sorted { $0.key < $1.key }.prefix(most).map { (code: $0.key, id: $0.value) }
    }

    /// The letters the shared rules have for a language Apple names.
    static func code(_ id: String) -> String {
        let code = id.split(separator: "-").first.map(String.init) ?? id
        return code == "nb" ? "no" : code
    }

    /// And the other way round, for Apple's translation.
    static func apple(_ code: String) -> String { ["no": "nb", "yue": "zh-HK"][code] ?? code }

    private struct Said { var text: String; var code: String; var score: Double }

    private func hear(_ sentence: HeardSentence, _ code: String, _ id: String, _ hearing: LiveHearing?) async throws -> Said {
        let line = try await PhoneMind.hear(sentence, in: id, parts, hearing)
        let text = line.text
        guard !text.isEmpty else { return Said(text: "", code: code, score: -1) }
        // What a recogniser makes of another language is seldom good text in its own, which tells a little more.
        let reader = NLLanguageRecognizer()
        reader.processString(text)
        let fits = reader.languageHypotheses(withMaximum: 5).first { Self.code($0.key.rawValue) == code }?.value ?? 0
        return Said(text: text, code: code, score: line.sureness * (0.8 + 0.2 * fits))
    }

    /// What to listen in while a sentence is still being said, by whose voice it is so far: nil while that, or
    /// their language, is not known.
    func ear(session: String, whose: String) async -> String? {
        if whose == "wearer" { return parts.settings().language }
        guard whose == "other", session == self.session, let code = pair["tongue"]?["code"]?.string else { return nil }
        return Self.heard(await parts.languages()).first { $0.code == code }?.id
    }

    func translate(_ sentence: HeardSentence, say: Bool, session: String, own: String?, hearing: LiveHearing? = nil,
                   heard: (@Sendable (String) -> Void)? = nil) async throws -> JSONValue {
        let known = Self.heard(await parts.languages())
        guard !known.isEmpty else { throw AIError(kind: .settings, message: PhoneMind.pickLanguage) }
        let now = parts.now(), settings = parts.settings()
        if session != self.session || now.timeIntervalSince(at) > 600 { pair = [:] }
        if session != self.session || now.timeIntervalSince(at) > 120 { lines = [] }
        self.session = session
        let whose = own.flatMap(PhoneMind.share).map { rules.text("ownVerdict", ["frames": .int($0.frames), "own": .int($0.own)]) } ?? ""

        let said = try await hear(sentence, whose, known, settings, hearing)
        guard !said.text.isEmpty else { return ["heard": "", "english": ""] }
        heard?(said.text)
        var line = said.text
        var reply: [String: JSONValue] = [:]
        if said.code == "en" {
            // The wearer naming the language aloud sets it, and is not itself translated.
            let told = whose == "other" ? .null : rules("toldTongue", .string(line))
            if let tongue = told["tongue"] {
                pair = ["tongue": tongue, "rival": .null, "at": .time(now)]
                line = told["rest"]?.string ?? ""
                OnPhoneLog.note("translate: language named aloud (\(tongue["code"]?.string ?? ""))")
            }
            if told["tongue"] != nil, line.isEmpty {
                reply = ["heard": .string(said.text), "english": "", "spoken": "en", "command": true]
            } else if whose == "other", told.isNothing {
                reply = ["heard": .string(line), "english": .string(line), "spoken": "en", "theirs": true]
            } else if let tongue = pair["tongue"], !tongue.isNothing {
                reply = try await outward(line, tongue, say, settings)
            } else {
                reply = ["heard": .string(line), "english": .string(line), "spoken": "en", "hint": .string(rules.text("prompt", "said.languageHint"))]
            }
        } else {
            let seen = rules("seenTongue", .string(said.code), .string(PhoneMind.name(said.code)), .string(line))
            let enough = rules("enoughSaid", .string(line), .number(Double(sentence.samples.count) / Double(SilenceGate.rate)))
            let learnt = rules.keeping("learnTongue", pair, seen, enough, .time(now))
            if learnt.state != .null { pair = learnt.state }
            reply = ["heard": .string(line), "english": .string(try await inward(line, said.code, settings)), "spoken": .string(said.code)]
            if learnt.value.bool { reply["learnt"] = true }
        }
        if !line.isEmpty { lines = (lines + [line]).suffix(6) }
        at = parts.now()
        if let name = pair["tongue"]?["name"] { reply["pair"] = name }
        return .object(reply)
    }

    /// The sentence in the language it was said in, as far as can be told.
    private func hear(_ sentence: HeardSentence, _ whose: String, _ known: [(code: String, id: String)], _ settings: PhoneMind.Settings, _ hearing: LiveHearing?) async throws -> Said {
        let english = try await hear(sentence, "en", settings.language, hearing)
        // The wearer speaks English here: plainly their voice settles it.
        if whose == "wearer", !english.text.isEmpty { return english }
        var best = english
        let expected = pair["tongue"]?["code"]?.string
        // The conversation's own language first; the rest only when neither it nor English seems to be it.
        for one in known.sorted(by: { $0.code == expected && $1.code != expected }) {
            if one.code != expected, expected != nil, best.score >= Self.sure { break }
            // One that cannot listen just now does not spoil the others.
            guard let said = try? await hear(sentence, one.code, one.id, hearing) else { continue }
            if said.score > best.score { best = said }
        }
        try Task.checkCancellation()
        return best
    }

    private func onPhone(_ text: String, _ from: String, _ to: String) async -> String? {
        let (from, to) = (Self.apple(from), Self.apple(to))
        guard await parts.translation.state(from: from, to: to) == .ready,
              let made = try? await parts.translation.translate(text, from: from, to: to).trimmingCharacters(in: .whitespacesAndNewlines), !made.isEmpty else { return nil }
        return made
    }

    /// Theirs, in English: by the phone, which sends nothing, or else by the account.
    private func inward(_ line: String, _ code: String, _ settings: PhoneMind.Settings) async throws -> String {
        if let made = await onPhone(line, code, "en") { return made }
        let made = try await ask(prompts.translate("", settings.terms), line, "Translating \(PhoneMind.name(code))")
        return rules("isNone", .string(made)).bool ? "" : made
    }

    /// The wearer's English in their language. How to say it takes the account; without, it is shown where the glasses can draw it.
    private func outward(_ line: String, _ tongue: JSONValue, _ say: Bool, _ settings: PhoneMind.Settings) async throws -> [String: JSONValue] {
        let code = tongue["code"]?.string ?? "", name = tongue["name"]?.string ?? ""
        let plain = await onPhone(line, "en", code).flatMap { rules("drawable", .string($0)).bool ? $0 : nil }
        if !say, let plain { return ["heard": .string(line), "english": .string(plain)] }
        do {
            var reply = "", made = JSONValue.null
            for turn in 0..<2 {
                let system = rules.text("autoRules", tongue) + (turn > 0 ? rules.text("prompt", "say.again", ["language": .string(name)]) : "") + prompts.rest(true, settings.terms)
                reply = try await ask(system, line, "How to say it in \(name)")
                made = rules("sayParsed", .string(reply), .null)
                guard made["spoken"]?.string == "en", rules("wrongTongue", made["translation"] ?? "", .string(code)).bool else { break }
            }
            guard made["spoken"]?.string == "en" else {
                // Not the form asked for: what came is taken for the rendering, as the relay does.
                return ["heard": .string(line), "english": .string(plain ?? made["translation"]?.string ?? (rules("isNone", .string(reply)).bool ? "" : reply))]
            }
            let rendering = made["translation"] ?? "", phrases = made["phrases"]?.array ?? []
            let cards = rules("sayCards", .array(phrases), .string(code), rules("LENS"), ["say": .bool(say)])
            var whole: [String: JSONValue] = ["heard": .string(line), "english": rendering, "spoken": "en", "native": rendering]
            if cards.array?.isEmpty == false {
                func all(_ part: String) -> String { phrases.compactMap { $0[part]?.string }.filter { !$0.isEmpty }.joined(separator: " ") }
                whole["say"] = .string(all("say"))
                whole["gloss"] = .string(all("means").isEmpty ? line : all("means"))
                whole["cards"] = cards
            }
            return whole
        } catch let error as AIError {
            guard let plain else { throw error }
            return ["heard": .string(line), "english": .string(plain)]
        }
    }

    private func ask(_ system: String, _ line: String, _ needs: String) async throws -> String {
        let ai = parts.ai()
        guard ai.account != nil else { throw AIError(kind: .noKey, message: "\(needs) needs an AI key, or Apple's translation of it: see Settings, This phone.") }
        return try await ai.ask(AIRequest(purpose: .translate, tier: .smart, system: system, user: prompts.translate(line: line, after: lines), maxTokens: 1500, timeout: .seconds(25), retries: 1)).words()
    }
}

/// What this phone can do of a language, and what it cannot without a relay, for the page that lists them all.
enum TongueList {
    struct Row: Sendable, Equatable, Identifiable {
        var id: String { code }
        /// As the shared rules have it: "de".
        var code: String
        var name: String
        /// What the recogniser calls it, "de-DE", or nil when the phone cannot hear it.
        var speech: String?
    }

    /// Every language that can be named aloud, and any other Apple can hear.
    static func rows(_ heard: [OnPhoneSpeech.Language], rules: BrainRules = .shared) -> [Row] {
        var speech: [String: OnPhoneSpeech.Language] = [:]
        for one in heard {
            let code = AnyTongue.code(one.id)
            guard code != "en", code != "mul" else { continue }
            guard let had = speech[code] else { speech[code] = one; continue }
            // One that is on the phone before one that is not, and then the usual country.
            if (one.state == .ready && had.state != .ready) || (one.state == had.state && one.id == PhoneMind.tongues[code]) { speech[code] = one }
        }
        let named = (rules("TONGUES").object ?? [:]).values.compactMap(\.string)
        return Set(named).union(speech.keys).map { Row(code: $0, name: PhoneMind.name($0), speech: speech[$0]?.id) }.sorted { $0.name < $1.name }
    }
}
