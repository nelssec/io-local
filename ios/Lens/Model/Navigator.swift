import CoreLocation
import Foundation
import MapKit
import Observation
import UIKit

/// Turn-by-turn directions for the glasses, on foot or in a car (`Travel`). Apple finds the place, plans the route and words the
/// turns; the street lines around the car come from the road data on your own desktop. The
/// phone's position goes to Apple for the route and to your desktop for the streets, nowhere else.
/// With no relay the streets at the turns ahead come from Apple too (`StreetFinder`).
@MainActor
@Observable
final class Navigator: NSObject, CLLocationManagerDelegate {
    static let shared = Navigator()

    enum State: Equatable {
        case idle
        case working(String)
        case driving
        case arrived
        case failed(String)
    }

    private(set) var state: State = .idle
    private(set) var destination = ""
    private(set) var instruction = ""
    private(set) var toTurn = ""
    private(set) var totals = ""
    /// Whether the last request for street lines worked. The route shows either way.
    private(set) var streets = true

    @ObservationIgnored private let locator = CLLocationManager()
    @ObservationIgnored private var waiting: CheckedContinuation<CLLocation?, Never>?
    @ObservationIgnored private var target: MKMapItem?
    @ObservationIgnored private var path: [NavMap.Place] = []
    /// Distance along the route to each point of `path`.
    @ObservationIgnored private var along: [Double] = []
    /// For each step with something to say: where on the route it ends, and its words.
    @ObservationIgnored private var steps: [(end: Double, words: String, turn: String)] = []
    @ObservationIgnored private var bends: [BendFinder.Bend] = []
    @ObservationIgnored private var travelTime = 0.0
    @ObservationIgnored private var anchor: NavMap.Place?
    @ObservationIgnored private var roads: [String] = []
    @ObservationIgnored private var roadsFor: NavMap.Place?
    @ObservationIgnored private var fetching = false
    @ObservationIgnored private let finder = StreetFinder()
    @ObservationIgnored private var offRoute = OffRoute()
    @ObservationIgnored private let memory = TripMemory()
    @ObservationIgnored private var savedAt = Date.distantPast
    /// Told on the glasses that a route waits for Lens to be opened.
    @ObservationIgnored private var askedToOpen = false
    @ObservationIgnored private var lastSent = Date.distantPast
    /// What the route under way is for, and the asking for one after that was changed.
    @ObservationIgnored private var routed = TravelMode.driving
    @ObservationIgnored private var changing: Task<Void, Never>?
    @ObservationIgnored private var arrival: Arrival?
    @ObservationIgnored private var leaving: Task<Void, Never>?
    @ObservationIgnored private var turnNear = TurnNear()
    @ObservationIgnored private var arriving = Arriving()
    /// Why the route is still for the other way to travel.
    private(set) var unchanged = ""
    @ObservationIgnored private(set) var frame = NavFrame.off

    override private init() {
        super.init()
        locator.delegate = self
        locator.desiredAccuracy = kCLLocationAccuracyBestForNavigation
        locator.activityType = .automotiveNavigation
        NotificationCenter.default.addObserver(forName: UIApplication.didBecomeActiveNotification, object: nil, queue: .main) { _ in
            Task { @MainActor in
                Navigator.shared.followWatchers()
                await Navigator.shared.resume()
            }
        }
        Task { @MainActor in await Navigator.shared.resume() }
    }

