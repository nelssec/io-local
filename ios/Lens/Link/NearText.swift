import Foundation

/// The words around a search for a place that begins on the glasses' Navigation page: what was said becomes what to look for, and what
/// Apple Maps found becomes a short list (`FIELD_NAV_NEAR` on the glasses).
enum NearText {
    static let most = 6
    static let unheard = "Didn't catch that"
    static let openLens = "Open Lens on your phone to go there"

    /// "Find me the nearest petrol station." asks for "petrol station".
    static func wanted(_ said: String) -> String {
        var words = said.trimmingCharacters(in: .whitespacesAndNewlines.union(.punctuationCharacters))
        let before = ["please ", "can you ", "could you ", "find me ", "find ", "search for ", "look for ", "show me ", "take me to ", "navigate to ", "directions to ",
                      "drive to ", "walk to ", "go to ", "where is ", "where's ", "the nearest ", "the closest ", "nearest ", "closest ", "a ", "an ", "the ", "some "]
        let after = [" near me", " nearby", " close by", " around here", " near here", " please"]
        var changed = true
        while changed {
            changed = false
            for start in before where words.count > start.count && words.lowercased().hasPrefix(start) {
                words = String(words.dropFirst(start.count))
                changed = true
            }
            for end in after where words.count > end.count && words.lowercased().hasSuffix(end) {
                words = String(words.dropLast(end.count))
                changed = true
            }
        }
        return words.trimmingCharacters(in: .whitespaces.union(.punctuationCharacters))
    }

    static func looking(_ wanted: String) -> String { line("Looking for \(wanted)") }
    static func nothing(_ wanted: String) -> String { line("Nothing found for \(wanted)") }

    /// The nearest first, each with how far it is in a straight line.
    static func list(_ wanted: String, _ found: [(name: String, metres: Double)], imperial: Bool) -> String {
        ([line(wanted)] + found.prefix(most).map { NavMap.length($0.metres, imperial: imperial) + " " + GlassesWire.text($0.name, bytes: 23) })
            .joined(separator: GlassesWire.separator)
    }

    private static func line(_ words: String) -> String { GlassesWire.text(words, bytes: 44) }
}
