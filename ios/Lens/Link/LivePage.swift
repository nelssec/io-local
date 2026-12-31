import Foundation

/// What the glasses' Translate page is to show next. A half that is nil stays as it is there.
struct TranslatedLine: Sendable {
    /// How far along words are, by the number the glasses take (`takes_interim` in dashboard_wire.rs).
    enum Along: Int, Sendable {
        case finished = 0
        /// Still being said: it will change.
        case saying = 1
        /// A whole sentence whose translation is still to come.
        case said = 2
    }

    var heard: String?
    var english: String?
    var heardIs = Along.finished
    var englishIs = Along.finished
    /// Called when the glasses have it.
    var onGlasses: (@Sendable () -> Void)?

    /// Only on its way to something better: it may wait for a moment, or be left out for the next.
    var passing: Bool { (heard == nil || heardIs != .finished) && (english == nil || englishIs != .finished) }
}

/// Which words belong on the page as sentences overlap: their translations come back late and out of
/// order, while the next sentence is already being said. The translation is above and what was heard beneath;
/// the last translation stays until another takes its place.
struct LivePage: Sendable {
    /// About what the glasses show of a translation before cutting it short: four lines.
    static let holds = 150

    /// The sentence the translation above is of, the last one whose finished form arrived, and the one
    /// whose words are beneath.
    private var above = 0
    private var finished = 0
    private var beneath = 0
    /// The number of the draft last shown.
    private var draftShown = 0
    /// The draft above, by itself, or "" when a finished line is there.
    private var draft = ""
    /// A finished line that came after the next sentence had begun to show: kept in front of that
    /// sentence's drafts, and the sentence it is in front of.
    private var carried = ""
    private var carriedBefore = 0

    /// Whether most of it is in letters the glasses have: they draw no Devanagari and no Cyrillic.
    static func drawn(_ words: String) -> Bool { GlassesWire.text(words, bytes: 240).count * 2 > min(words.count, 240) }

    /// The words of a sentence, as they are made out or (`whole`) once it is over.
    mutating func words(_ words: String, of sentence: Int, whole: Bool) -> TranslatedLine? {
        guard !words.isEmpty, Self.drawn(words), sentence > finished, sentence >= beneath else { return nil }
        beneath = sentence
        return TranslatedLine(heard: words, heardIs: whole ? .said : .saying)
    }

    /// The translation of a sentence still being said, and its words where they came with it. `order` counts the drafts as they were asked for.
    mutating func draft(heard: String = "", _ english: String, of sentence: Int, order: Int) -> TranslatedLine? {
        guard !english.isEmpty, sentence > finished, sentence >= above, order > draftShown else { return nil }
        draftShown = order
        above = sentence
        draft = english
        // The finished line before it stays in front for as long as there is room for both.
        if carriedBefore != sentence || carried.count + 1 + english.count > Self.holds { carried = "" }
        // What was heard before is not what this is a translation of.
        let stale = beneath < sentence && carried.isEmpty
        let words = self.words(heard, of: sentence, whole: false)?.heard
        return TranslatedLine(heard: words ?? (stale ? "" : nil), english: carried.isEmpty ? english : carried + " " + english,
                              heardIs: .saying, englishIs: .saying)
    }

    /// A sentence's translation is there.
    mutating func finish(heard: String, english: String, of sentence: Int) -> TranslatedLine? {
        finished = max(finished, sentence)
        guard !english.isEmpty else {
            // Nothing came of it after all: its words, if they were shown, do not go on waiting for a translation.
            return sentence == beneath ? TranslatedLine(heard: heard) : nil
        }
        // The next sentence may already be on its way beneath.
        let under = sentence >= beneath
        if under { beneath = sentence }
        guard sentence >= above else {
            // The next sentence is already above. Rather than be lost, this goes in front of that
            // sentence's draft, if the two fit together.
            guard sentence == above - 1, !draft.isEmpty, english.count + 1 + draft.count <= Self.holds else { return nil }
            carried = english
            carriedBefore = sentence + 1
            return TranslatedLine(heard: under ? heard : nil, english: english + " " + draft, englishIs: .saying)
        }
        above = sentence
        carried = ""
        draft = ""
        return TranslatedLine(heard: under ? heard : nil, english: english)
    }

    /// Something else has the whole page now, on account of this sentence.
    mutating func taken(by sentence: Int) {
        finished = max(finished, sentence)
        above = max(above, sentence)
        beneath = max(beneath, sentence)
        carried = ""
        draft = ""
    }
}

/// Words on their way to something better go to the glasses at most three times a second, the newest
/// of them; finished ones go at once. The radio and the display rest in between.
struct LinePace: Sendable {
    static let least = Duration.milliseconds(333)
    private var held: TranslatedLine?
    private var last: ContinuousClock.Instant?

    /// What to show now, or how long until `due` is to be asked. Neither when that is already coming.
    mutating func take(_ line: TranslatedLine, at now: ContinuousClock.Instant) -> (show: TranslatedLine?, wait: Duration?) {
        // A half that this one leaves alone is still to be shown as the held one had it.
        var line = line
        let waiting = held
        if let waiting {
            if line.english == nil { (line.english, line.englishIs) = (waiting.english, waiting.englishIs) }
            if line.heard == nil { (line.heard, line.heardIs) = (waiting.heard, waiting.heardIs) }
        }
        held = nil
        guard line.passing, let last, now - last < Self.least else { return (line, nil) }
        held = line
        return (nil, waiting == nil ? Self.least - (now - last) : nil)
    }

    /// The one held back, unless something was shown meanwhile and it is to be asked for later.
    mutating func due(at now: ContinuousClock.Instant) -> TranslatedLine? {
        if let last, now - last < Self.least { return nil }
        defer { held = nil }
        return held
    }

    /// The glasses have been given something.
    mutating func shown(at now: ContinuousClock.Instant) { last = now }

    mutating func forget() { held = nil }
}