    /// Goes on with a route that ended because iOS ended Lens. iOS gives the position only to an
    /// app that is open, so when Lens came back by itself the wearer is asked to open it.
    private func resume() async {
        // (Failed: it was tried without a network, and what to go on with is still there.)
        switch state {
        case .idle, .failed: break
        default: return
        }
        guard let trip = memory.trip() else { return }
        guard UIApplication.shared.applicationState == .active else {
            guard !askedToOpen else { return }
            askedToOpen = true
            // The glasses may still be connecting.
            for _ in 0..<60 where !GlassesLink.shared.connected { try? await Task.sleep(for: .seconds(1)) }
            guard state == .idle, UIApplication.shared.applicationState != .active, memory.trip() != nil else { return }
            GlassesLink.shared.post(.live(kind: .card, text: "The route to \(trip.name) stopped. Open Lens on your phone to go on."))
            return
        }
        LinkJournal.note("going on with a route that ended with Lens")
        let item = MKMapItem(placemark: MKPlacemark(coordinate: CLLocationCoordinate2D(latitude: trip.lat, longitude: trip.lon)))
        item.name = trip.name
        await start(trip.name, request: nil, known: item, again: trip)
    }

    /// The route is still under way: noted once a minute, so that it is known what to go on with.
    private func remember(now: Date = Date()) {
        guard let target, now.timeIntervalSince(savedAt) >= 60 else { return }
        savedAt = now
        let place = target.placemark.coordinate
        memory.save(.init(name: destination, lat: place.latitude, lon: place.longitude, seen: now))
    }

    var running: Bool { state == .driving || state == .arrived }

    /// Where the phone last knew it was, for suggesting places nearby.
    var lastKnown: CLLocation? { locator.location }

    /// Start to a place picked from Apple Maps' suggestions.
    func start(_ picked: MKLocalSearchCompletion) async {
        let label = picked.subtitle.isEmpty ? picked.title : "\(picked.title), \(picked.subtitle)"
        await start(label, request: MKLocalSearch.Request(completion: picked))
    }

    /// Find `query` near here and start to it: as last chosen, or `by`.
    func start(_ query: String, by: TravelMode? = nil) async {
        await start(query, request: nil, by: by)
    }

    /// Where the phone is, for a search near it; it never asks for permission.
    func position() async -> CLLocation? {
        guard [.authorizedWhenInUse, .authorizedAlways].contains(locator.authorizationStatus), waiting == nil else { return nil }
        return await locate()
    }

    /// To a place picked on the glasses. With a route under way that goes on until there is the other: Lens may be put away, and iOS
    /// would not give it the position again.
    func go(to item: MKMapItem) async {
        let name = item.name ?? "the place"
        GlassesLink.shared.post(.note("Planning the route to \(name)"))
        guard state == .driving, let here = locator.location, let before = target else {
            await start(name, request: nil, known: item)
            if case .failed(let why) = state { GlassesLink.shared.post(.note(why)) }
            return
        }
        changing?.cancel()
        target = item
        let mode = Travel.shared.mode
        let plan = await self.plan(from: here, as: mode, limit: 30)
        // Ended, or changed, meanwhile.
        guard state == .driving, target === item else { return }
        guard case .route(let route) = plan, route.polyline.pointCount >= 2 else {
            target = before
            return GlassesLink.shared.post(.note("No route there. The other one goes on."))
        }
        destination = name
        offRoute = OffRoute()
        turnNear = TurnNear()
        savedAt = .distantPast
        PlaceSearch.remember(name)
        take(route, as: mode)
        update(locator.location ?? here)
    }

    /// Start driving to a place shared from a maps app.
    func start(_ shared: SharedPlace) async {
        var place = shared
        if let follow = place.follow {
            // A short link: ask where it leads, which is the page for the place.
            state = .working("Opening the shared link...")
            var request = URLRequest(url: follow)
            request.httpMethod = "HEAD"
            if let landed = try? await URLSession.shared.data(for: request).1.url,
               let found = SharedPlace.read(url: landed, text: nil), found.follow == nil {
                place = found
            } else {
                state = .failed("Lens could not tell which place that link is for.")
                return
            }
        }
        if let latitude = place.latitude, let longitude = place.longitude {
            let item = MKMapItem(placemark: MKPlacemark(coordinate: CLLocationCoordinate2D(latitude: latitude, longitude: longitude)))
            item.name = place.name.isEmpty ? (place.address.isEmpty ? "Shared place" : place.address) : place.name
            await start(place.query.isEmpty ? "Shared place" : place.query, request: nil, known: item)
        } else {
            await start(place.query)
        }
    }

