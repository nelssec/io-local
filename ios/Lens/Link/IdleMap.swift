import Foundation

/// The map on the glasses' Navigation page while no route is under way: when it is shown, how often it moves, and its words.
/// `StreetMap` has the phone's position and the streets; here is what to do with them.
///
/// The glasses say when the page is opened and when it is left, and say it again every 20 seconds while it is in front, so that
/// a phone that missed the end of it stops by itself (`lease`).
enum IdleMap {
    /// Without being asked again for this long the page is taken as left. Seconds.
    static let lease = 45.0
    static let openLens = "Open Lens on your phone to see the map"
    static let looking = "Looking for your position"
    static let noStreets = "The streets did not come. Lens tries again."
    /// A position less exact than this many metres is no good for a map of streets.
    static let exact = 200.0
    /// After a try that failed, the streets are asked for again so many seconds later.
    static let again = 30.0

    // MARK: The switch

    /// "Show the map with no route". Each way of working has its own: with a relay the position goes to it for the streets, so
    /// there it is off until it is switched on, and a yes given on this phone alone does not count for a relay.
    static func key(_ mode: BrainMode) -> String { mode == .phone ? "mapNoRoutePhone" : "mapNoRouteRelay" }

    static func on(_ mode: BrainMode, in defaults: UserDefaults = .standard) -> Bool {
        defaults.object(forKey: key(mode)) as? Bool ?? (mode == .phone)
    }

    // MARK: What the page shows

    enum Stand: Equatable, Sendable {
        /// The page as it is with nothing from the phone.
        case off
        /// A route has the page.
        case aside
        case words(String)
        case map
    }

    /// `asked`: the page is in front on the glasses. `allowed`: Lens may use the position while it is open. `front`: it is open;
    /// iOS gives no position otherwise, and Lens does not ask for more.
    static func stand(asked: Bool, on: Bool, allowed: Bool, route: Bool, front: Bool) -> Stand {
        if route { return .aside }
        guard asked, on, allowed else { return .off }
        return front ? .map : .words(openLens)
    }

    private static let last = "map"

    /// The words that go with it, in the form of a route's (`NavMap.text`) with "map" for the arrow: the name of the street, or,
    /// with no position beside them, why there is no map; and how they travel (`Travel.words`). Glasses with older firmware never
    /// ask for the map.
    static func text(_ words: String, travel: String = "") -> String {
        [travel, GlassesWire.text(words, bytes: 96), "", "", "", last].joined(separator: GlassesWire.separator)
    }

    static func isMap(_ frame: NavFrame) -> Bool { frame.text.hasSuffix(GlassesWire.separator + last) }

    /// Following the wearer: when the map moves under them, and when it needs other streets.
    struct Follow: Sendable {
        /// On foot the streets are asked for around the wearer, and again after so many metres.
        static let onFoot = 150.0
        /// Riding they are asked for around a place so far ahead, and again when it is `riding` metres off: 380 m on.
        static let ahead = 180.0
        static let riding = 200.0
        /// The map moves by a step of its grid at a time, and not more often than this. Seconds.
        static let pace = 2.0

        /// The middle of the glasses' map.
        private(set) var anchor: NavMap.Place?
        private var limit = Follow.onFoot
        private(set) var here: NavMap.Place?
        /// Which way the wearer goes, to 5 degrees; nil until they have moved.
        private(set) var heading: Double?
        /// When that was last seen. They may have turned round since: it is shown for so many seconds.
        private var headed = 0.0
        static let trusted = 30.0
        private(set) var rides = false
        private var shown: (at: NavMap.Place, heading: Double?, time: Double)?

        /// A position from the phone. Returns whether the map moves for it.
        mutating func fix(_ place: NavMap.Place, speed: Double, course: Double, riding: Bool, time: Double) -> Bool {
            here = place
            rides = riding
            // Standing still the phone's idea of the way it goes is noise.
            if speed > 1, course >= 0 {
                heading = ((course / 5).rounded() * 5).truncatingRemainder(dividingBy: 360)
                headed = time
            }
            if let shown {
                if time - shown.time < Self.pace { return false }
                if NavMap.distance(shown.at, place) < NavMap.step, shown.heading == heading { return false }
            }
            shown = (place, heading, time)
            return true
        }

        /// The way they go, for the glasses: nil once they have stood for a while.
        func heading(at time: Double) -> Double? { time - headed <= Self.trusted ? heading : nil }

        /// The middle of the map to ask streets for, when the wearer has neared the edge of the one there is.
        var next: NavMap.Place? {
            guard let here else { return nil }
            if let anchor, NavMap.distance(anchor, here) <= limit { return nil }
            guard rides, let heading else { return here }
            let radians = heading * .pi / 180
            return .init(lat: here.lat + Self.ahead * cos(radians) / 111_320,
                         lon: here.lon + Self.ahead * sin(radians) / (111_320 * cos(here.lat * .pi / 180)))
        }

        mutating func move(to place: NavMap.Place) {
            anchor = place
            limit = here.map { NavMap.distance($0, place) > 1 } == true ? Self.riding : Self.onFoot
        }

        /// The page was left: the next position is shown at once.
        mutating func rest() { shown = nil }
    }

    /// The name of the street, asked for once a minute at most, as Apple wishes.
    struct Street: Sendable {
        static let metres = 60.0
        static let seconds = 60.0
        private(set) var name = ""
        private var at: (place: NavMap.Place, heading: Double?, time: Double)?

        /// Whether to ask now; it counts as asked.
        mutating func ask(_ here: NavMap.Place, heading: Double?, time: Double) -> Bool {
            if let at, time - at.time < Self.seconds || NavMap.distance(at.place, here) < Self.metres { return false }
            at = (here, heading, time)
            return true
        }

        mutating func found(_ name: String) { self.name = name }

        /// The name as long as it can be trusted: not round a corner, and not far on.
        func shown(_ here: NavMap.Place, heading: Double?) -> String {
            guard let at else { return "" }
            let gone = NavMap.distance(at.place, here)
            if gone < 30 { return name }
            if gone > 1000 { return "" }
            guard let heading, let then = at.heading else { return name }
            let turned = abs(heading - then).truncatingRemainder(dividingBy: 360)
            return min(turned, 360 - turned) <= 45 ? name : ""
        }
    }
}
