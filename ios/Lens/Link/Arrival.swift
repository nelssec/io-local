import Foundation

/// There. The glasses say so for a little while and then have their dashboard back; the route ends by itself some minutes
/// later, or when the wearer goes on somewhere else.
struct Arrival: Sendable, Equatable {
    static let said = 20.0
    static let ends = 180.0
    /// Metres from where they arrived.
    static let gone = 150.0

    enum Now: Equatable { case saying, quiet, over }

    let at: NavMap.Place
    let time: Date

    func now(_ now: Date, here: NavMap.Place? = nil) -> Now {
        if let here, NavMap.distance(at, here) > Self.gone { return .over }
        let since = now.timeIntervalSince(time)
        return since >= Self.ends ? .over : since >= Self.said ? .quiet : .saying
    }
}

/// When a turn is near enough to put a banner up for, with no map in front on the glasses: some fifteen seconds before it.
struct TurnNear: Sendable, Equatable {
    static let seconds = 15.0
    private var turn: Double?

    /// `turn` is where on the route it is. Once near it stays so, though the wearer slows down.
    mutating func near(_ turn: Double, in metres: Double, speed: Double, mode: TravelMode) -> Bool {
        if self.turn == turn { return true }
        self.turn = nil
        guard metres <= max(mode == .walking ? 40 : 150, speed * Self.seconds) else { return false }
        self.turn = turn
        return true
    }
}

/// When a route counts as ended: at its end, and in a car also when it has stood for a minute nearby.
struct Arriving: Sendable, Equatable {
    static let onFoot = 30.0
    static let inCar = 60.0
    static let parked = 150.0
    static let stood = 60.0
    private var since: Date?

    /// `remaining` along the route, `off` metres in a straight line from its end; `speed` in m/s, below zero when not known.
    mutating func fix(remaining: Double, off: Double, speed: Double, mode: TravelMode, at now: Date) -> Bool {
        guard mode == .driving else {
            since = nil
            return remaining < Self.onFoot
        }
        if off > Self.parked || speed >= GroundSpeed.still {
            since = nil
        } else if speed >= 0, since == nil {
            since = now
        }
        return remaining < Self.inCar || since.map { now.timeIntervalSince($0) >= Self.stood } == true
    }
}
