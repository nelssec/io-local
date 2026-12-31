import Foundation

/// "Remind me later", pressed on the glasses: a to-do that is called by its time until the words said right after it are text.
enum LaterWords {
    /// What is said after the press belongs to it for this long, and is looked at a little after that.
    static let after: TimeInterval = 20
    static let settled: TimeInterval = 45
    /// Kept sound is turned into text at home at the latest, on most days. After this long nothing is looked for any more.
    static let gone: TimeInterval = 7 * 86_400
    private static let most = 80

    static func title(_ made: Date, calendar: Calendar = .current) -> String {
        let form = DateFormatter()
        form.locale = Locale(identifier: "en_US_POSIX")
        (form.calendar, form.timeZone) = (calendar, calendar.timeZone)
        form.dateFormat = "MMM d HH:mm"
        return "Remind me later, \(form.string(from: made))"
    }

    /// What it is about, from the lines said since. Nil when there is nothing in them. Another's words are not taken where
    /// the wearer's own are known.
    static func title(from lines: [(text: String, own: Bool?)]) -> String? {
        let own = lines.filter { $0.own == true }
        var words = (own.isEmpty ? lines.filter { $0.own != false } : own).map(\.text).joined(separator: " ")
            .split(whereSeparator: \.isWhitespace).joined(separator: " ")
        // The first thing said, whole.
        words.enumerateSubstrings(in: words.startIndex..., options: .bySentences) { sentence, _, _, stop in
            guard let sentence, let said = start(sentence) else { return }
            (words, stop) = (said, true)
        }
        guard let said = start(words) else { return nil }
        guard said.count > most else { return said }
        let head = said.prefix(most)
        return head[..<(head.lastIndex(of: " ") ?? head.endIndex)] + "..."
    }

    /// Without what only leads up to it.
    private static func start(_ sentence: String) -> String? {
        var rest = sentence.trimmingCharacters(in: .whitespacesAndNewlines.union(.punctuationCharacters))
        let leads = ["um", "uh", "okay", "ok", "so", "please", "hey claude", "remind me later", "remind me to", "remind me about", "remind me that", "remind me", "i need to", "i have to", "don't let me forget to", "don't forget to"]
        // A whole word of them, whatever stands behind it: "Um. Okay, so".
        while let lead = leads.first(where: { lead in rest.lowercased().hasPrefix(lead) && rest.dropFirst(lead.count).first?.isLetter != true && rest.dropFirst(lead.count).first != "'" }) {
            rest = String(rest.dropFirst(lead.count)).trimmingCharacters(in: .whitespaces.union(.punctuationCharacters))
        }
        guard rest.count > 2 else { return nil }
        return rest.prefix(1).uppercased() + rest.dropFirst()
    }
}
