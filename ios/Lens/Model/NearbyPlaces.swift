import CoreLocation
import Foundation
import MapKit
import UIKit

/// Places close by for a search spoken on the glasses' Navigation page. Apple Maps finds them, as for a search in Lens itself; the
/// route to the one picked there begins here.
@MainActor
final class NearbyPlaces {
    static let shared = NearbyPlaces()

    /// What the glasses list, in their order.
    private var found: [MKMapItem] = []

    /// What the glasses are to show for what was said.
    func find(_ wanted: String) async -> String {
        found = []
        let front = UIApplication.shared.applicationState != .background
        // iOS gives no position to an app that is put away, but for a route under way.
        guard front || Navigator.shared.state == .driving else { return NearText.openLens }
        guard let here = await Navigator.shared.position() else { return IdleMap.looking }
        let request = MKLocalSearch.Request()
        request.naturalLanguageQuery = wanted
        request.region = MKCoordinateRegion(center: here.coordinate, latitudinalMeters: 20_000, longitudinalMeters: 20_000)
        let items: [MKMapItem]
        do {
            items = try await MKLocalSearch(request: request).start().mapItems
        } catch {
            guard (error as? MKError)?.code != .placemarkNotFound else { return NearText.nothing(wanted) }
            return "Apple Maps did not answer"
        }
        let near = items.compactMap { item in item.placemark.location.map { (item: item, metres: $0.distance(from: here)) } }
            .sorted { $0.metres < $1.metres }.prefix(NearText.most)
        guard !near.isEmpty else { return NearText.nothing(wanted) }
        found = near.map(\.item)
        return NearText.list(wanted, near.map { ($0.item.name ?? "Unnamed place", $0.metres) }, imperial: Locale.current.measurementSystem != .metric)
    }

    /// The wearer picked one.
    func go(_ index: Int) {
        guard found.indices.contains(index) else { return }
        let item = found[index]
        Task { await Navigator.shared.go(to: item) }
    }
}
