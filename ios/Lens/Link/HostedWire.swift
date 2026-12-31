import Foundation

/// The messages between Lens and the glasses about hosted apps: apps whose JavaScript runs here,
/// in Lens, while the glasses only draw. The other side is `io-local-protocol/src/hosted.rs`;
/// the numbers and limits here must stay the same as there.
enum HostedWire {
    static let maxFrameBytes = 2048
    static let partBytes = 440
    static let maxApps = 8
    static let maxNameBytes = 24
    /// The glasses' number for the app that shows hosted apps (`AppId::Hosted`).
    static let appID: UInt8 = 6

    /// One app in the list on the glasses.
    struct Offer: Sendable, Equatable {
        var id: UInt16
        var icon: UInt8
        var name: String
    }

    enum Note: UInt8, Sendable { case fine = 0, resend, refused, asking }

    /// What the glasses say.
    enum Reply: Sendable, Equatable {
        case open(id: UInt16, session: UInt8)
        /// Steps of the crown, below zero for up.
        case turn(session: UInt8, steps: Int)
        case press(session: UInt8)
        case moved(session: UInt8, HostedMotion.Kinds)
        /// What the glasses look out for from now on: the answer to `motion`.
        case motion(session: UInt8, HostedMotion)
        case samples(session: UInt8, HostedMotion.Samples)
        case status(session: UInt8, shown: UInt16, gap: Int, note: Note)
        /// From the glasses' ordinary status: whether the display is on, and the app on it.
        case display(on: Bool, app: UInt8)
    }

    // MARK: To the glasses

    private static let head: [UInt8] = [1, 4]

    static func catalog(_ offers: [Offer]) -> Data {
        let offers = offers.prefix(maxApps)
        var out = head + [1, UInt8(offers.count)]
        for offer in offers {
            let name = Array(GlassesWire.text(offer.name, bytes: maxNameBytes).utf8)
            out += [UInt8(offer.id & 0xFF), UInt8(offer.id >> 8), offer.icon, UInt8(name.count)] + name
        }
        return Data(out)
    }

    /// A screen, cut into parts that each fit one frame of the link.
    static func parts(_ frame: Data, session: UInt8, rev: UInt16) -> [Data] {
        let bytes = [UInt8](frame)
        guard !bytes.isEmpty, bytes.count <= maxFrameBytes else { return [] }
        let count = (bytes.count + partBytes - 1) / partBytes
        return (0..<count).map { index in
            let from = index * partBytes
            let start = head + [2, session, UInt8(rev & 0xFF), UInt8(rev >> 8), UInt8(index), UInt8(count)]
            let total = [UInt8(bytes.count & 0xFF), UInt8(bytes.count >> 8)]
            return Data(start + total + bytes[from..<min(from + partBytes, bytes.count)])
        }
    }

    static func keepalive(session: UInt8) -> Data { Data(head + [3, session]) }
    static func close(session: UInt8) -> Data { Data(head + [4, session]) }
    static func motion(_ what: HostedMotion, session: UInt8) -> Data { Data(head + [5, session, what.kinds.rawValue, what.rate]) }

    // MARK: From the glasses

    /// `nil` for anything that is not about hosted apps.
    static func reply(in frame: RNLink.Frame) -> Reply? {
        let b = [UInt8](frame.payload)
        if frame.business == RNLink.Business.system.rawValue {
            // The glasses' status: version, tag 5, display on, app, batteries, worn, ...
            guard b.count == 10, b[0] == 1, b[1] == 5 else { return nil }
            return .display(on: b[2] == 1, app: b[3])
        }
        guard frame.business == RNLink.Business.nativeApp.rawValue, b.count >= 3, b[0] == 1, b[1] == 4 else { return nil }
        switch (b[2], b.count) {
        case (0x11, 6): return .open(id: UInt16(b[3]) | UInt16(b[4]) << 8, session: b[5])
        case (0x12, 6) where b[4] == 1: return .turn(session: b[3], steps: Int(Int8(bitPattern: b[5])))
        case (0x12, 6) where b[4] == 2: return .press(session: b[3])
        case (0x12, 6) where b[4] == 3: return .moved(session: b[3], .nod)
        case (0x12, 6) where b[4] == 4: return .moved(session: b[3], .glance)
        case (0x15, HostedMotion.Samples.bytes) where b[10] == 5: return .samples(session: b[3], .init(b))
        case (0x14, 6): return .motion(session: b[3], .init(kinds: .init(rawValue: b[4]), rate: b[5]))
        case (0x13, 9):
            guard let note = Note(rawValue: b[8]) else { return nil }
            return .status(session: b[3], shown: UInt16(b[4]) | UInt16(b[5]) << 8, gap: Int(b[6]) | Int(b[7]) << 8, note: note)
        default: return nil
        }
    }
}

