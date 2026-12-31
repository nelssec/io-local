import CoreLocation
import Foundation
import Observation
import UIKit

/// The streets around the wearer on the glasses' Navigation page while no route is under way (`IdleMap`).
///
/// The position is used only while that page is in front on the glasses, their display is on and Lens is open on the phone: the
/// location manager here never gets the right to go on in the background, and never asks for permission. For the streets it goes
/// to the owner's relay, or with no relay to Apple (`StreetFinder`); for the name of the street to Apple.
@MainActor
@Observable
final class StreetMap: NSObject, CLLocationManagerDelegate {
    static let shared = StreetMap()

    @ObservationIgnored private let locator = CLLocationManager()
    @ObservationIgnored private var asked = false
    @ObservationIgnored private var lease: Task<Void, Never>?
    @ObservationIgnored private var locating = false
    /// What the glasses were last given from here.
    @ObservationIgnored private var frame = NavFrame.off
    @ObservationIgnored private var follow = IdleMap.Follow()
    @ObservationIgnored private var street = IdleMap.Street()
    @ObservationIgnored private var roads: [String] = []
    /// Where the wearer is on it, as last told: it moves less often than positions come.
    @ObservationIgnored private var pose = ""
    @ObservationIgnored private var mode = BrainMode.saved()
    @ObservationIgnored private var fetching = false
    @ObservationIgnored private var failedAt: Date?
    @ObservationIgnored private let finder = StreetFinder()
    private var switched = 0

    override private init() {
        super.init()
        locator.delegate = self
        locator.desiredAccuracy = kCLLocationAccuracyNearestTenMeters
        locator.distanceFilter = NavMap.step
        for name in [UIApplication.didBecomeActiveNotification, UIApplication.didEnterBackgroundNotification] {
            NotificationCenter.default.addObserver(forName: name, object: nil, queue: .main) { _ in
                Task { @MainActor in StreetMap.shared.settle() }
            }
        }
    }

    /// "Show the map with no route", for the way Lens works now.
    var on: Bool {
        get {
            _ = switched
            return IdleMap.on(.saved())
        }
        set {
            UserDefaults.standard.set(newValue, forKey: IdleMap.key(.saved()))
            switched += 1
            settle()
        }
    }

    /// The glasses opened their Navigation page, still have it in front, or left it.
    func page(open: Bool) {
        asked = open
        lease?.cancel()
        lease = !open ? nil : Task { [weak self] in
            try? await Task.sleep(for: .seconds(IdleMap.lease))
            if !Task.isCancelled { self?.page(open: false) }
        }
        settle()
    }

    func disconnected() {
        // They hold nothing of it when they are back, and ask again.
        frame = .off
        page(open: false)
    }

    /// The navigator gave the glasses something: a route has the page to itself, and after it the map comes back.
    func routeShown(_ route: NavFrame) {
        frame = .off
        if asked { settle() }
    }

    private func settle() {
        guard asked || locating || frame != .off else { return }
        let allowed = [.authorizedWhenInUse, .authorizedAlways].contains(locator.authorizationStatus)
        let relay = BrainMode.isPhone || Relay.current != nil
        let stand = IdleMap.stand(asked: asked, on: on && relay, allowed: allowed, route: Navigator.shared.running && Navigator.shared.frame != .off,
                                  front: UIApplication.shared.applicationState != .background)
        if stand != .map, locating {
            locating = false
            locator.stopUpdatingLocation()
            follow.rest()
        }
        switch stand {
        case .aside: frame = .off
        case .off: show(.off)
        case .words(let words): show(NavFrame(text: IdleMap.text(words)))
        case .map:
            if mode != .saved() {
                // Streets from the other place they come from.
                mode = .saved()
                (follow, roads, failedAt) = (IdleMap.Follow(), [], nil)
            }
            // While riding every position is taken as it comes, for the speed; the receiver runs all the same.
            locator.distanceFilter = Travel.shared.mode == .driving ? kCLDistanceFilterNone : NavMap.step
            if locating {
                look()
                place()
                return draw()
            }
            locating = true
            locator.startUpdatingLocation()
        }
    }