    /// Ask for the phone's position now, so suggestions favour places nearby.
    func warm() {
        if locator.authorizationStatus == .notDetermined { locator.requestWhenInUseAuthorization() }
        if locator.location == nil || locator.location!.timestamp.timeIntervalSinceNow < -300 { locator.requestLocation() }
    }

    private func start(_ query: String, request: MKLocalSearch.Request?, known: MKMapItem? = nil, again: TripMemory.Trip? = nil, by: TravelMode? = nil) async {
        stop()
        Travel.shared.begin(by ?? Travel.shared.forRoutes)
        // Not lost if this does not get as far as a route, for want of a network.
        if let again { memory.save(again) }
        state = .working("Finding where you are...")
        guard let here = await locate() else {
            state = .failed("Lens could not get your location. Allow it in Settings > Privacy > Location Services > Lens.")
            return
        }
        state = .working("Looking for \(query)...")
        let search = request ?? MKLocalSearch.Request()
        if request == nil { search.naturalLanguageQuery = query }
        search.region = MKCoordinateRegion(center: here.coordinate, latitudinalMeters: 40_000, longitudinalMeters: 40_000)
        var result = known
        if result == nil { result = try? await MKLocalSearch(request: search).start().mapItems.first }
        guard let found = result else {
            state = .failed("Apple Maps found nothing for \"\(query)\".")
            return
        }
        target = found
        destination = found.name ?? query
        state = .working("Planning the route...")
        let mode = Travel.shared.mode
        switch await plan(from: here, as: mode, limit: 30) {
        case .route(let route):
            take(route, as: mode)
        case .none(let why):
            state = .failed(why == .network ? "Apple Maps did not answer. Check that the phone has a network." : "Apple Maps could not plan a route there.")
            return
        }
        if again == nil { PlaceSearch.remember(query) }
        track(true)
        state = .driving
        remember()
        update(here)
    }

    func stop() {
        track(false)
        target = nil
        path = []
        steps = []
        anchor = nil
        roads = []
        roadsFor = nil
        finder.end()
        offRoute = OffRoute()
        memory.forget()
        savedAt = .distantPast
        changing?.cancel()
        leaving?.cancel()
        arrival = nil
        turnNear = TurnNear()
        arriving = Arriving()
        unchanged = ""
        Travel.shared.end()
        state = .idle
        instruction = ""
        toTurn = ""
        totals = ""
        send(.off)
    }

    // MARK: Route

    private enum Plan {
        case route(MKRoute)
        case none(OffRoute.Trouble)
    }

    /// Asks Apple for a route from here, and gives up after `limit` seconds.
    private func plan(from here: CLLocation, as mode: TravelMode, limit: Double) async -> Plan {
        guard let target else { return .none(.noWay) }
        let request = MKDirections.Request()
        request.source = MKMapItem(placemark: MKPlacemark(coordinate: here.coordinate))
        request.destination = target
        request.transportType = mode == .walking ? .walking : .automobile
        let directions = MKDirections(request: request)
        let timer = Task {
            try? await Task.sleep(for: .seconds(limit))
            if !Task.isCancelled { directions.cancel() }
        }
        defer { timer.cancel() }
        do {
            guard let route = try await directions.calculate().routes.first else { return .none(.noWay) }
            return .route(route)
        } catch {
            let code = (error as? MKError)?.code
            return .none(code == .directionsNotFound || code == .placemarkNotFound ? .noWay : .network)
        }
    }

