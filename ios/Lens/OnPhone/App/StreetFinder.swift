import Foundation
import MapKit

/// Asks Apple Maps for the short routes of `PhoneStreets`, a few at each turn ahead, and keeps what came for as long as the route runs.
@MainActor
final class StreetFinder {
    private var path: [PhoneStreets.Spot] = []
    private var along: [Double] = []
    private var ends: [Double] = []
    private var asked: Set<Double> = []
    private var found: [(turn: PhoneStreets.Turn, line: [PhoneStreets.Spot])] = []
    /// With no route: the streets found around the wearer, and from where they were asked for.
    private var around: [[PhoneStreets.Spot]] = []
    private var askedFrom: [PhoneStreets.Spot] = []
    private var lookedAt = Date.distantPast
    /// When Apple was asked, by any of these: a route right after the map without one counts with it.
    private static var times: [Date] = []
    /// Apple has had enough for now.
    private static var rest = Date.distantPast
    private var run = 0

    /// A route has been planned, or planned again.
    func begin(_ route: [NavMap.Place], along: [Double], ends: [Double]) {
        path = route.map { .init(lat: $0.lat, lon: $0.lon) }
        (self.along, self.ends, asked, found) = (along, ends, [], [])
        run += 1
    }

    func end() { begin([], along: [], ends: []) }

    /// Looks at the turns ahead that have not been looked at yet. Returns whether anything new came.
    func look(from here: Double) async -> Bool {
        let run = run
        var new = false
        // Those passed long ago are off the map.
        found.removeAll { $0.turn.along < here - 1500 }
        for turn in PhoneStreets.turns(path, along, ends: ends, from: here).prefix(3) where !asked.contains(turn.along) {
            let ways = PhoneStreets.ways(turn)
            guard Self.may(ways.count) else { break }
            asked.insert(turn.along)
            for way in ways {
                Self.times.append(Date())
                do {
                    let line = try await Self.route(from: turn.before, to: way)
                    guard run == self.run else { return false }
                    for street in PhoneStreets.streets(line, beside: path, near: turn) { found.append((turn, street)); new = true }
                } catch let error as MKError where error.code == .loadingThrottled {
                    Self.rest = Date() + 120
                    return new
                } catch {
                    // No way there: one street fewer.
                    guard run == self.run else { return false }
                }
            }
        }
        return new
    }

    private static func may(_ count: Int) -> Bool {
        let now = Date()
        times.removeAll { now.timeIntervalSince($0) > 60 }
        return now > rest && times.count + count <= PhoneStreets.perMinute
    }

    /// With no route: looks along the streets around the wearer. Returns false when Apple did not answer at all.
    func look(around place: NavMap.Place, heading: Double, riding: Bool) async -> Bool {
        let here = PhoneStreets.Spot(lat: place.lat, lon: place.lon)
        around.removeAll { !$0.contains { PhoneStreets.distance($0, here) < 1500 } }
        askedFrom.removeAll { PhoneStreets.distance($0, here) > 1000 }
        let ways = PhoneStreets.waysAround(here, heading: heading, riding: riding)
        // Too soon, or looked at before: with the streets there are.
        guard !askedFrom.contains(where: { PhoneStreets.distance($0, here) < PhoneStreets.lookedNear }),
              Date().timeIntervalSince(lookedAt) >= PhoneStreets.lookAgain, Self.may(ways.count) else { return !around.isEmpty }
        lookedAt = Date()
        var answered = false
        for way in ways {
            Self.times.append(Date())
            do {
                let line = try await Self.route(from: here, to: way, walking: !riding)
                answered = true
                around += PhoneStreets.streets(line, beside: around, near: here, within: PhoneStreets.keepAround)
            } catch let error as MKError where error.code == .loadingThrottled {
                Self.rest = Date() + 120
                break
            } catch let error as MKError where error.code == .directionsNotFound || error.code == .placemarkNotFound {
                // No way there: one street fewer.
                answered = true
            } catch {}
        }
        if answered { askedFrom.append(here) }
        return answered
    }

    /// What was found around the wearer, as lines for the glasses' map around `anchor`.
    func linesAround(anchor: NavMap.Place) -> [String] {
        around.compactMap { NavMap.road(kind: 2, metres: PhoneStreets.metres($0, around: .init(lat: anchor.lat, lon: anchor.lon)), centre: anchor, anchor: anchor) }.suffix(60)
    }

    /// What has been found, as lines for the glasses' map around `anchor`.
    func lines(anchor: NavMap.Place) -> [String] {
        found.compactMap { NavMap.road(kind: 2, metres: PhoneStreets.metres($0.line, around: .init(lat: anchor.lat, lon: anchor.lon)), centre: anchor, anchor: anchor) }.suffix(60)
    }

    private static func route(from: PhoneStreets.Spot, to: PhoneStreets.Spot, walking: Bool = false) async throws -> [PhoneStreets.Spot] {
        func item(_ spot: PhoneStreets.Spot) -> MKMapItem { MKMapItem(placemark: MKPlacemark(coordinate: .init(latitude: spot.lat, longitude: spot.lon))) }
        let request = MKDirections.Request()
        (request.source, request.destination, request.transportType) = (item(from), item(to), walking ? .walking : .automobile)
        guard let line = try await MKDirections(request: request).calculate().routes.first?.polyline else { return [] }
        var points = [CLLocationCoordinate2D](repeating: .init(), count: line.pointCount)
        line.getCoordinates(&points, range: NSRange(location: 0, length: points.count))
        return points.map { .init(lat: $0.latitude, lon: $0.longitude) }
    }
}
