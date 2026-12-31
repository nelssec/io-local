import Foundation

/// Everything a model is told and the glasses say, in one place: which of the shared prompts (shared/prompts/prompts.json)
/// is used for what, and with which values. The words themselves are only there.
struct AskPrompts: Sendable {
    let rules: BrainRules

    private func prompt(_ id: String, _ values: JSONValue = [:]) -> String { rules.text("prompt", .string(id), values) }

    // MARK: A question

    var ask: String { prompt("ask") }
    func ask(_ question: String, place: String) -> String { prompt("ask.user", ["question": .string(question), "where": .string(place)]) }

    /// How to answer in a conversation, after the prompt of whatever answers.
    var talk: String { prompt("talk") }
    /// What was said before, in front of the question; "" when nothing was.
    func before(_ turns: JSONValue) -> String { rules.text("talkSaid", turns) }

    /// Which kind of thing was said, by the tool it reaches for.
    var sort: String { prompt("ask.sort") }
    func sort(_ question: String, _ now: Date) -> String { prompt("ask.sort.user", ["now": .string(time(now)), "question": .string(question)]) }
    var tools: [AITool] {
        (rules("tools").array ?? []).compactMap { one in
            guard let name = one["name"]?.string, let about = one["description"]?.string, let input = one["input_schema"] else { return nil }
            return AITool(name: name, description: about, input: input)
        }
    }

    var web: String { prompt("ask.web") }
    func web(_ question: String, _ query: String, place: String, _ now: Date) -> String {
        prompt("ask.web.user", ["now": .string(time(now)), "where": .string(place), "question": .string(question), "query": .string(query)])
    }

    private func time(_ now: Date) -> String { rules.text("nowWords", .time(now)) }

    // MARK: Cards

    private var most: Int { rules("CARD_MAX").int ?? 120 }
    func card(_ terms: [String]) -> String { prompt("cards", ["cardMax": .int(most)]) + known(terms) }
    func card(_ lines: [String], shown: [String], looking: [String]) -> String {
        rules.text("cardMaterial", ["shown": .strings(shown), "looking": .strings(looking), "lines": .strings(lines)])
    }
    var lookup: String { prompt("cards.lookup", ["cardMax": .int(most)]) }
    func lookup(_ query: String, _ material: String) -> String { prompt("cards.lookup.user", ["material": .string(material), "query": .string(query)]) }
    var shorter: String { prompt("cards.shorter", ["shortMax": .int(most - 20)]) }
    func tooLong(_ card: String) -> Bool { card.utf16.count > most }

    /// Makes a reminder out of a card.
    var reminder: String { prompt("reminder") }
    func reminder(_ card: String, _ now: Date) -> String { rules.text("reminderMaterial", .string(card), .time(now)) }

    // MARK: Translation

    /// `other` is the other language of a conversation both ways, or "" for into English from whatever it is.
    func translate(_ other: String, _ terms: [String]) -> String { rules.text("translateRules", .string(other)) + rest(false, terms) }
    /// With how to say it. `again` when the last answer was in the wrong language.
    func say(_ other: String, _ terms: [String], again: Bool) -> String {
        rules.text("sayRules", .string(other)) + (again ? prompt("say.again", ["language": .string(PhoneMind.name(other))]) : "") + rest(true, terms)
    }
    func translate(line: String, after earlier: [String]) -> String { rules.text("translateMaterial", .strings(earlier), .string(line)) }

    func rest(_ json: Bool, _ terms: [String]) -> String { rules.text("translateRest", .bool(json)) + known(terms) }
    private func known(_ terms: [String]) -> String { terms.isEmpty ? "" : prompt("terms", ["terms": .string(terms.joined(separator: ", "))]) }

    // MARK: Said on the glasses

    func thinking(_ name: String) -> String { prompt("said.thinking", ["assistant": .string(name)]) }
    func goOn(_ name: String) -> String { prompt("said.goOn", ["assistant": .string(name)]) }
    func notLookedUp(_ answer: String) -> String { prompt("said.notLookedUp", ["answer": .string(answer)]) }
    var lookupFailed: String { prompt("said.lookupFailed") }
    var failed: String { prompt("said.failed") }
}