    private func take(_ route: MKRoute, as mode: TravelMode) {
        (routed, unchanged) = (mode, "")
        locator.activityType = mode == .walking ? .fitness : .automotiveNavigation
        var points = [CLLocationCoordinate2D](repeating: .init(), count: route.polyline.pointCount)
        route.polyline.getCoordinates(&points, range: NSRange(location: 0, length: points.count))
        path = points.map { NavMap.Place(lat: $0.latitude, lon: $0.longitude) }
        along = [0]
        for (a, b) in zip(path, path.dropFirst()) { along.append(along[along.count - 1] + NavMap.distance(a, b)) }
        // Apple gives each step its length; they add up along the route in order.
        var end = 0.0
        steps = []
        for step in route.steps {
            end += step.distance
            if !step.instructions.isEmpty { steps.append((end: end, words: step.instructions, turn: "")) }
        }
        for at in steps.indices {
            let round = NavMap.turn(steps[at].words) == "roundabout"
            steps[at].turn = TurnKind.code(steps[at].words, angle: TurnKind.angle(path, along, at: steps[at].end, wide: round))
        }
        bends = mode == .driving ? BendFinder.find(path, along, turns: steps.filter { $0.turn != "s" }.map(\.end)) : []
        travelTime = route.expectedTravelTime
        if BrainMode.isPhone { finder.begin(path, along: along, ends: steps.map(\.end)) }
    }

    /// From on foot to a car, or back: the route is asked for again, once. The two seconds are for a second thought.
    func travelChanged() {
        changing?.cancel()
        unchanged = ""
        guard state == .driving else { return }
        changing = Task {
            try? await Task.sleep(for: .seconds(2))
            let mode = Travel.shared.mode
            guard !Task.isCancelled, state == .driving, mode != routed, let here = locator.location else { return }
            let plan = await self.plan(from: here, as: mode, limit: 30)
            guard !Task.isCancelled, state == .driving else { return }
            switch plan {
            case .route(let route) where route.polyline.pointCount >= 2:
                offRoute = OffRoute()
                take(route, as: mode)
                redraw()
            case .route, .none(.noWay): unchanged = "Apple Maps has no route for \(mode.label.lowercased()) there. This is the one for \(routed.label.lowercased())."
            case .none(.network): unchanged = "Apple Maps did not answer. This is still the route for \(routed.label.lowercased())."
            }
        }
    }

    /// The same again with what `Travel` says now.
    func redraw() {
        if state == .driving, let last = locator.location { update(last) }
    }

    /// Asks for a new route while the wearer goes on; the map goes on with them.
    private func replan(from location: CLLocation) {
        let wanted = target, mode = Travel.shared.mode
        Task {
            let plan = await self.plan(from: location, as: mode, limit: OffRoute.limit)
            // The route was ended, or another begun, meanwhile.
            guard state == .driving, target === wanted else { return }
            switch plan {
            case .route(let route) where route.polyline.pointCount >= 2:
                if offRoute.found() { take(route, as: mode) }
            case .route: offRoute.failed(.noWay, at: Date())
            case .none(let why): offRoute.failed(why, at: Date())
            }
            update(locator.location ?? location)
        }
    }

    /// The nearest place on the route to `place`: how far along it is, how far off it, and the
    /// compass bearing of the route there.
    private func nearest(_ place: NavMap.Place) -> (along: Double, off: Double, index: Int, bearing: Double) {
        var best = (along: 0.0, off: Double.infinity, index: 0, bearing: 0.0)
        for index in 0..<(path.count - 1) {
            let a = path[index], b = path[index + 1]
            let ab = NavMap.metres(b, from: a), ap = NavMap.metres(place, from: a)
            let squared = ab.east * ab.east + ab.north * ab.north
            let t = squared == 0 ? 0 : max(0, min(1, (ap.east * ab.east + ap.north * ab.north) / squared))
            let off = ((ap.east - t * ab.east) * (ap.east - t * ab.east) + (ap.north - t * ab.north) * (ap.north - t * ab.north)).squareRoot()
            if off < best.off {
                best = (along[index] + t * squared.squareRoot(), off, index, NavMap.bearing(a, b))
            }
        }
        return best
    }

