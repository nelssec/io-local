import Foundation

/// The few places marked on the glasses' map: petrol stations, chargers, hospitals and railway stations. Which of what Apple Maps knows
/// close by are shown, and how they are told to the glasses (`marks.rs`).
enum MapMarks {
    enum Kind: String, Sendable, CaseIterable {
        case fuel = "f", charger = "e", hospital = "h", station = "t"
    }

    struct Mark: Equatable, Sendable {
        let kind: Kind
        let place: NavMap.Place
    }

    /// In all, and of a kind: more would hide the streets.
    static let most = 8, ofKind = 3
    /// Of two of a kind this near each other one is shown. Metres.
    static let apart = 60.0
    /// They are asked for again around a new middle of the map, not more often than this. Seconds.
    static let again = 30.0

    /// Apple has one kind for a railway station and for every bus stop, so a stop has to call itself a station.
    static func station(_ name: String) -> Bool {
        let name = name.lowercased()
        return ["station", "transit cent", "terminal", "railway", "bahnhof", "gare ", "metro", "subway", "underground", "stazione", "estaci", "estació"]
            .contains { name.contains($0) } && !name.contains("bus stop")
    }

    /// Those worth their place, the nearest first. On foot petrol and chargers are of no use.
    static func pick(_ marks: [Mark], near here: NavMap.Place, riding: Bool) -> [Mark] {
        var kept: [Mark] = []
        let sorted = marks.map { ($0, NavMap.distance($0.place, here)) }.sorted { $0.1 < $1.1 }.map(\.0)
        for mark in sorted where riding || mark.kind == .hospital || mark.kind == .station {
            let same = kept.filter { $0.kind == mark.kind }
            guard same.count < ofKind, !same.contains(where: { NavMap.distance($0.place, mark.place) < apart }) else { continue }
            kept.append(mark)
            if kept.count == most { break }
        }
        return kept
    }

    /// `f8a90` for each: what it is, and where on the map around `anchor`.
    static func text(_ marks: [Mark], anchor: NavMap.Place) -> String {
        marks.compactMap { mark in
            let d = NavMap.metres(mark.place, from: anchor)
            guard let x = NavMap.unit(d.east), let y = NavMap.unit(d.north) else { return nil }
            return mark.kind.rawValue + String(format: "%02x%02x", x, y)
        }.joined()
    }
}
