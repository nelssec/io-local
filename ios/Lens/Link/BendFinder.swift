import Foundation

/// The bends of the road on the route, for the glasses' driving display without a map (`hud.rs`). They are found once for a route, from its
/// line on the map alone: how much it turns in how many metres.
enum BendFinder {
    struct Bend: Equatable, Sendable {
        /// Where on the route it begins and ends, metres.
        let start: Double, end: Double
        /// Degrees it turns, to the right above 0.
        let turns: Double
        /// 1 a bend, 2 a sharp one, 3 back on itself.
        let sharp: Int
    }

    static let every = 10.0
    /// A road that turns less than this many degrees in 10 m (a circle of 150 m) is as good as straight, and so is one that turns less
    /// than so many in all.
    static let bends = 3.8, least = 30.0
    /// Bends further on than this are not shown yet. Metres.
    static let reach = 1200.0

    /// `turns`: where on the route there is something to do. The arrow for that is on the display already.
    static func find(_ path: [NavMap.Place], _ along: [Double], turns: [Double]) -> [Bend] {
        guard path.count >= 3, path.count == along.count, let last = along.last, last > 4 * every else { return [] }
        // The route at even steps, in one go along it.
        var places: [NavMap.Place] = [], at = 1
        for step in 0...Int(last / every) {
            let wanted = Double(step) * every
            while at < along.count - 1, along[at] < wanted { at += 1 }
            let span = along[at] - along[at - 1], t = span > 0 ? min(1, max(0, (wanted - along[at - 1]) / span)) : 0
            let a = path[at - 1], b = path[at]
            places.append(.init(lat: a.lat + (b.lat - a.lat) * t, lon: a.lon + (b.lon - a.lon) * t))
        }
        var found: [Bend] = [], next = 0
        var from = 0, total = 0.0, quiet = 0
        func close(_ to: Int) {
            defer { (total, quiet) = (0, 0) }
            let start = Double(from) * every, end = Double(to) * every
            guard abs(total) >= least else { return }
            while next < turns.count, turns[next] < start - 40 { next += 1 }
            if next < turns.count, turns[next] <= end + 40 { return }
            // The circle it is a part of. A corner is one of the size of a step.
            let radius = max(every, end - start) / (abs(total) * .pi / 180)
            found.append(.init(start: start, end: end, turns: total, sharp: abs(total) >= 130 && radius < 60 ? 3 : radius < 80 ? 2 : 1))
        }
        for index in 1..<(places.count - 1) {
            let turn = TurnKind.between(NavMap.bearing(places[index - 1], places[index]), NavMap.bearing(places[index], places[index + 1]))
            let bent = abs(turn) >= bends
            if total != 0, bent ? (turn > 0) != (total > 0) : quiet >= 1 { close(index - quiet) }
            if bent {
                if total == 0 { from = index }
                total += turn
                quiet = 0
            } else if total != 0 {
                quiet += 1
            }
        }
        if total != 0 { close(places.count - 1 - quiet) }
        return found
    }

    /// The next two for the glasses: `r3 300 ft`. The distance goes down in steps, for it to be sent now and then only.
    static func text(_ bends: [Bend], at place: Double, imperial: Bool) -> String {
        // In the bend itself it is said until its end.
        var low = 0, high = bends.count
        while low < high {
            let middle = (low + high) / 2
            if bends[middle].end <= place { low = middle + 1 } else { high = middle }
        }
        return bends[low...].prefix(2).prefix { $0.start - place <= reach }.map { bend in
            let far = bend.start - place
            return "\(bend.turns < 0 ? "l" : "r")\(bend.sharp) " + (far < 15 ? "now" : steps(far, imperial: imperial))
        }.joined(separator: GlassesWire.separator)
    }

    private static func steps(_ metres: Double, imperial: Bool) -> String {
        let unit = imperial ? metres * 3.28084 : metres
        let step = imperial ? (unit < 1000 ? 100.0 : 500) : (unit < 300 ? 25 : 100)
        return "\(Int(max(1, (unit / step).rounded()) * step)) \(imperial ? "ft" : "m")"
    }
}