    private func update(_ location: CLLocation) {
        guard state == .driving, path.count >= 2 else { return }
        remember()
        let here = NavMap.Place(lat: location.coordinate.latitude, lon: location.coordinate.longitude)
        let spot = nearest(here)
        let total = along[along.count - 1]
        let remaining = max(0, total - spot.along)
        // Beside the route is not at its end, however little of it is left; but a car may stand there.
        let there = arriving.fix(remaining: spot.off > OffRoute.far ? .infinity : remaining, off: NavMap.distance(here, path[path.count - 1]),
                                 speed: location.speed, mode: Travel.shared.mode, at: Date())
        // Off the route for a few fixes in a row: plan again from here, and say so until it is done.
        if !there, case .away(let ask) = offRoute.fix(off: spot.off, at: Date()) {
            if ask { replan(from: location) }
            return showAway(here, location, spot.index)
        }
        if there {
            state = .arrived
            memory.forget()
            instruction = "You have arrived"
            arrive(here)
        }
        // A step's words are for what to do at its end ("in 670 ft, turn left"), so the next thing to
        // do is the first step that ends ahead of here.
        let ahead = steps.firstIndex { $0.end > spot.along + 5 }
        let next = ahead.map { steps[$0] }
        let after = ahead.flatMap { $0 + 1 < steps.count ? steps[$0 + 1].words : nil } ?? ""
        let turnIn = next.map { $0.end - spot.along } ?? remaining
        let words = state == .arrived ? "You have arrived" : (next?.words ?? "Continue to \(destination)")
        let seconds = total > 0 ? travelTime * remaining / total : 0
        let imperial = Locale.current.measurementSystem != .metric
        let arrival = Date().addingTimeInterval(seconds).formatted(date: .omitted, time: .shortened)
        instruction = words
        toTurn = NavMap.length(turnIn, imperial: imperial)
        totals = "\(NavMap.length(remaining, imperial: imperial)), about \(max(1, Int((seconds / 60).rounded()))) min"

        let heading = location.course >= 0 && location.speed > 1.5 ? location.course : spot.bearing
        let anchor = follow(here, heading: heading)
        // On foot the glasses turn their arrow to the way to go, against the way the head faces:
        // they are told the bearing to walk. In a car they are not, and draw the turn as ever.
        let travel = Travel.shared
        let toWalk = travel.mode == .walking && state == .driving
            ? NavMap.walkBearing(from: here, path: path, along: along, at: spot.along, routeBearing: spot.bearing) : nil
        // The same fixes check the compass against the way walked (`CompassKeeper`).
        CompassKeeper.shared.moved(location)
        // With the map or the driving screen in front the turn is there already.
        let near = turnNear.near(next?.end ?? total, in: turnIn, speed: location.speed, mode: travel.mode) && !travel.watched
        let now = NavFrame(
            text: NavMap.text(toTurn: turnIn, instruction: words, remaining: remaining, seconds: seconds, arrival: arrival,
                              then: after, destination: destination, imperial: imperial, walking: toWalk,
                              travel: state == .arrived ? travel.mode.letter : travel.words, soon: near, exact: state == .arrived ? "a" : next?.turn ?? "s"),
            pose: NavMap.pose(here, heading: heading, anchor: anchor),
            route: NavMap.route(path, from: spot.index, anchor: anchor),
            roads: roadsFor == anchor ? roads : [],
            marks: MarkFinder.shared.marks(anchor: anchor),
            bends: travel.noMap && travel.mode == .driving ? BendFinder.text(bends, at: spot.along, imperial: imperial) : nil
        )
        showIfNew(now)
    }