/// Builds one screen for the glasses: a list of drawing commands. Everything is checked here
/// against the same limits the glasses hold it to, so an app is told what is wrong with its
/// drawing at once, in words.
struct HostedCanvas: Sendable {
    struct Problem: Error, Equatable { let words: String }

    enum Tone: UInt8, Sendable { case trace, quiet, text, peak }
    enum Align: UInt8, Sendable { case left, center, right }

    static let maxOps = 96
    static let maxCost = 900
    static let maxTextBytes = 160
    static let maxPicture = 64

    private var bytes: [UInt8] = [1]
    private var ops = 0
    private var cost = 0

    var data: Data { Data(bytes) }

    private mutating func add(_ op: [UInt8], cost price: Int) throws {
        ops += 1
        cost += price
        guard ops <= Self.maxOps, cost <= Self.maxCost else { throw Problem(words: "too much to draw on one screen") }
        guard bytes.count + op.count <= HostedWire.maxFrameBytes else {
            throw Problem(words: "the screen is over \(HostedWire.maxFrameBytes) bytes")
        }
        bytes += op
    }

    private static func word(_ value: Double, _ low: Double = -1024) throws -> [UInt8] {
        let whole = value.rounded()
        guard whole.isFinite, whole >= low, whole <= 1024 else { throw Problem(words: "a position or length is out of range") }
        let bits = UInt16(bitPattern: Int16(whole))
        return [UInt8(bits & 0xFF), UInt8(bits >> 8)]
    }

    private static func small(_ value: Double, _ range: ClosedRange<Double>, _ what: String) throws -> UInt8 {
        let whole = value.rounded()
        guard range.contains(whole) else { throw Problem(words: "\(what) must be \(Int(range.lowerBound)) to \(Int(range.upperBound))") }
        return UInt8(whole)
    }

    private static func stroke(_ width: Double, _ tone: Tone) throws -> UInt8 {
        try small(width, 2...6, "a line's width") << 2 | tone.rawValue
    }

    /// `y` is the middle of the line of text. A size the glasses do not have becomes the nearest.
    /// Letters their font cannot draw are left out.
    mutating func text(_ raw: String, x: Double, y: Double, size: Double = 19, align: Align = .left, tone: Tone = .text) throws {
        let text = Array(HostedText.clean(raw, bytes: Self.maxTextBytes).utf8)
        let style = tone.rawValue | UInt8(HostedText.sizeIndex(size)) << 2 | align.rawValue << 4
        let letters = String(decoding: text, as: UTF8.self).unicodeScalars.count
        try add([1] + Self.word(x) + Self.word(y) + [style, UInt8(text.count)] + text, cost: 3 + letters)
    }

    /// Large digits, `:`, `.`, `-` and spaces; `y` is their top.
    mutating func number(_ raw: String, x: Double, y: Double, height: Double = 64, align: Align = .left, tone: Tone = .peak) throws {
        let text = Array(raw.utf8)
        guard text.count <= 12, text.allSatisfy({ (48...57).contains($0) || [58, 46, 45, 32].contains($0) }) else {
            throw Problem(words: "a number may have up to 12 of 0-9 : . - and space")
        }
        try add([2] + Self.word(x) + Self.word(y)
            + [Self.small(height, 16...120, "a number's height"), tone.rawValue | align.rawValue << 4, UInt8(text.count)] + text, cost: 37 * text.count)
    }

