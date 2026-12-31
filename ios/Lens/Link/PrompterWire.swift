import Foundation

/// The messages between Lens and the glasses' teleprompter. The other side is
/// `io-local-app-prompter/src/desk.rs` (the scripts) and `io-local-protocol/src/prompter.rs` (the open
/// page); the numbers and limits here must stay the same as there.
enum PrompterWire {
    static let slots = 8, maxName = 40, pageBytes = 1984, maxText = 8 * pageBytes, partBytes = 440
    /// Words a minute, before the glasses have said.
    static let usualSpeed = 130
    private static let head: [UInt8] = [1, 7]

    /// A script on the glasses, in a slot from 1 to 8.
    struct Slot: Sendable, Equatable, Identifiable {
        var id: Int
        var name: String
        var length: Int, crc: UInt32
    }

    /// A quarter of what the glasses say of themselves: one frame carries two slots.
    struct Quarter: Sendable, Equatable {
        var part: Int, freePages: Int
        /// The glasses could look at their storage.
        var known: Bool
        var speed: Int
        var slots: [Slot]
    }

    struct State: Sendable, Equatable {
        var freePages = 0, speed = usualSpeed, known = false
        var slots: [Slot] = []
        func slot(_ id: Int) -> Slot? { slots.first { $0.id == id } }
        func holds(_ script: Ready) -> Slot? { slots.first { $0.crc == script.crc && $0.length == script.text.count && $0.name == script.name } }
    }

    enum Outcome: UInt8, Sendable { case done = 0, refused, busy, again, noSuch, full, notKept, oldSound }
    struct Answer: Sendable, Equatable {
        var to: UInt8, id: UInt8
        var outcome: Outcome
        /// The next byte of the text that is wanted.
        var next: Int
        var slot: Int

        var words: String {
            switch outcome {
            case .done: "Done."
            case .refused: "The glasses did not take the script."
            case .busy: "The glasses are still storing something. Try again in a moment."
            case .again: "It did not arrive whole. Try again."
            case .noSuch: "That script is not on the glasses any more."
            case .full: "There is no room on the glasses for it. Take a script off them first."
            case .notKept: "The glasses could not store it."
            case .oldSound: "The glasses still have sound in the place where scripts go. Let Lens fetch it, then try again."
            }
        }
    }

    /// Where the open page is.
    struct Place: Sendable, Equatable {
        /// 0: a page that followed the voice, or could have, was closed.
        var slot: Int
        var running: Bool, ended: Bool
        /// It follows the wearer's voice. Never from firmware that does not know how.
        var following = false
        var speed: Int
        /// The first word of the line being read, counted from 0.
        var word: Int
    }

    enum Ask: UInt8, Sendable { case list = 1, begin, part, delete, show, run, place, follow }

    /// What the glasses are told of following the voice. Whether the page does is the wearer's choice: only `begin`
    /// starts it from here. (`Follow` in the firmware.)
    enum Follow: UInt8, Sendable { case off = 0, waits, hears, begin, done, paused, rests }

    // MARK: To the glasses

    static func message(_ ask: Ask, _ rest: [UInt8] = []) -> Data { Data(head + [ask.rawValue] + rest) }

    static func begin(_ script: Ready, in slot: Int, id: UInt8) -> Data {
        message(.begin, [id, UInt8(clamping: slot)] + two(script.text.count) + (0..<4).map { UInt8(truncatingIfNeeded: script.crc >> ($0 * 8)) } + Array(script.name.utf8))
    }

    /// The rest of the page of the store that starts at `from`, in pieces. The glasses answer the last.
    static func pieces(_ script: Ready, from: Int, id: UInt8) -> [Data] {
        let end = min(from - from % pageBytes + pageBytes, script.text.count)
        return stride(from: from, to: end, by: partBytes).map { at in
            message(.part, [id] + two(at) + script.text[at..<min(at + partBytes, end)])
        }
    }

    /// The page glides to this word, whatever it is doing. Firmware from before `follow` knows this one.
    static func place(_ slot: Int, word: Int) -> Data { message(.place, [UInt8(clamping: slot)] + two(word)) }

    /// Following the wearer's voice: how it stands, the word that is said next and the pace in words a minute (0: not
    /// known). Older firmware takes it for nothing. With slot 0 it only asks the open page to say where it is.
    static func follow(_ slot: Int, _ how: Follow, lines: Bool = false, word: Int = 0, pace: Int = 0) -> Data {
        message(.follow, [UInt8(clamping: slot), how.rawValue | (lines ? 0x80 : 0)] + two(word) + [UInt8(clamping: pace)])
    }

