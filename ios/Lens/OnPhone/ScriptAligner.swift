import Foundation

/// Finds the place in a script from what a recogniser makes of the wearer reading it aloud.
///
/// The last dozen words heard are laid beside the script around the place it is at, as two texts are
/// compared: words may be left out, put in or heard wrong. The best stretch that ends at a word just heard says where
/// the wearer is. How much has to match grows with how far that is from here, so talk that is not in the script moves
/// nothing, and a sentence left out or read again does. What a recogniser takes back later moves nothing back.
///
/// Words are counted as the glasses count them: split at spaces and line breaks (`words(of:)`).
struct ScriptAligner {
    /// In words. The scores are twice the weight of a word (1 from four letters, less for shorter ones).
    enum Limits {
        /// Heard words looked at.
        static let tail = 12
        /// Script looked at either way, and when nothing has fitted for `lostAfter` heard words.
        static let window = 40, wide = 150, lostAfter = 10
        /// Up to here is reading on; up to `near`, a few words left out; further on, a sentence.
        static let step = 4, near = 12
        /// Reading a few words again moves nothing; `line` words back is still nearby.
        static let stumble = 3, line = 8
        /// Words in a row that do not fit, before a stretch is over.
        static let misses = 4
    }

    struct Need: Equatable {
        var words: Int, score: Double
        /// Seen twice, the second time with more words, while the recogniser may still take it back.
        var twice: Bool
    }

    /// What must match to go `by` words on (or back, below 0). Nil: that is no move.
    static func need(by distance: Int) -> Need? {
        switch distance {
        case -Limits.stumble...0: nil
        case 1...Limits.step: Need(words: 2, score: 2.5, twice: false)
        case 1...Limits.near: Need(words: 3, score: 4.5, twice: false)
        case 1...Limits.window: Need(words: 4, score: 5.5, twice: true)
        case -Limits.line..<0: Need(words: 4, score: 6, twice: false)
        case -Limits.window..<0: Need(words: 5, score: 8, twice: true)
        default: Need(words: 6, score: 10, twice: true)
        }
    }

    enum Heard: Equatable {
        /// Nothing of the script.
        case nothing
        /// It is being read, at this place or a new one.
        case reading
    }

    private struct Token {
        var letters: [UInt16]
        /// The word of the script it is part of.
        var word: Int
        var weight: Double { letters.count >= 4 ? 1 : letters.count == 3 ? 0.7 : 0.5 }
    }

    /// Words in the script.
    let count: Int
    /// The word that is said next, from 0; `count` when all has been said.
    private(set) var position = 0
    /// Words a minute as it is being read; nil until that can be told.
    private(set) var pace: Int?

    private let script: [Token]
    private let speller: Speller
    /// The token of the script that is said next.
    private var next = 0
    /// The last settled tokens, how many there have been in all, and those that may still change.
    private var settled: [[UInt16]] = []
    private var settledCount = 0
    private var loose: [[UInt16]] = []
    /// Heard tokens before this one (counted from the start) are not looked at: the wearer went elsewhere by hand.
    private var from = 0
    /// How many had been heard when the script last fitted.
    private var anchor = 0
    private var pending: (token: Int, heard: Int)?
    private var steps: [(at: Double, word: Int)] = []

    init(words: [String], language: String) {
        speller = Speller(language: language)
        count = words.count
        var tokens: [Token] = []
        for (at, word) in words.enumerated() { tokens += speller.tokens(word).map { Token(letters: $0, word: at) } }
        script = tokens
    }

    /// As `split_ascii_whitespace` in the firmware does it.
    static func words(of text: [UInt8]) -> [String] {
        text.split { $0 == 0x20 || (0x09...0x0D).contains($0) && $0 != 0x0B }.map { String(decoding: $0, as: UTF8.self) }
    }

    /// The glasses count words by the spaces between them, and some languages have none.
    static func canFollow(_ words: [String]) -> Bool {
        let letters = words.reduce(0) { $0 + $1.count }
        return !words.isEmpty && letters / words.count <= 20
    }

    /// Names in the script, for the recogniser to listen for: words with a capital that do not begin a sentence.
    static func names(in words: [String], most: Int = 80) -> [String] {
        var found: [String] = []
        var begins = true
        for word in words {
            let bare = word.trimmingCharacters(in: .punctuationCharacters)
            if !begins, bare.count > 2, bare.first?.isUppercase == true, !found.contains(bare) { found.append(bare) }
            begins = word.last.map { ".!?:\u{201D}\"".contains($0) } ?? begins
            if found.count == most { break }
        }
        return found
    }

    /// The wearer went to this word by hand: what was heard before says nothing any more.
    mutating func move(to word: Int) {
        next = script.firstIndex { $0.word >= word } ?? script.count
        position = min(max(word, 0), count)
        from = settledCount + loose.count
        anchor = from
        (pending, pace, steps) = (nil, nil, [])
    }

