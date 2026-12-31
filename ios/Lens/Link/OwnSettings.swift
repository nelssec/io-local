import Foundation

/// The settings the glasses keep themselves, which the wearer also changes in the glasses' own
/// Settings list: Look Around, Motion, Crown, Hold to open, Extra memory and Eye fit.
///
/// They are saved on the glasses and nowhere else. Lens asks for them, changes one at a time and
/// shows what the glasses answer; it never keeps a copy and never sends one by itself, so a
/// connection cannot undo what was chosen on the glasses.
struct OwnSettings: Sendable, Equatable {
    var lookAround: Bool
    /// True is Full, false Reduced.
    var fullMotion: Bool
    /// 0 Light, 1 Medium, 2 Firm.
    var crown: Int
    var holdToOpen: Bool
    /// The clock of the extra memory is kept on.
    var extraMemory: Bool
    /// How that stands, in the glasses' number (`Keep::note` in `psram_keep.rs`).
    var memoryNote: Int
    /// How the two eyes' pictures are lined up; nil when the firmware has no such setting.
    var eyes: Eyes?

    /// Zero, as it comes, is the picture as it always was.
    struct Eyes: Sendable, Equatable {
        /// Rows each eye's picture is moved down, up when below zero.
        var left = 0
        var right = 0
        /// How far the two are moved together, apart when below zero, in steps of two pixels.
        var closer = 0

        /// The most of each, either way (`EyeFit::MOST`).
        static let most = 8

        var within: Eyes {
            let within = { (value: Int) in min(Self.most, max(-Self.most, value)) }
            return Eyes(left: within(left), right: within(right), closer: within(closer))
        }

        /// As the glasses say it: "2 down", "3 apart", "0".
        static func words(_ value: Int, less: String, more: String) -> String {
            value == 0 ? "0" : "\(abs(value)) \(value < 0 ? less : more)"
        }
    }

    enum Memory: Sendable, Equatable {
        case off, ready
        /// Not checked yet, or let go for the time being.
        case notNow
        /// The test in Maintenance has its pattern in it.
        case testing
        /// The glasses switched it off: the check at an earlier start never ended.
        case cutShort
        /// Until the glasses next start, and why, in the glasses' word.
        case notAvailable(String)
    }

    var memory: Memory {
        guard extraMemory else { return memoryNote == 3 ? .cutShort : .off }
        switch memoryNote {
        case 1: return .ready
        case 4: return .testing
        case 16...: return .notAvailable(memoryNote - 16 < Self.whys.count ? Self.whys[memoryNote - 16] : "\(memoryNote)")
        // Just switched on, the glasses may still answer with how it stood before.
        default: return .notNow
        }
    }

    /// `Why` in the firmware's `psram_trial.rs`, by its number. Held, pllon and unseen are no longer said.
    private static let whys = [
        "early", "latch", "update", "folded", "battery", "warm", "busy", "order", "held", "nothold", "silent", "unclocked", "setup",
        "plloff", "pllon", "unseen", "word", "nomark",
    ]

    /// The line under the switch; nil when there is nothing to say.
    var memoryWords: String? {
        switch memory {
        case .off: nil
        case .ready: "Ready: checked since the glasses started."
        case .notNow: "Not ready now. You do not have to do anything. The glasses check it once, 75 seconds or more after they start, with a battery of 20% or more. They let it go while they are folded, resting, updating, too hot or cold, or below 10%."
        case .testing: "In use by the test in Maintenance. Ready again once its pattern has been read back."
        case .cutShort: "Off: the glasses stopped or were restarted while they tried it, so they switched it off. They leave it off. Turn it on to try once more."
        // A restart would start RayNeo's firmware.
        case .notAvailable("latch"): "Not in use. Do not restart the glasses: they would start RayNeo's firmware. Read their log in Maintenance; its line that begins [BOOT] start io-local says more."
        // A restart changes nothing.
        case .notAvailable("nomark"): "Not in use. The glasses must save a note on their storage first, and could not. A restart does not help. See The glasses' storage in Maintenance."
        case .notAvailable(let why): "Not in use. " + ExtraMemory.refusal(why) + " You do not have to do anything: everything else works without it, and the glasses try again when they next start."
        }
    }

    enum Change: Sendable, Equatable {
        case lookAround(Bool), fullMotion(Bool), crown(Int), holdToOpen(Bool), extraMemory(Bool), eyes(Eyes)
    }