    private func show(_ next: NavFrame) {
        guard next != frame else { return }
        frame = next
        GlassesLink.shared.show(next)
    }

    /// Something of what `Travel` says changed.
    func redraw() {
        if asked { settle() }
    }

    private func place() {
        guard let here = follow.here, let anchor = follow.anchor else { return }
        pose = NavMap.pose(here, heading: follow.heading(at: Date().timeIntervalSinceReferenceDate), anchor: anchor)
    }

    private func draw() {
        guard locating, let here = follow.here else { return }
        let travel = Travel.shared.words
        if Travel.shared.noMap { return show(NavFrame(text: IdleMap.text("", travel: travel), bends: "")) }
        guard follow.anchor != nil, failedAt == nil || !roads.isEmpty else { return show(NavFrame(text: IdleMap.text(IdleMap.noStreets, travel: travel))) }
        show(NavFrame(text: IdleMap.text(street.shown(here, heading: follow.heading), travel: travel), pose: pose, roads: roads,
                      marks: follow.anchor.map { MarkFinder.shared.marks(anchor: $0) } ?? ""))
    }

    private func moved(_ location: CLLocation) {
        guard locating else { return }
        Travel.shared.fix(location)
        guard location.horizontalAccuracy >= 0, location.horizontalAccuracy < IdleMap.exact else {
            if frame == .off { show(NavFrame(text: IdleMap.text(IdleMap.looking))) }
            return
        }
        let here = NavMap.Place(lat: location.coordinate.latitude, lon: location.coordinate.longitude)
        let due = follow.fix(here, speed: location.speed, course: location.course, riding: Travel.shared.mode == .driving,
                             time: location.timestamp.timeIntervalSinceReferenceDate)
        look()
        if due { place() }
        // Without a move this is news only when the speed is another.
        draw()
        if street.ask(here, heading: follow.heading, time: Date().timeIntervalSinceReferenceDate) {
            Task {
                street.found(((try? await CLGeocoder().reverseGeocodeLocation(location)) ?? []).first?.thoroughfare ?? "")
                draw()
            }
        }
    }

    /// Other streets, when the map needs them or the last asking failed.
    private func look() {
        guard !Travel.shared.noMap else { return }
        guard let here = follow.here, let next = follow.next ?? (failedAt == nil ? nil : follow.anchor) else { return }
        fetch(around: next, from: here)
    }

    /// Streets for a new middle of the map. The map stays on the old one until they are there, so each set of lines goes to the
    /// glasses once.
    private func fetch(around next: NavMap.Place, from here: NavMap.Place) {
        // The first time, and when it is far behind, the wearer is shown on an empty map meanwhile.
        if follow.anchor.map({ NavMap.distance($0, here) > 500 }) ?? true {
            follow.move(to: next)
            roads = []
        }
        guard !fetching, failedAt.map({ Date().timeIntervalSince($0) > IdleMap.again }) ?? true else { return }
        fetching = true
        let mode = mode, heading = follow.heading ?? 0, rides = follow.rides
        Task {
            var found: [String]?
            if mode == .phone {
                if await finder.look(around: here, heading: heading, riding: rides) { found = finder.linesAround(anchor: next) }
            } else if let lines = try? await Relay.current?.roads(lat: next.lat, lon: next.lon, radius: 620) {
                found = lines.compactMap { NavMap.road(kind: $0.kind, metres: $0.points, centre: next, anchor: next) }
            }
            fetching = false
            guard mode == self.mode else { return }
            failedAt = found == nil ? Date() : nil
            if let found {
                roads = found
                follow.move(to: next)
            }
            place()
            draw()
        }
    }

    nonisolated func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
        guard let last = locations.last else { return }
        Task { @MainActor in moved(last) }
    }

    nonisolated func locationManager(_ manager: CLLocationManager, didFailWithError error: Error) {}

    nonisolated func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
        Task { @MainActor in settle() }
    }
}