    mutating func line(_ x0: Double, _ y0: Double, _ x1: Double, _ y1: Double, width: Double = 2, tone: Tone = .text) throws {
        try add([3] + Self.word(x0) + Self.word(y0) + Self.word(x1) + Self.word(y1) + [Self.stroke(width, tone)], cost: 8)
    }

    /// An outline: the glasses have no filled boxes.
    mutating func rect(_ x: Double, _ y: Double, _ w: Double, _ h: Double, radius: Double = 0, width: Double = 2, tone: Tone = .text) throws {
        try add([4] + Self.word(x) + Self.word(y) + Self.word(w, 0) + Self.word(h, 0)
            + [Self.small(radius, 0...255, "a corner's radius"), Self.stroke(width, tone)], cost: 14)
    }

    /// Degrees clockwise from the right.
    mutating func arc(_ cx: Double, _ cy: Double, _ r: Double, start: Double, sweep: Double, width: Double = 2, tone: Tone = .text) throws {
        guard (1...400).contains(r.rounded()), abs(start) <= 360, abs(sweep) <= 360 else { throw Problem(words: "an arc's radius is 1 to 400 and its angles within 360") }
        try add([5] + Self.word(cx) + Self.word(cy) + Self.word(r) + Self.word(start) + Self.word(sweep) + [Self.stroke(width, tone)], cost: 14)
    }

    mutating func dot(_ cx: Double, _ cy: Double, _ r: Double, tone: Tone = .text) throws {
        try add([6] + Self.word(cx) + Self.word(cy) + [Self.small(r, 1...12, "a dot's radius"), tone.rawValue], cost: 8)
    }

    mutating func icon(_ name: String, _ cx: Double, _ cy: Double, size: Double = 40, tone: Tone = .text) throws {
        guard let id = Self.iconID(name) else { throw Problem(words: "there is no icon \"\(name.prefix(24))\"") }
        try add([7] + Self.word(cx) + Self.word(cy) + [Self.small(size, 16...96, "an icon's size"), id, tone.rawValue], cost: 92)
    }

    /// `pixels` row by row: 0 is clear; with one bit every other value is lit in `tone`, with two
    /// bits 1 to 3 are quiet, text and peak.
    mutating func bitmap(x: Double, y: Double, w: Int, h: Int, bits: Int = 1, tone: Tone = .peak, pixels: [UInt8]) throws {
        guard (1...Self.maxPicture).contains(w), (1...Self.maxPicture).contains(h), bits == 1 || bits == 2, pixels.count == w * h else {
            throw Problem(words: "a picture is at most 64 by 64, one or two bits, with a value for every pixel")
        }
        let row = (w * bits + 7) / 8
        var packed = [UInt8](repeating: 0, count: row * h)
        var runs = 0
        for py in 0..<h {
            var last: UInt8 = 0
            for px in 0..<w {
                let raw = pixels[py * w + px]
                let value = bits == 1 ? min(raw, 1) : min(raw, 3)
                if value != 0, value != last { runs += 1 }
                last = value
                packed[py * row + px * bits / 8] |= value << (8 - bits - px * bits % 8)
            }
        }
        try add([8] + Self.word(x) + Self.word(y) + [UInt8(w), UInt8(h), UInt8(bits), tone.rawValue] + packed, cost: 1 + 2 * runs)
    }

    /// Only what falls inside is drawn from here on; `nil` ends it.
    mutating func clip(_ box: (x: Double, y: Double, w: Double, h: Double)?) throws {
        guard let box else { return try add([10], cost: 1) }
        try add([9] + Self.word(box.x) + Self.word(box.y) + Self.word(box.w, 0) + Self.word(box.h, 0), cost: 1)
    }

    /// The corner brackets the glasses put round what is chosen.
    mutating func brackets(_ x: Double, _ y: Double, _ w: Double, _ h: Double, tone: Tone = .peak) throws {
        try add([11] + Self.word(x) + Self.word(y) + Self.word(w, 0) + Self.word(h, 0) + [tone.rawValue], cost: 100)
    }

    /// The glasses' icons in the order of their numbers (`icon` in `io-local-app-hosted`).
    static let icons = [
        "apps", "dashboard", "todos", "live", "agents", "day", "navigation", "reader", "settings", "brightness", "focus",
        "look-around", "tap", "wake", "hold", "quiet", "parallax", "debug", "about", "roll-back", "motion", "left", "right",
    ]

