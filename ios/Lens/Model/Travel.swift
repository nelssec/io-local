import CoreLocation
import Foundation
import Observation

/// On foot or in a car, and how fast, for the route and for the glasses. It has no position of its own: the route
/// (`Navigator`) or the map without one (`StreetMap`) passes on what it gets.
@MainActor
@Observable
final class Travel {
    static let shared = Travel()
    private static let key = "travelMode"

    private(set) var mode: TravelMode
    @ObservationIgnored private var rule: TravelRule
    @ObservationIgnored private var ground = GroundSpeed()
    /// The glasses have the map or the driving screen in front, with the display on.
    @ObservationIgnored private(set) var watched = false
    /// They show the speed and the bends, and no map.
    @ObservationIgnored private(set) var noMap = false
    /// The Navigation page with a map on it.
    @ObservationIgnored private(set) var mapOpen = false
    @ObservationIgnored private var lease: Task<Void, Never>?
    @ObservationIgnored private var gone: Task<Void, Never>?
    /// What was chosen here or on the glasses, kept for the next route.
    private var chosen: TravelMode?
    var unit: SpeedUnit {
        didSet {
            UserDefaults.standard.set(unit.rawValue, forKey: SpeedUnit.key)
            redraw()
        }
    }

    private init() {
        let chosen = UserDefaults.standard.string(forKey: Self.key).flatMap { TravelMode(rawValue: $0) }
        self.chosen = chosen
        unit = .saved()
        mode = chosen ?? .walking
        rule = TravelRule(chosen ?? .walking)
    }

    /// What the next route starts as: driving, until something else is chosen.
    var forRoutes: TravelMode { chosen ?? .driving }

    /// Set by the wearer.
    func choose(_ mode: TravelMode) {
        chosen = mode
        UserDefaults.standard.set(mode.rawValue, forKey: Self.key)
        rule.set(mode, byHand: true)
        changed()
    }

    /// A route begins, or ended. With none, and nothing chosen, on foot until the speed says otherwise.
    func begin(_ mode: TravelMode) {
        rule.set(mode, byHand: false)
        self.mode = mode
    }

    func end() { begin(chosen ?? .walking) }

    /// What the glasses say of their pages (`IdleMap`): 1 the Navigation page, 3 the driving screen, 0 neither, 2 a press that changes the mode,
    /// 4 one that ends the route, 5 the place `look` of those found. `look`: what the page shows, 2 the speed and the bends without a map.
    func page(_ page: Int, look: Int = 0) {
        if page == 2 { return choose(mode.other) }
        if page == 4 { return Navigator.shared.stop() }
        if page == 5 { return NearbyPlaces.shared.go(look) }
        lease?.cancel()
        let shown = page != 0
        lease = !shown ? nil : Task { [weak self] in
            try? await Task.sleep(for: .seconds(IdleMap.lease))
            if !Task.isCancelled { self?.page(0) }
        }
        StreetMap.shared.page(open: page == 1)
        let map = page == 1 && look != 2
        guard shown != watched || noMap != (look == 2) || mapOpen != map else { return }
        (watched, noMap, mapOpen) = (shown, look == 2, map)
        redraw()
    }

    func fix(_ location: CLLocation) {
        let time = location.timestamp.timeIntervalSinceReferenceDate
        let good = ground.take(speed: location.speed, accuracy: location.speedAccuracy, time: time)
        if rule.fix(speed: location.speed, time: time) { changed() }
        guard good, watched, mode == .driving else { return }
        // The number goes when no other follows.
        gone?.cancel()
        gone = Task { [weak self] in
            try? await Task.sleep(for: .seconds(GroundSpeed.fresh + 0.2))
            if !Task.isCancelled { self?.redraw() }
        }
    }

    /// For the glasses: the mode, and in a car the speed while it can be seen.
    var words: String {
        guard mode == .driving, watched else { return mode.letter }
        return mode.letter + ground.words(at: Date().timeIntervalSinceReferenceDate, metric: unit.metric())
    }

    private func changed() {
        guard mode != rule.mode else { return }
        mode = rule.mode
        LinkJournal.note("travelling: \(mode.rawValue)")
        Navigator.shared.travelChanged()
        redraw()
    }

    /// What the glasses show again, with what is known now.
    func redraw() {
        Navigator.shared.redraw()
        StreetMap.shared.redraw()
    }
}