    /// The position is still taken for these minutes, roughly: to see them go on, and because without it iOS would put
    /// Lens to rest with the route still on the glasses.
    private func arrive(_ here: NavMap.Place) {
        if watchers.isEmpty { sharp(false) }
        arrival = Arrival(at: here, time: Date())
        leaving = Task {
            for wait in [Arrival.said, Arrival.ends - Arrival.said] {
                try? await Task.sleep(for: .seconds(wait + 0.1))
                guard !Task.isCancelled else { return }
                leave()
            }
        }
    }

    private func leave(_ location: CLLocation? = nil) {
        let here = location.flatMap { $0.horizontalAccuracy <= 100 ? NavMap.Place(lat: $0.coordinate.latitude, lon: $0.coordinate.longitude) : nil }
        switch arrival?.now(Date(), here: here) {
        case .over: stop()
        case .quiet where frame != .off: send(.off)
        default: break
        }
    }

    /// The map while there is no route from here: it moves, and the words say what is the matter.
    private func showAway(_ here: NavMap.Place, _ location: CLLocation, _ index: Int) {
        instruction = offRoute.words
        toTurn = ""
        totals = ""
        let heading = max(0, location.course)
        let anchor = follow(here, heading: heading)
        showIfNew(NavFrame(
            text: NavMap.offRoute(offRoute.words, destination: destination, travel: Travel.shared.words), pose: NavMap.pose(here, heading: heading, anchor: anchor),
            route: NavMap.route(path, from: index, anchor: anchor), roads: roadsFor == anchor ? roads : [],
            bends: Travel.shared.noMap && Travel.shared.mode == .driving ? "" : nil))
    }

    /// Keeps the wearer well inside the map: moves its anchor before they near the edge.
    private func follow(_ here: NavMap.Place, heading: Double) -> NavMap.Place {
        let kept = anchor.flatMap { NavMap.distance($0, here) > 300 ? nil : $0 } ?? here
        anchor = kept
        if roadsFor != kept { fetchRoads(for: kept, heading: heading) }
        return kept
    }

    private func showIfNew(_ now: NavFrame) {
        // Once a second is as fast as the glasses need it.
        if now != frame, Date().timeIntervalSince(lastSent) > 0.9 || now.text.isEmpty != frame.text.isEmpty {
            send(now)
        }
    }

    private func fetchRoads(for wanted: NavMap.Place, heading: Double) {
        if BrainMode.isPhone { return streetsFromApple(for: wanted) }
        guard !fetching, let relay = Relay.current else { return }
        // The map shows more of what is ahead than behind, and the desktop sends the nearest
        // streets first, so ask about a spot a little way ahead.
        let radians = heading * .pi / 180
        let centre = NavMap.Place(
            lat: wanted.lat + 200 * cos(radians) / 111_320,
            lon: wanted.lon + 200 * sin(radians) / (111_320 * cos(wanted.lat * .pi / 180))
        )
        fetching = true
        Task {
            defer { fetching = false }
            // Further than the map reaches, so turning the map never shows an empty corner.
            guard let lines = try? await relay.roads(lat: centre.lat, lon: centre.lon, radius: 620) else {
                streets = false
                return
            }
            streets = true
            guard anchor == wanted else { return }
            roads = lines.compactMap { NavMap.road(kind: $0.kind, metres: $0.points, centre: centre, anchor: wanted) }
            roadsFor = wanted
            if let last = locator.location { update(last) }
        }
    }

    /// With no relay: what is known of the streets goes on the map at once, and what is found at the turns ahead when it comes.
    private func streetsFromApple(for wanted: NavMap.Place) {
        roads = finder.lines(anchor: wanted)
        roadsFor = wanted
        streets = true
        guard !fetching else { return }
        fetching = true
        let here = nearest(wanted).along
        Task {
            defer { fetching = false }
            guard await finder.look(from: here), let anchor, roadsFor == anchor else { return }
            roads = finder.lines(anchor: anchor)
            if let last = locator.location { update(last) }
        }
    }

    private func send(_ next: NavFrame) {
        frame = next
        lastSent = Date()
        GlassesLink.shared.show(next)
        StreetMap.shared.routeShown(next)
    }