    private static func two(_ value: Int) -> [UInt8] { let value = UInt16(clamping: value); return [UInt8(value & 0xFF), UInt8(value >> 8)] }

    // MARK: From the glasses

    private static func body(_ frame: RNLink.Frame, _ kind: UInt8, _ size: Int) -> [UInt8]? {
        let b = [UInt8](frame.payload)
        return frame.business == RNLink.Business.nativeApp.rawValue && b.count == size && b.starts(with: head + [kind]) ? b : nil
    }

    static func quarter(in frame: RNLink.Frame) -> Quarter? {
        guard let b = body(frame, 0x81, 103), b[3] >= 1, b[4] < 4 else { return nil }
        let held = (0..<2).compactMap { at -> Slot? in
            let s = Array(b[(9 + at * 47)..<(56 + at * 47)]), length = Int(s[0]) | Int(s[1]) << 8
            guard length > 0, Int(s[6]) <= maxName else { return nil }
            return Slot(id: Int(b[4]) * 2 + at + 1, name: String(decoding: s[7..<(7 + Int(s[6]))], as: UTF8.self), length: length,
                        crc: (0..<4).reduce(0) { $0 | UInt32(s[2 + $1]) << ($1 * 8) })
        }
        return Quarter(part: Int(b[4]), freePages: Int(b[5]), known: b[6] != 0, speed: Int(b[7]) | Int(b[8]) << 8, slots: held)
    }

    static func answer(in frame: RNLink.Frame) -> Answer? {
        guard let b = body(frame, 0x82, 9), let outcome = Outcome(rawValue: b[5]) else { return nil }
        return Answer(to: b[3], id: b[4], outcome: outcome, next: Int(b[6]) | Int(b[7]) << 8, slot: Int(b[8]))
    }

    static func place(in frame: RNLink.Frame) -> Place? {
        guard let b = body(frame, 0x83, 9) else { return nil }
        return Place(slot: Int(b[3]), running: b[4] & 1 != 0, ended: b[4] & 2 != 0, following: b[4] & 4 != 0, speed: Int(b[5]) | Int(b[6]) << 8, word: Int(b[7]) | Int(b[8]) << 8)
    }

    // MARK: A script as the glasses take it

    /// Letters the glasses can draw, straight quotes, and no more than one blank line together.
    struct Ready: Sendable, Equatable {
        var name: String
        var text: [UInt8]
        var crc: UInt32

        init(name: String, text: String) throws {
            let lines = text.replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: CharacterSet(charactersIn: "\n\r\u{2028}\u{2029}"))
                .map { HostedText.clean($0, bytes: .max).split(separator: " ").joined(separator: " ") }
            var kept: [String] = []
            for line in lines where !(line.isEmpty && (kept.last ?? "").isEmpty) { kept.append(line) }
            while kept.last?.isEmpty == true { kept.removeLast() }
            self.text = Array(kept.joined(separator: "\n").utf8)
            guard !self.text.isEmpty else { throw DashboardFiles.Problem(words: "There are no words in it that the glasses can show.") }
            guard self.text.count <= maxText else {
                throw DashboardFiles.Problem(words: "It is too long for the glasses: they take about 2,600 words a script. Leave out \((self.text.count - maxText + 5) / 6) words, or make two of it.")
            }
            let plain = GlassesWire.text(name, bytes: maxName)
            self.name = plain.isEmpty ? "Script" : plain
            crc = HostedZip.crc32(self.text)
        }
    }

    /// How long a text of so many letters takes to say, as the glasses count it.
    static func minutes(letters: Int, speed: Int) -> String {
        let seconds = letters * 10 / max(speed, 60)
        return seconds >= 60 ? "\((seconds + 30) / 60) min" : "\((seconds / 10 + 1) * 10) s"
    }
}

/// What to send of the voice's place, and when: about three times a second at most, and only what has changed.
struct FollowPace: Sendable {
    /// The recogniser is about this far behind the voice, in seconds: the page is sent that much further on.
    static let ahead = 0.8
    static let apart = 1.0 / 3

    let slot: Int, count: Int
    /// One line at a time: the line stays until its last word has been heard, so nothing is sent ahead of the voice.
    var lines = false
    private var told: PrompterWire.Follow?
    private var word = 0
    private var place = 0
    private var at = -Double.infinity

    init(slot: Int, count: Int, lines: Bool = false) { (self.slot, self.count, self.lines) = (slot, count, lines) }

