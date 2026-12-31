import Foundation

/// What the glasses said of their Navigation page.
let mapPages = Notes()

private let start = NavMap.Place(lat: 45.5189, lon: -122.6793)
private func north(_ metres: Double) -> NavMap.Place { .init(lat: start.lat + metres / 111_320, lon: start.lon) }

/// Ten minutes straight on at `speed`, a position every second. What it came to in a minute.
private func rates(_ speed: Double) -> (moves: Double, streets: Double, names: Double, furthest: Double) {
    var follow = IdleMap.Follow(), street = IdleMap.Street(), moves = 0, streets = 0, names = 0, furthest = 0.0
    for second in 0..<600 {
        let here = north(speed * Double(second)), time = Double(second)
        if follow.fix(here, speed: speed, course: 0.4, riding: speed > 6, time: time) { moves += 1 }
        if let next = follow.next { streets += 1; follow.move(to: next) }
        if street.ask(here, heading: follow.heading, time: time) { names += 1 }
        furthest = max(furthest, NavMap.distance(follow.anchor!, here))
    }
    return (Double(moves) / 10, Double(streets) / 10, Double(names) / 10, furthest)
}

private func frame(_ metres: Double, _ roads: [String]) -> NavFrame {
    NavFrame(text: IdleMap.text("Main St"), pose: NavMap.pose(north(metres), heading: 0, anchor: start), roads: roads)
}