    /// What has been made out since the last settled words. `settled`: this will not change, and is not given again. `at` is
    /// a clock in seconds, for the pace.
    mutating func hear(_ text: String, settled isSettled: Bool, at now: Double) -> Heard {
        let tokens = text.split(whereSeparator: \.isWhitespace).flatMap { speller.tokens(String($0)) }
        if isSettled {
            settled = Array((settled + tokens).suffix(Limits.tail))
            settledCount += tokens.count
            loose = []
        } else {
            loose = tokens
        }
        // Nothing new: what was judged before is not judged again.
        guard !tokens.isEmpty else { return .nothing }
        let total = settledCount + loose.count
        let tail = Array((settled + loose).suffix(min(Limits.tail, max(total - from, 0))))
        guard !tail.isEmpty, !script.isEmpty else { return .nothing }
        return find(tail, endingAt: total, sure: isSettled, now)
    }

    // MARK: The comparison

    private struct Cell {
        var score = 0.0
        /// The first heard word of the stretch, and words that fit, in all and in a row at its end.
        var start = 0, words = 0, run = 0
        /// Words in a row that do not fit: at its end, and just before the row at its end.
        var misses = 0, before = 0

        func missed(_ cost: Double) -> Cell {
            guard score > cost, misses < Limits.misses else { return Cell() }
            var cell = self
            cell.score -= cost
            cell.misses += 1
            return cell
        }

        func matched(_ gain: Double, at heard: Int) -> Cell {
            var cell = score > 0 ? self : Cell(start: heard)
            if cell.misses > 0 { (cell.before, cell.run) = (cell.misses, 0) }
            (cell.score, cell.words, cell.run, cell.misses) = (cell.score + gain, cell.words + 1, cell.run + 1, 0)
            return cell
        }
    }

    private struct Found {
        var token: Int, cell: Cell, value: Double, distance: Int
        /// Heard words up to its end.
        var end: Int
    }

    private mutating func find(_ tail: [[UInt16]], endingAt total: Int, sure: Bool, _ now: Double) -> Heard {
        let reach = total - anchor >= Limits.lostAfter ? Limits.wide : Limits.window
        let low = max(next - reach, 0), high = min(next + reach, script.count)
        guard low < high else { return .nothing }
        let width = high - low, first = total - tail.count
        var rows = [[Cell]](repeating: [Cell](repeating: Cell(), count: width + 1), count: tail.count + 1)
        var best: [Found] = []
        for i in 1...tail.count {
            for j in 1...width {
                let token = script[low + j - 1]
                var cell = [rows[i - 1][j - 1].missed(0.5), rows[i - 1][j].missed(0.6), rows[i][j - 1].missed(0.6)].max { $0.score < $1.score }!
                func take(_ from: Cell, _ like: Double) {
                    let made = from.matched(like * token.weight, at: first + i - 1)
                    if made.score > cell.score { cell = made }
                }
                if let like = Self.like(tail[i - 1], token.letters) {
                    take(rows[i - 1][j - 1], like)
                } else {
                    // "every one" for "everyone", and the other way round.
                    if i > 1, tail[i - 2] + tail[i - 1] == token.letters { take(rows[i - 2][j - 1], 2) }
                    if j > 1, script[low + j - 2].letters + token.letters == tail[i - 1] { take(rows[i - 1][j - 2], 2) }
                }
                rows[i][j] = cell
                // Only what ends with a word just heard, and with more than one short word that may be there by chance.
                guard i + 2 >= tail.count, cell.misses == 0, cell.run >= 2 || (cell.before <= 1 && token.weight == 1) else { continue }
                let distance = low + j - next
                best.append(Found(token: low + j - 1, cell: cell, value: cell.score - 0.03 * Double(abs(distance)) - (distance < 0 ? 0.5 : 0),
                                  distance: distance, end: first + i))
            }
        }
        guard let top = best.max(by: { ($0.value, $0.token) < ($1.value, $1.token) }) else { return .nothing }
        guard let need = Self.need(by: top.distance) else {
            // Here already.
            guard top.cell.words >= 2, top.cell.score >= 2.5 else { return .nothing }
            anchor = max(anchor, top.end)
            pending = nil
            return .reading
        }
        // The very next word is enough, if it is not a short one.
        let begins = top.distance == 1 && script[top.token].weight == 1
        guard begins || (top.cell.words >= need.words && top.cell.score >= need.score) else { return .nothing }
        if top.distance > Limits.step || top.distance < 0 {
            // Said twice in the script: which one it is, the words after it tell.
            if best.contains(where: { abs($0.token - top.token) > Limits.stumble && $0.value > top.value - 0.8 && $0.cell.words >= need.words }) { return .nothing }
            // Back only for words said since the place was last sure, not for those that led to it.
            if top.distance < 0, top.cell.start < anchor { return .nothing }
            if need.twice, !sure {
                if let was = pending, total - was.heard > Limits.tail { pending = nil }
                guard let was = pending, abs(was.token - top.token) <= Limits.step, total > was.heard else {
                    if pending.map({ abs($0.token - top.token) > Limits.step }) ?? true { pending = (top.token, total) }
                    return .nothing
                }
            }
        }
        go(to: top, now)
        anchor = top.end
        return .reading
    }

