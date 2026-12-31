import Foundation

/// How the wearer travels: which way Apple is asked for, and what the glasses show with it.
enum TravelMode: String, Sendable, CaseIterable {
    case walking, driving

    var other: TravelMode { self == .walking ? .driving : .walking }
    /// As the glasses are told (`FIELD_NAV` in `dashboard_wire.rs`).
    var letter: String { self == .walking ? "w" : "d" }
    var label: String { self == .walking ? "Walking" : "Driving" }
}

/// The mode, as it was set, or as the phone's speed says when it says so for long enough.
struct TravelRule: Sendable, Equatable {
    /// 20 km/h for ten seconds is no walk.
    static let fast = 20 / 3.6
    static let long = 10.0
    /// Slower than this for five minutes, after a drive that began by itself, is one again. Lights and queues are shorter.
    static let slow = 2.7
    static let calm = 300.0
    /// Readings further apart than this do not add up to ten seconds.
    static let gap = 5.0

    private(set) var mode: TravelMode
    private var byItself = false
    private var last: (speed: Double, time: Double)?
    private var fastSince: Double?
    private var slowSince: Double?
    /// Set by hand while going fast: it stays, until they have been slower.
    private var held = false

    init(_ mode: TravelMode) { self.mode = mode }

    mutating func set(_ mode: TravelMode, byHand: Bool) {
        self.mode = mode
        (byItself, fastSince, slowSince) = (false, nil, nil)
        held = byHand && last.map { $0.speed >= Self.fast } == true
    }

    /// `speed` in m/s, below zero when it is not known; `time` in seconds. Returns whether the mode changed.
    mutating func fix(speed: Double, time: Double) -> Bool {
        guard speed >= 0 else { return false }
        if let last, time - last.time > Self.gap { fastSince = nil }
        last = (speed, time)
        if speed >= Self.fast {
            slowSince = nil
            guard !held else { return false }
            let since = fastSince ?? time
            fastSince = since
            guard mode == .walking, time - since >= Self.long else { return false }
            (mode, byItself) = (.driving, true)
            return true
        }
        (held, fastSince) = (false, nil)
        guard speed < Self.slow else {
            slowSince = nil
            return false
        }
        let since = slowSince ?? time
        slowSince = since
        guard byItself, mode == .driving, time - since >= Self.calm else { return false }
        (mode, byItself) = (.walking, false)
        return true
    }

    static func == (a: Self, b: Self) -> Bool { a.mode == b.mode && a.byItself == b.byItself }
}

enum SpeedUnit: String, Sendable, CaseIterable {
    case region, mph, kmh

    static let key = "speedUnit"

    static func saved(in defaults: UserDefaults = .standard) -> SpeedUnit {
        defaults.string(forKey: key).flatMap { SpeedUnit(rawValue: $0) } ?? .region
    }

    func metric(in locale: Locale = .current) -> Bool { self == .region ? locale.measurementSystem == .metric : self == .kmh }
}

/// The speed for the glasses, from the phone's positions.
struct GroundSpeed: Sendable {
    /// A reading that may be off by more than this many m/s is not used. (Without a number for it, neither.)
    static let sure = 2.5
    /// Older than this many seconds it is not shown.
    static let fresh = 5.0
    /// Slower than 3 km/h is standing still.
    static let still = 3 / 3.6
    private var last: (speed: Double, time: Double)?

    /// Returns whether it was a good one.
    mutating func take(speed: Double, accuracy: Double, time: Double) -> Bool {
        guard speed >= 0, accuracy >= 0, accuracy <= Self.sure else { return false }
        last = (speed, time)
        return true
    }

    /// "42 mph", or "-- mph" when there was no good reading lately.
    func words(at time: Double, metric: Bool) -> String {
        let unit = metric ? "km/h" : "mph"
        guard let last, time - last.time < Self.fresh else { return "-- " + unit }
        let speed = last.speed < Self.still ? 0 : last.speed * (metric ? 3.6 : 3600 / 1609.344)
        return "\(min(999, Int(speed.rounded()))) \(unit)"
    }
}