    static func iconID(_ name: String) -> UInt8? { icons.firstIndex(of: name).map(UInt8.init) }
}

/// How the glasses' font sets a line of Latin text, near enough to wrap by.
enum HostedText {
    static let sizes = [16.0, 19, 22]

    static func sizeIndex(_ size: Double) -> Int {
        sizes.indices.min { abs(sizes[$0] - size) < abs(sizes[$1] - size) } ?? 1
    }

    /// Letters the glasses can draw, spaces kept as they are written.
    static func clean(_ raw: String, bytes: Int) -> String {
        var out = ""
        var used = 0
        for scalar in raw.unicodeScalars {
            let next: String
            switch scalar {
            case "\n", "\r", "\t", "\u{A0}", "\u{2000}"..."\u{200A}", "\u{202F}": next = " "
            // The two marks beyond plain Latin that the font has at its own width.
            case "\u{B7}", "\u{B0}": next = String(scalar)
            case " ": next = " "
            default: next = GlassesWire.text(String(scalar), bytes: 8)
            }
            guard used + next.utf8.count <= bytes else { break }
            used += next.utf8.count
            out += next
        }
        return out
    }

    /// Widths of the printable ASCII characters in thousandths of the size (Source Han Sans).
    private static let ascii: [Double] = [
        224, 323, 474, 555, 555, 921, 680, 278, 338, 338, 467, 555, 278, 347, 278, 392, 555, 555, 555, 555, 555, 555, 555, 555, 555, 555, 278, 278, 555, 555, 555, 474,
        946, 608, 657, 638, 688, 589, 552, 689, 728, 293, 535, 646, 543, 812, 723, 742, 633, 742, 635, 596, 599, 721, 575, 878, 573, 531, 603, 338, 392, 338, 555, 559,
        606, 563, 618, 510, 620, 554, 325, 564, 607, 275, 275, 552, 284, 926, 610, 606, 620, 620, 388, 468, 377, 607, 521, 802, 498, 521, 475, 338, 270, 338, 555,
    ]

    static func width(_ text: String, size: Double) -> Double {
        let px = sizes[sizeIndex(size)]
        let thousandths = text.decomposedStringWithCanonicalMapping.unicodeScalars.reduce(0.0) { sum, scalar in
            switch scalar.value {
            case 32...126: sum + ascii[Int(scalar.value) - 32]
            case 0x300...0x36F: sum // an accent stands over its letter
            case 0xB0: sum + 370
            default: sum + (scalar.value == 0xB7 ? 1000 : 620)
            }
        }
        return thousandths * px / 1000
    }

    /// `text` in at most `lines` lines no wider than `width`; what does not fit ends in "...".
    static func wrap(_ text: String, size: Double, width: Double, lines most: Int) -> [String] {
        guard most > 0 else { return [] }
        var lines: [String] = []
        for paragraph in text.split(separator: "\n", omittingEmptySubsequences: false) {
            var line = ""
            for word in paragraph.split(separator: " ") {
                var rest = String(word)
                let joined = line.isEmpty ? rest : line + " " + rest
                if self.width(joined, size: size) <= width { line = joined; continue }
                if !line.isEmpty { lines.append(line); line = "" }
                // A word wider than the line is cut where it must be.
                while self.width(rest, size: size) > width, rest.count > 1 {
                    var fits = 1
                    while fits < rest.count, self.width(String(rest.prefix(fits + 1)), size: size) <= width { fits += 1 }
                    lines.append(String(rest.prefix(fits)))
                    rest = String(rest.dropFirst(fits))
                    if lines.count > most { break }
                }
                line = rest
                if lines.count > most { break }
            }
            lines.append(line)
            if lines.count > most { break }
        }
        guard lines.count > most else { return lines }
        lines = Array(lines.prefix(most))
        var last = lines[most - 1]
        while !last.isEmpty, self.width(last + "...", size: size) > width { last.removeLast() }
        lines[most - 1] = last.trimmingCharacters(in: .whitespaces) + "..."
        return lines
    }
}
