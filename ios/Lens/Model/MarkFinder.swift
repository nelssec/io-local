import Foundation
import MapKit

/// Asks Apple Maps for the places marked on the glasses' map (`MapMarks`): once for each new middle of the map, and only while the glasses
/// have that map in front.
@MainActor
final class MarkFinder {
    static let shared = MarkFinder()

    private var found: [MapMarks.Mark] = []
    private var middle: NavMap.Place?
    private var asked = Date.distantPast
    private var asking = false

    /// What is known around `anchor`. When something new comes later, `Travel` draws again.
    func marks(anchor: NavMap.Place) -> String {
        guard Travel.shared.mapOpen else { return "" }
        look(anchor)
        return MapMarks.text(MapMarks.pick(found, near: anchor, riding: Travel.shared.mode == .driving), anchor: anchor)
    }

    private func look(_ anchor: NavMap.Place) {
        if let middle, NavMap.distance(middle, anchor) < 100 { return }
        guard !asking, Date().timeIntervalSince(asked) > MapMarks.again else { return }
        (asking, asked) = (true, Date())
        Task {
            defer { asking = false }
            let request = MKLocalPointsOfInterestRequest(center: .init(latitude: anchor.lat, longitude: anchor.lon), radius: NavMap.reach)
            request.pointOfInterestFilter = MKPointOfInterestFilter(including: [.gasStation, .evCharger, .hospital, .publicTransport])
            let items: [MKMapItem]
            do {
                items = try await MKLocalSearch(request: request).start().mapItems
            } catch {
                // None there is an answer too; else it is asked for again later.
                guard (error as? MKError)?.code == .placemarkNotFound else { return }
                items = []
            }
            (middle, found) = (anchor, items.compactMap(Self.mark))
            Travel.shared.redraw()
        }
    }

    private static func mark(_ item: MKMapItem) -> MapMarks.Mark? {
        let at = item.placemark.coordinate
        let kind: MapMarks.Kind
        switch item.pointOfInterestCategory {
        case .gasStation?: kind = .fuel
        case .evCharger?: kind = .charger
        case .hospital?: kind = .hospital
        case .publicTransport? where MapMarks.station(item.name ?? ""): kind = .station
        default: return nil
        }
        return .init(kind: kind, place: .init(lat: at.latitude, lon: at.longitude))
    }
}