    /// `nil` when there is nothing new to say, or not yet: then it is asked again a little later.
    mutating func next(hears: Bool, place now: Int, pace: Int?, at clock: Double) -> Data? {
        let how: PrompterWire.Follow = hears ? .hears : .waits
        // The glasses take a word before the last one for a line that is read again, so none is sent for anything else.
        let ahead = lines ? now : min(now + Int((Double(pace ?? 0) * Self.ahead / 60).rounded()), count)
        let next = !hears ? word : now < place ? now : max(ahead, word)
        guard clock - at >= Self.apart, how != told || next != word else { return nil }
        (told, word, at) = (how, next, clock)
        if hears { place = now }
        return PrompterWire.follow(slot, how, lines: lines, word: next, pace: pace ?? 0)
    }

    /// One line at a time: the wearer has stopped, and a last word was not made out (`LastWord`). `nil`: not yet.
    mutating func rests(at clock: Double) -> Data? {
        guard lines, told == .hears, word == place, clock - at >= Self.apart else { return nil }
        at = clock
        return PrompterWire.follow(slot, .rests, lines: true, word: word)
    }

    /// The wearer went elsewhere by hand.
    mutating func moved(to word: Int) { (self.word, place, told) = (word, word, nil) }
}

/// One connection's teleprompter: puts scripts on the glasses and opens them there. Everything else
/// is done on the glasses, which need no phone for it.
actor PrompterDesk {
    private let session: GlassesSession
    private var sent: UInt8 = 0

    private let agreed: @Sendable () -> Bool

    init(session: GlassesSession, agreed: @escaping @Sendable () -> Bool = { GlassesStorage.mayStore() }) {
        self.session = session
        self.agreed = agreed
    }

    /// `nil` when the glasses do not answer: their firmware has no teleprompter for this.
    func state(patience: Duration = .seconds(3)) async -> PrompterWire.State? {
        var state = PrompterWire.State()
        for part in 0..<4 {
            guard let quarter = try? await session.prompter(part: part, patience: patience) else { return nil }
            (state.freePages, state.speed, state.known) = (quarter.freePages, quarter.speed, quarter.known)
            state.slots += quarter.slots
        }
        return state
    }

    /// Put a script in a slot, or with 0 in the first free one, and wait until the glasses have it
    /// whole. In the first 75 seconds after they start they write nothing, so that can take over a
    /// minute. Returns the slot.
    func send(_ script: PrompterWire.Ready, in slot: Int, progress: @Sendable (Double) -> Void = { _ in }) async throws -> Int {
        try await GlassesStorage.prepare(session, agreed: agreed())
        var slot = slot, last: PrompterWire.Answer?
        for _ in 0..<20 {
            sent = sent &+ 1
            let id = sent
            var answer = try await session.prompter(.begin, PrompterWire.begin(script, in: slot, id: id), id: id)
            if answer.outcome == .full, slot != 0 {
                // No room for the new one beside the old: the old one goes first.
                try await delete(slot)
                slot = 0
                continue
            }
            var lost = 0
            while answer.outcome == .done || (answer.outcome == .again && lost < 8) {
                if answer.outcome == .done, answer.next == script.text.count { return answer.slot }
                if answer.outcome == .again { lost += 1 }
                progress(Double(answer.next) / Double(script.text.count))
                let pieces = PrompterWire.pieces(script, from: answer.next, id: id)
                guard let end = pieces.last else { break }
                try await session.postHosted(Array(pieces.dropLast()))
                answer = try await session.prompter(.part, end, id: id, patience: .seconds(100))
            }
            last = answer
            guard answer.outcome == .busy || answer.outcome == .again else { break }
            try await Task.sleep(for: .milliseconds(250))
        }
        if last?.outcome == .notKept { throw await GlassesStorage.notStored(session) }
        throw DashboardFiles.Problem(words: last?.words ?? "The glasses did not answer.")
    }

    func delete(_ slot: Int) async throws {
        var last: PrompterWire.Answer?
        for _ in 0..<20 {
            sent = sent &+ 1
            let answer = try await session.prompter(.delete, PrompterWire.message(.delete, [sent, UInt8(clamping: slot)]), id: sent, patience: .seconds(100))
            if answer.outcome == .done || answer.outcome == .noSuch { return }
            last = answer
            guard answer.outcome == .busy else { break }
            try await Task.sleep(for: .milliseconds(250))
        }
        throw DashboardFiles.Problem(words: last?.words ?? "The glasses did not answer.")
    }

    /// Open a script on the display. With `run` it begins to scroll three seconds later.
    func show(_ slot: Int, run: Bool) async throws { try await session.postHosted([PrompterWire.message(.show, [UInt8(clamping: slot), run ? 1 : 0])]) }

    func run(_ on: Bool) async throws { try await session.postHosted([PrompterWire.message(.run, [on ? 1 : 0])]) }

    /// One of `PrompterWire.follow`.
    func tell(_ message: Data) async throws { try await session.postHosted([message]) }
}