    private mutating func go(to found: Found, _ now: Double) {
        pending = nil
        next = found.token + 1
        position = next < script.count ? script[next].word : count
        // The pace is of reading on without a stop.
        if found.distance < 0 || found.distance > Limits.near || steps.last.map({ now - $0.at > 2 }) ?? false { steps = [] }
        steps.append((now, position))
        while let one = steps.first, now - one.at > 8 { steps.removeFirst() }
        if let one = steps.first, now - one.at >= 2.5 {
            let measured = Double(position - one.word) * 60 / (now - one.at)
            let clamped = min(max(measured, 60), 240)
            pace = Int((pace.map { Double($0) * 0.7 + clamped * 0.3 } ?? clamped).rounded())
        }
    }

    // MARK: Words that are alike

    /// 2 for the same word, 1.2 for one that is nearly the same, nil for another.
    private static func like(_ a: [UInt16], _ b: [UInt16]) -> Double? {
        if a == b { return 2 }
        let long = max(a.count, b.count), short = min(a.count, b.count)
        guard short >= 4, long - short <= 2 else { return nil }
        return apart(a, b) <= (long >= 8 ? 2 : 1) ? 1.2 : nil
    }

    private static func apart(_ a: [UInt16], _ b: [UInt16]) -> Int {
        var row = Array(0...b.count)
        for i in a.indices {
            var corner = row[0]
            row[0] = i + 1
            for j in b.indices {
                let above = row[j + 1]
                row[j + 1] = min(above + 1, row[j] + 1, corner + (a[i] == b[j] ? 0 : 1))
                corner = above
            }
        }
        return row[b.count]
    }

    /// Words without case, accents and punctuation, and numbers as they are said.
    private final class Speller {
        private let numbers = NumberFormatter()
        private var known: [String: [[UInt16]]] = [:]

        init(language: String) {
            numbers.numberStyle = .spellOut
            numbers.locale = Locale(identifier: language)
        }

        func tokens(_ word: String) -> [[UInt16]] {
            if let made = known[word] { return made }
            let made = Self.plain(word).flatMap { part -> [String] in
                guard part.first?.isNumber == true else { return [part] }
                guard part.count <= 12, let value = Int(part), let said = numbers.string(from: NSNumber(value: value)) else { return [part] }
                return Self.plain(said)
            }.map { Array($0.utf16) }
            if known.count > 6000 { known = [:] }
            known[word] = made
            return made
        }

        /// The runs of letters and of digits in it. "1,250" is one number, "10:30" two, and "21st" is 21.
        private static func plain(_ word: String) -> [String] {
            let all = Array(word.folding(options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], locale: nil))
            var parts: [String] = []
            var at = 0
            func digit(_ at: Int) -> Bool { at < all.count && all[at].isNumber }
            while at < all.count {
                var part = ""
                if digit(at) {
                    while digit(at) || (at < all.count && ",.".contains(all[at]) && digit(at + 1) && digit(at + 2) && digit(at + 3) && !digit(at + 4)) {
                        if digit(at) { part.append(all[at]) }
                        at += 1
                    }
                    parts.append(part)
                    // "st", "th", "s"
                    var end = at
                    while end < all.count, all[end].isLetter { end += 1 }
                    if end - at <= 2 { at = end }
                } else if all[at].isLetter {
                    while at < all.count, all[at].isLetter || "'\u{2019}".contains(all[at]) {
                        if all[at].isLetter { part.append(all[at]) }
                        at += 1
                    }
                    parts.append(part)
                } else {
                    at += 1
                }
            }
            return parts
        }
    }
}

/// One line at a time, the last word of a line may be the one the recogniser gets wrong, and then nothing would bring the
/// next. So: one word that fits nowhere right after one that did, and then silence, is told to the glasses. They go on
/// only if exactly one word of the line was left. A pause before the last word is not this, nor is talk of more words.
struct LastWord: Sendable {
    static let rest = 1.2

    /// How many words the text had when its last one fitted.
    private var fitted: Int?
    private var since: Double?

    /// What the recogniser has made of this stretch of speech, and whether `ScriptAligner` found its place by it.
    mutating func heard(_ text: String, fits: Bool, settled: Bool, at clock: Double) {
        let count = text.split(whereSeparator: \.isWhitespace).count
        if fits { (fitted, since) = (count, nil) }
        else if let fitted {
            if count == fitted + 1 { since = since ?? clock }
            else if count > fitted + 1 { (self.fitted, since) = (nil, nil) }
        }
        // The next stretch is counted from nothing.
        if settled, fitted != nil { fitted = 0 }
    }

    /// True once for each such word.
    func due(at clock: Double) -> Bool { since.map { clock - $0 >= Self.rest } ?? false }

    mutating func told() { (fitted, since) = (nil, nil) }
}