/// The map on the Navigation page with no route: when it shows, how often anything is asked or sent, and what of it reaches the glasses.
@MainActor func idleMapTests() async {
    await test("the map with no route: on with this phone alone, off with a relay until it is switched on there") {
        let suite = "lens-map-\(UUID().uuidString)", defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        try expect(IdleMap.on(.phone, in: defaults) && !IdleMap.on(.relay, in: defaults), "as it comes")
        defaults.set(true, forKey: IdleMap.key(.phone))
        try expect(!IdleMap.on(.relay, in: defaults), "a yes for this phone alone sent the position to a relay")
        defaults.set(true, forKey: IdleMap.key(.relay))
        try expect(IdleMap.on(.relay, in: defaults), "switched on")

        let all = IdleMap.stand(asked: true, on: true, allowed: true, route: false, front: true)
        try expect(all == .map, "\(all)")
        try expect(IdleMap.stand(asked: false, on: true, allowed: true, route: false, front: true) == .off, "the page is not in front")
        try expect(IdleMap.stand(asked: true, on: false, allowed: true, route: false, front: true) == .off, "switched off")
        try expect(IdleMap.stand(asked: true, on: true, allowed: false, route: false, front: true) == .off, "no permission")
        try expect(IdleMap.stand(asked: true, on: true, allowed: true, route: false, front: false) == .words(IdleMap.openLens), "Lens is not open")
        try expect(IdleMap.stand(asked: true, on: true, allowed: true, route: true, front: true) == .aside, "a route goes first")
    }

    await test("the map with no route: streets after 150 m on foot and 380 m riding, and names once a minute at most") {
        let foot = rates(1.35), car = rates(13.9), fast = rates(30)
        for (name, rate) in [("on foot", foot), ("50 km/h", car), ("108 km/h", fast)] {
            log("     \(name): in a minute \(rate.moves) moves, \(rate.streets) sets of streets, \(rate.names) names; at most \(Int(rate.furthest)) m from the middle")
        }
        try expect(foot.streets <= 0.7 && foot.moves <= 16, "\(foot)")
        try expect(car.streets <= 2.4 && car.moves <= 30, "\(car)")
        try expect(fast.streets <= 5, "\(fast)")
        // The page shows 437 m to each side, and the lines reach 640 m.
        try expect([foot, car, fast].allSatisfy { $0.furthest <= 240 && $0.names <= 1 }, "\(foot) \(car) \(fast)")
        // Standing still, with the noise of a position: nothing moves.
        var still = IdleMap.Follow()
        var moved: [Int] = []
        for second in 0..<60 {
            let course = Double(second * 40 % 360), here = north(second % 2 == 0 ? 0 : 3)
            if still.fix(here, speed: 0.3, course: course, riding: false, time: Double(second)) { moved.append(second) }
        }
        try expect(moved == [0] && still.heading == nil, "\(moved)")
        // Which way they went is shown for half a minute after they stop, and then north is up.
        _ = still.fix(north(20), speed: 1.4, course: 92, riding: false, time: 70)
        try expect(still.heading(at: 100) == 90 && still.heading(at: 101) == nil, "an old heading")
        try expect(NavMap.pose(start, heading: nil, anchor: start) == "80800000", "no heading")
    }

    await test("the map with no route: a street's name goes when the wearer turns a corner") {
        var street = IdleMap.Street()
        try expect(street.shown(start, heading: 0) == "" && street.ask(start, heading: 0, time: 0), "not asked")
        street.found("Main St")
        try expect(street.shown(north(200), heading: 20) == "Main St" && street.shown(north(20), heading: 90) == "Main St", "kept")
        try expect(street.shown(north(60), heading: 90) == "" && street.shown(north(1200), heading: 0) == "", "round the corner, or far on")
        try expect(!street.ask(north(500), heading: 0, time: 59) && !street.ask(north(50), heading: 0, time: 90) && street.ask(north(70), heading: 0, time: 90), "how often")
        let long = IdleMap.text(String(repeating: "Straße ", count: 60))
        try expect(long.utf8.count <= 240 && long.hasSuffix("\u{1f}map") && IdleMap.isMap(NavFrame(text: long)), long)
        try expect(!IdleMap.isMap(NavFrame(text: NavMap.offRoute("map", destination: "map"))) && !IdleMap.isMap(.off), "a route is no such map")
    }

    await test("on foot or in a car: twenty km/h for ten seconds is a car, a red light is no walk, and what is set by hand stays") {
        var rule = TravelRule(.walking)
        func go(_ kmh: Double, from: Int, to: Int) -> Int? { (from...to).first { rule.fix(speed: kmh / 3.6, time: Double($0)) } }
        try expect(go(19, from: 0, to: 60) == nil && go(30, from: 61, to: 69) == nil && go(10, from: 70, to: 70) == nil, "too slow, or too short")
        try expect(go(30, from: 71, to: 90) == 81 && rule.mode == .driving, "\(rule.mode)")
        try expect(!rule.fix(speed: -1, time: 91) && go(0, from: 92, to: 300) == nil && go(40, from: 301, to: 310) == nil, "the lights")
        try expect(go(4, from: 311, to: 700) == 611 && rule.mode == .walking, "on foot again after five minutes")
        // Set by hand in a queue: it is a drive for as long as it takes.
        rule.set(.driving, byHand: true)
        try expect(go(0, from: 701, to: 2000) == nil, "a long queue")
        // On foot by hand while going fast, on a bus: it stays until they have been slower.
        _ = go(50, from: 2001, to: 2002)
        rule.set(.walking, byHand: true)
        try expect(go(50, from: 2003, to: 2100) == nil && go(5, from: 2101, to: 2102) == nil && go(50, from: 2103, to: 2120) == 2113, "held")
        // Readings far apart do not make ten seconds.
        rule.set(.walking, byHand: false)
        try expect(![2200, 2230, 2260].contains { rule.fix(speed: 20, time: $0) }, "too few readings")
    }

    await test("arrived: said for twenty seconds, then the glasses have their dashboard back; over after three minutes or once gone on") {
        let there = NavMap.Place(lat: 47.6, lon: -122.3), time = Date(timeIntervalSince1970: 1_000_000)
        let arrival = Arrival(at: there, time: time)
        func now(_ seconds: Double, north: Double = 0) -> Arrival.Now {
            arrival.now(time.addingTimeInterval(seconds), here: .init(lat: there.lat + north / 111_320, lon: there.lon))
        }
        try expect(now(0) == .saying && now(19) == .saying && now(20) == .quiet && now(179, north: 100) == .quiet, "said, then quiet")
        try expect(now(180) == .over && now(5, north: 200) == .over && arrival.now(time.addingTimeInterval(180)) == .over, "over")
    }

    await test("a route has ended: 30 m on foot, 60 m in a car, or a minute's stand within 150 m of its end") {
        let start = Date(timeIntervalSince1970: 1_000_000)
        var arriving = Arriving()
        func fix(_ remaining: Double, _ speed: Double, _ second: Double, _ mode: TravelMode = .driving, off: Double? = nil) -> Bool {
            arriving.fix(remaining: remaining, off: off ?? remaining, speed: speed, mode: mode, at: start.addingTimeInterval(second))
        }
        try expect(!fix(30, 1.4, 0, .walking) && fix(29, 1.4, 1, .walking) && !fix(100, 0, 2, .walking) && !fix(100, 0, 90, .walking), "on foot")
        try expect(!fix(60, 8, 100) && fix(59, 8, 101), "in a car")
        // Parked across the street, with a reading or two that says nothing.
        try expect(!fix(140, 0.3, 200) && !fix(140, -1, 230) && !fix(140, 0, 259) && fix(140, 0, 260), "parked")
        // A light on the way there, and one too far from it.
        try expect(!fix(140, 0, 300, off: 160) && !fix(140, 0, 390, off: 160), "too far")
        try expect(!fix(140, 0, 400) && !fix(130, 6, 440) && !fix(120, 0, 445) && !fix(120, 0, 500) && fix(120, 0, 505), "drove on")
        try expect(!fix(.infinity, 0, 600, off: 80 + 100) && !fix(.infinity, 0, 610, off: 80) && fix(.infinity, 0, 670, off: 80), "beside the route")
    }

    await test("a turn is near fifteen seconds before it, and stays near until it is made") {
        var turn = TurnNear()
        try expect(!turn.near(900, in: 400, speed: 25, mode: .driving) && turn.near(900, in: 370, speed: 25, mode: .driving), "at speed")
        try expect(turn.near(900, in: 360, speed: 2, mode: .driving), "slower now")
        try expect(!turn.near(1500, in: 500, speed: 14, mode: .driving), "the next one")
        try expect(!turn.near(80, in: 60, speed: 1.4, mode: .walking) && turn.near(80, in: 39, speed: 1.4, mode: .walking), "on foot")
        try expect(turn.near(2000, in: 140, speed: -1, mode: .driving), "with no speed")
    }

    await test("the speed: whole numbers in the region's unit, 0 when standing, and nothing old or doubtful") {
        var ground = GroundSpeed()
        try expect(ground.words(at: 0, metric: true) == "-- km/h", "none yet")
        try expect(!ground.take(speed: -1, accuracy: -1, time: 1) && !ground.take(speed: 20, accuracy: 6, time: 1) && !ground.take(speed: 20, accuracy: -1, time: 1), "bad readings")
        try expect(ground.take(speed: 18.8, accuracy: 0.6, time: 2), "a good one")
        try expect(ground.words(at: 2, metric: true) == "68 km/h" && ground.words(at: 6.9, metric: false) == "42 mph", ground.words(at: 6.9, metric: false))
        try expect(ground.words(at: 7, metric: false) == "-- mph", "an old number")
        _ = ground.take(speed: 0.8, accuracy: 0.6, time: 8)
        try expect(ground.words(at: 8, metric: true) == "0 km/h", ground.words(at: 8, metric: true))
        try expect(SpeedUnit.region.metric(in: Locale(identifier: "de_DE")) && !SpeedUnit.region.metric(in: Locale(identifier: "en_US")) && !SpeedUnit.region.metric(in: Locale(identifier: "en_GB")), "the regions")
        try expect(SpeedUnit.kmh.metric(in: Locale(identifier: "en_US")) && !SpeedUnit.mph.metric(in: Locale(identifier: "de_DE")), "chosen")
        // A minute's drive with the speed wavering by less than one: how often there is something to send.
        var sent = 0, was = ""
        for second in 0..<60 {
            _ = ground.take(speed: 13.4 + 0.2 * sin(Double(second)), accuracy: 0.5, time: Double(100 + second))
            let words = ground.words(at: Double(100 + second), metric: false)
            if words != was { (sent, was) = (sent + 1, words) }
        }
        try expect(sent < 30, "\(sent) in a minute")
    }

    await test("the map with no route: the glasses ask for it, show it, get streets once, and say when it is left") {
        func bytes() async -> Int { await responder.written.reduce(0) { $0 + $1.count } }
        let before = mapPages.lines.count
        await wearer("map")
        for _ in 0..<150 where mapPages.lines.count == before { try await Task.sleep(for: .milliseconds(20)) }
        try expect(mapPages.lines.last == "open", "\(mapPages.lines)")
        try await shows("the page as it was") { $0[0].hasPrefix("Nav ") && $0[0].contains("map=none") }

        // A full town: 60 streets of six points.
        var town: [String] = []
        for street in 0..<60 {
            let points: [[Int]] = (0..<6).map { (point: Int) -> [Int] in [street * 20 - 600, point * 200 - 500 + street % 7] }
            if let road = NavMap.road(kind: 3, metres: points, centre: start, anchor: start) { town.append(road) }
        }
        try expect(town.count == 60, "\(town.count)")
        var had = await bytes()
        bridge.post(.nav(frame(0, town)))
        try await shows("the map") { $0[0].contains("map=there roads=60 route=0 pose=Some(((128, 128), 127, 0)) words=None") && !$0[0].contains("Driving") }
        let streets = await bytes() - had
        had = await bytes()
        bridge.post(.nav(frame(10, town)))
        try await shows("moved on") { $0[0].contains("pose=Some(((128, 130), 127, 0))") }
        let move = await bytes() - had
        try expect(move < 200, "\(move) bytes for a move: the streets went again")
        for (name, speed) in [("on foot", 1.35), ("50 km/h", 13.9), ("108 km/h", 30)] {
            let rate = rates(speed)
            log("     \(name): \(Int(rate.moves * Double(move) + rate.streets * Double(streets))) bytes a minute to the glasses (\(streets) for 60 streets, \(move) for a move)")
        }

        // Lens is put away and opened again: the streets are still there and are not sent again.
        had = await bytes()
        bridge.post(.nav(NavFrame(text: IdleMap.text(IdleMap.openLens))))
        try await shows("why there is none") { $0[0].contains("pose=None") && $0[0].contains("words=Some(\"\(IdleMap.openLens)\")") }
        bridge.post(.nav(frame(20, town)))
        try await shows("back") { $0[0].contains("map=there roads=60") && $0[0].contains("(128, 132)") }
        try await expect(bytes() - had < 700, "\(await bytes() - had) bytes")

        // A row of the menu there changes how they travel, and the speed goes with the words alone.
        var walking = frame(20, town)
        walking.text = IdleMap.text("Main St", travel: "w")
        bridge.post(.nav(walking))
        try await shows("on foot") { $0[0].contains("travel=w ") }
        await wearer("travel")
        for _ in 0..<150 where mapPages.lines.last != "press" { try await Task.sleep(for: .milliseconds(20)) }
        try expect(mapPages.lines.last == "press", "\(mapPages.lines)")
        had = await bytes()
        var riding = frame(20, town)
        riding.text = IdleMap.text("Main St", travel: "d42 mph")
        bridge.post(.nav(riding))
        try await shows("the speed") { $0[0].contains("travel=d42 mph") }
        log("     a new speed is \(await bytes() - had) bytes with no route")

        // A route takes over with all of its own, and after it nothing is left.
        let text = NavMap.text(toTurn: 204, instruction: "Turn left", remaining: 900, seconds: 60, arrival: "10:53 PM", then: "", destination: "Library", imperial: true, travel: "d42 mph")
        bridge.post(.nav(NavFrame(text: text, pose: "8090007f", route: "808080908890", roads: ["180809080"])))
        try await shows("the route") { $0[0].contains("Driving roads=1 route=3") }
        bridge.post(.nav(frame(30, town)))
        try await shows("the map after it") { $0[0].contains("map=there roads=60 route=0") && !$0[0].contains("Driving") }
        await wearer("home")
        for _ in 0..<150 where mapPages.lines.last != "left" { try await Task.sleep(for: .milliseconds(20)) }
        try expect(mapPages.lines.last == "left", "\(mapPages.lines)")
        try await shows("no route on the dashboard") { $0[0].hasPrefix("Dashboard") && !$0[0].contains("Driving") }
        bridge.post(.nav(.off))
    }
}