    // MARK: Location

    /// Whether positions are coming in, one after another.
    @ObservationIgnored private var tracking = false
    /// Apps on the glasses that may have the position and are open there (`LensSenses`).
    @ObservationIgnored private var watchers: [UUID: @MainActor (Result<CLLocation, HostedRefusal>) -> Void] = [:]

    private func track(_ on: Bool) {
        // At the end of a route an app may still want them.
        let on = on || (tracking && !watchers.isEmpty)
        tracking = on
        if on {
            locator.allowsBackgroundLocationUpdates = true
            locator.pausesLocationUpdatesAutomatically = false
            sharp(true)
            locator.startUpdatingLocation()
        } else {
            locator.stopUpdatingLocation()
            locator.allowsBackgroundLocationUpdates = false
        }
    }

    /// Every position, as good as it gets; or only roughly, for the minutes after arriving.
    private func sharp(_ on: Bool) {
        locator.desiredAccuracy = on ? kCLLocationAccuracyBestForNavigation : kCLLocationAccuracyHundredMeters
        locator.distanceFilter = on ? kCLDistanceFilterNone : 50
    }

    func askLeave() {
        if locator.authorizationStatus == .notDetermined { locator.requestWhenInUseAuthorization() }
    }

    /// Tell `tell` each position until `unwatch`. Lens has leave for the position only "while using the app": iOS lets it begin
    /// only with Lens open, and go on from there with the phone locked. When it cannot begin, `tell` is told why.
    func watch(_ id: UUID, _ tell: @escaping @MainActor (Result<CLLocation, HostedRefusal>) -> Void) {
        watchers[id] = tell
        followWatchers()
    }

    func unwatch(_ id: UUID) {
        watchers[id] = nil
        guard watchers.isEmpty, tracking, state != .driving else { return }
        guard arrival == nil else { return sharp(false) }
        track(false)
        // To stop calls off a single position asked for as well, and someone may be waiting for one.
        if waiting != nil { locator.requestLocation() }
    }

    private func followWatchers() {
        guard !watchers.isEmpty else { return }
        switch locator.authorizationStatus {
        case .authorizedWhenInUse, .authorizedAlways: break
        case .notDetermined: return refuseWatchers("Open Lens on your phone and allow it your location.")
        default: return refuseWatchers("Lens may not use your location. Allow it in the phone's Settings, Privacy & Security, Location Services.")
        }
        guard !tracking else { return sharp(true) }
        guard UIApplication.shared.applicationState != .background else { return refuseWatchers("Open Lens on your phone once, then your position comes.") }
        track(true)
    }

    private func refuseWatchers(_ words: String) {
        for tell in watchers.values { tell(.failure(HostedRefusal(words: words))) }
    }

    private func locate() async -> CLLocation? {
        if locator.authorizationStatus == .notDetermined { locator.requestWhenInUseAuthorization() }
        if let recent = locator.location, recent.timestamp.timeIntervalSinceNow > -20 { return recent }
        return await withCheckedContinuation { continuation in
            waiting = continuation
            locator.requestLocation()
        }
    }

    private func answer(_ location: CLLocation?) {
        waiting?.resume(returning: location)
        waiting = nil
    }

    nonisolated func locationManager(_ manager: CLLocationManager, didUpdateLocations locations: [CLLocation]) {
        guard let last = locations.last else { return }
        Task { @MainActor in
            answer(last)
            if running { Travel.shared.fix(last) }
            update(last)
            for tell in watchers.values { tell(.success(last)) }
            leave(last)
        }
    }

    nonisolated func locationManagerDidChangeAuthorization(_ manager: CLLocationManager) {
        Task { @MainActor in followWatchers() }
    }

    nonisolated func locationManager(_ manager: CLLocationManager, didFailWithError error: Error) {
        Task { @MainActor in answer(nil) }
    }
}
