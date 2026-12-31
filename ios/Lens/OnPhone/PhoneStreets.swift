import Foundation

/// The streets beside a route, with no relay. The relay has a map of the roads to draw from. Apple gives an app no such lines:
/// MapKit draws a map, and hands out the shape of a route and nothing else. So at the turns ahead, where the streets matter, short
/// routes are asked for that go another way than the turn: straight on, or to the other side. They follow real streets, and what of
/// them is not the route itself is drawn as one. Away from the turns the glasses show the route alone.
///
/// With no route (`IdleMap`) the same is done around the wearer: short routes to each side, which show the streets they follow and
/// not all there are.
///
/// Here is what to ask and what to make of it; `StreetFinder` asks.
struct PhoneStreets: Sendable, Equatable {
    struct Spot: Sendable, Equatable {
        var lat: Double
        var lon: Double
    }

    struct Turn: Sendable, Equatable {
        /// Metres along the route.
        var along: Double
        var at: Spot
        /// A little way before it, where the short routes begin.
        var before: Spot
        /// Compass bearings of the route into it and out of it.
        var into: Double
        var out: Double
    }

    /// Turns this far ahead are looked at: a little more than the glasses' map shows.
    static let ahead = 700.0
    /// How far past the turn the short routes go, and how far from it their lines are kept.
    static let past = 150.0
    static let keep = 260.0
    /// The most asked for one turn, and in one minute. Apple turns an app away that asks for more than about fifty a minute.
    static let perTurn = 2
    static let perMinute = 12
    /// Nearer to the route than this it is the route.
    static let same = 15.0

    /// With no route: how far the short routes from the wearer lead on foot and riding, and how far from the wearer their lines are kept.
    static let around = 300.0
    static let aroundRiding = 400.0
    static let keepAround = 450.0
    /// Seconds between two such looks, and metres: asked from here before, it is not asked again.
    static let lookAgain = 20.0
    static let lookedNear = 100.0

    static func metres(_ spot: Spot, from: Spot) -> (east: Double, north: Double) {
        ((spot.lon - from.lon) * 111_320 * cos(from.lat * .pi / 180), (spot.lat - from.lat) * 111_320)
    }

    static func distance(_ a: Spot, _ b: Spot) -> Double {
        let d = metres(a, from: b)
        return (d.east * d.east + d.north * d.north).squareRoot()
    }

    static func moved(_ spot: Spot, _ metres: Double, bearing: Double) -> Spot {
        let radians = bearing * .pi / 180
        return Spot(lat: spot.lat + metres * cos(radians) / 111_320, lon: spot.lon + metres * sin(radians) / (111_320 * cos(spot.lat * .pi / 180)))
    }

    private static func bearing(_ a: Spot, _ b: Spot) -> Double {
        let d = metres(b, from: a)
        return (atan2(d.east, d.north) * 180 / .pi + 360).truncatingRemainder(dividingBy: 360)
    }

    /// Degrees between two bearings, 0 to 180.
    private static func between(_ a: Double, _ b: Double) -> Double {
        let d = abs(a - b).truncatingRemainder(dividingBy: 360)
        return d > 180 ? 360 - d : d
    }

    /// The place so far along the route. `along` is the distance to each point of it.
    static func place(_ path: [Spot], _ along: [Double], at wanted: Double) -> Spot? {
        guard path.count == along.count, let last = along.last, path.count >= 2 else { return nil }
        let wanted = min(max(0, wanted), last)
        guard let next = along.firstIndex(where: { $0 >= wanted }), next > 0 else { return path[0] }
        let span = along[next] - along[next - 1], t = span > 0 ? (wanted - along[next - 1]) / span : 0
        return Spot(lat: path[next - 1].lat + (path[next].lat - path[next - 1].lat) * t, lon: path[next - 1].lon + (path[next].lon - path[next - 1].lon) * t)
    }