    func with(_ change: Change) -> OwnSettings {
        var changed = self
        switch change {
        case .lookAround(let on): changed.lookAround = on
        case .fullMotion(let on): changed.fullMotion = on
        case .crown(let level): changed.crown = min(2, max(0, level))
        case .holdToOpen(let on): changed.holdToOpen = on
        case .extraMemory(let on): changed.extraMemory = on
        case .eyes(let eyes): changed.eyes = eyes.within
        }
        return changed
    }

    // MARK: On the link (`io-local-protocol/src/system.rs`, `OwnSettings`)

    static let tag: UInt8 = 0x07
    /// Which settings there are. Later firmware may add more after these.
    private static let revision: UInt8 = 1
    /// In place of a value: leave this one as it is.
    private static let leave: UInt8 = 0xFF

    /// One change, or with none only the question. The glasses answer both with every setting.
    static func message(_ change: Change?, tag: UInt8 = tag) -> Data {
        var values = [leave, leave, leave, leave, leave]
        switch change {
        case .lookAround(let on): values[0] = on ? 1 : 0
        case .fullMotion(let on): values[1] = on ? 1 : 0
        case .crown(let level): values[2] = UInt8(min(2, max(0, level)))
        case .holdToOpen(let on): values[3] = on ? 1 : 0
        case .extraMemory(let on): values[4] = on ? 1 : 0
        case .eyes(let eyes):
            // Added by the second revision, each counted from the least.
            let eyes = eyes.within
            return Data([1, tag, 2] + values + [0] + [eyes.left, eyes.right, eyes.closer].map { UInt8($0 + Eyes.most) })
        case nil: break
        }
        // The last byte is the glasses' to fill in.
        return Data([1, tag, revision] + values + [0])
    }

    /// Read an answer. `nil` if it is not one.
    init?(_ payload: Data) {
        let bytes = [UInt8](payload)
        guard bytes.count >= 9, bytes[0] == 1, bytes[1] == Self.tag, bytes[2] >= 1,
              bytes[3] <= 1, bytes[4] <= 1, bytes[5] <= 2, bytes[6] <= 1, bytes[7] <= 1 else { return nil }
        lookAround = bytes[3] == 1
        fullMotion = bytes[4] == 1
        crown = Int(bytes[5])
        holdToOpen = bytes[6] == 1
        extraMemory = bytes[7] == 1
        memoryNote = Int(bytes[8])
        if bytes.count >= 12, bytes[9...11].allSatisfy({ $0 <= Eyes.most * 2 }) {
            eyes = Eyes(left: Int(bytes[9]) - Eyes.most, right: Int(bytes[10]) - Eyes.most, closer: Int(bytes[11]) - Eyes.most)
        }
    }
}

/// What Lens shows of them. A change shows at once; what the glasses answer then takes its place,
/// and if they do not answer, what they last said comes back.
struct OwnSettingsShown: Sendable, Equatable {
    private(set) var values: OwnSettings?
    /// What the glasses last said.
    private var told: OwnSettings?
    /// Whether these glasses have them; nil until they have been asked on this connection.
    private(set) var has: Bool?
    /// Counts the changes, so that the answer to an earlier one does not undo a later one.
    private(set) var turn = 0

    /// A new connection: nothing is known of these glasses until they answer.
    mutating func connected() {
        has = nil
    }

    mutating func changing(_ change: OwnSettings.Change) {
        turn += 1
        values = values?.with(change)
    }

    /// The glasses answered what was sent when `turn` was as given.
    mutating func answered(_ settings: OwnSettings, turn: Int) {
        has = true
        told = settings
        if turn == self.turn { values = settings }
    }

    /// A question was not answered: this firmware does not know it. Not asked again until the
    /// next connection.
    mutating func unknown() {
        has = false
        told = nil
        values = nil
    }

    /// A change was not answered.
    mutating func failed(turn: Int) {
        if turn == self.turn { values = told }
    }

    /// Whether the section is there at all: not on glasses that do not have these settings, and
    /// not before connected ones have said that they do.
    func offered(connected: Bool) -> Bool {
        connected ? has == true || (has == nil && values != nil) : has != false
    }

    /// Whether the controls can be used.
    func usable(connected: Bool) -> Bool { connected && has == true }
}