    /// The turns between here and a little way on. `ends` is where each step with something to say ends; the last is the arrival.
    static func turns(_ path: [Spot], _ along: [Double], ends: [Double], from here: Double) -> [Turn] {
        guard let total = along.last else { return [] }
        return ends.filter { $0 > here && $0 < here + ahead && $0 < total - 40 }.compactMap { end in
            guard let at = place(path, along, at: end), let before = place(path, along, at: end - 60),
                  let near = place(path, along, at: end - 20), let after = place(path, along, at: end + 25) else { return nil }
            return Turn(along: end, at: at, before: before, into: bearing(near, at), out: bearing(at, after))
        }
    }

    /// Where the short routes at a turn lead: the ways the route does not take, straight on first.
    static func ways(_ turn: Turn) -> [Spot] {
        [0.0, 90, 270].map { (turn.into + $0).truncatingRemainder(dividingBy: 360) }.filter { between($0, turn.out) > 45 }
            .prefix(perTurn).map { moved(turn.at, past, bearing: $0) }
    }

    /// Where the short routes around the wearer lead: on, to each side, and on foot back as well.
    static func waysAround(_ here: Spot, heading: Double, riding: Bool) -> [Spot] {
        (riding ? [0.0, 90, 270] : [0, 90, 270, 180]).map { moved(here, riding ? aroundRiding : around, bearing: (heading + $0).truncatingRemainder(dividingBy: 360)) }
    }

    /// What of a short route is another street: the parts near the turn that are off the main route, thinned out.
    static func streets(_ line: [Spot], beside route: [Spot], near turn: Turn) -> [[Spot]] {
        streets(line, beside: [route.filter { distance($0, turn.at) < 3 * keep }], near: turn.at, within: keep)
    }

    /// The parts of a line near a place that are not one of `known`, thinned out.
    static func streets(_ line: [Spot], beside known: [[Spot]], near place: Spot, within keep: Double) -> [[Spot]] {
        // Points stand far apart on a straight street: some are put between.
        var points: [Spot] = []
        for (a, b) in zip(line, line.dropFirst()) {
            let pieces = max(1, min(200, Int(distance(a, b) / 10)))
            for piece in 0..<pieces {
                let t = Double(piece) / Double(pieces)
                points.append(Spot(lat: a.lat + (b.lat - a.lat) * t, lon: a.lon + (b.lon - a.lon) * t))
            }
        }
        if let last = line.last { points.append(last) }
        var found: [[Spot]] = [], now: [Spot] = [], before: Spot?
        func end() {
            if now.count >= 3 { found.append(thinned(now)) }
            now = []
        }
        for point in points {
            if distance(point, place) > keep || known.contains(where: { off(point, $0) < same }) {
                // One point more, so that the street reaches the route.
                if !now.isEmpty { now.append(point) }
                end()
            } else {
                if now.isEmpty, let before { now.append(before) }
                now.append(point)
            }
            before = point
        }
        end()
        return found
    }

    /// Metres from the nearest place on a line.
    static func off(_ spot: Spot, _ line: [Spot]) -> Double {
        var best = line.first.map { distance(spot, $0) } ?? .infinity
        for (a, b) in zip(line, line.dropFirst()) {
            let ab = metres(b, from: a), ap = metres(spot, from: a), squared = ab.east * ab.east + ab.north * ab.north
            let t = squared == 0 ? 0 : max(0, min(1, (ap.east * ab.east + ap.north * ab.north) / squared))
            let (east, north) = (ap.east - t * ab.east, ap.north - t * ab.north)
            best = min(best, (east * east + north * north).squareRoot())
        }
        return best
    }

    /// Without the points that a straight line between their neighbours passes within four metres of, as the relay does it.
    static func thinned(_ line: [Spot]) -> [Spot] {
        guard line.count > 2 else { return line }
        let ends = [line[0], line[line.count - 1]]
        let far = line.indices.dropFirst().dropLast().map { ($0, off(line[$0], ends)) }.max { $0.1 < $1.1 }
        guard let (at, away) = far, away > 4 else { return ends }
        return thinned(Array(line[...at])).dropLast() + thinned(Array(line[at...]))
    }

    /// Whole metres east and north of a place, as the relay gives its lines.
    static func metres(_ line: [Spot], around centre: Spot) -> [[Int]] {
        line.map { spot in
            let d = metres(spot, from: centre)
            return [Int(d.east.rounded()), Int(d.north.rounded())]
        }
    }
}
