import Foundation

private let start = NavMap.Place(lat: 45.5189, lon: -122.6793)

/// A route drawn with steps of so many metres on a bearing, and the distance along it.
private func drawn(_ legs: [(metres: Double, bearing: Double)]) -> (path: [NavMap.Place], along: [Double]) {
    var path = [start], along = [0.0]
    for leg in legs {
        let radians = leg.bearing * .pi / 180, last = path[path.count - 1]
        path.append(.init(lat: last.lat + leg.metres * cos(radians) / 111_320,
                          lon: last.lon + leg.metres * sin(radians) / (111_320 * cos(last.lat * .pi / 180))))
        along.append(along[along.count - 1] + leg.metres)
    }
    return (path, along)
}

/// Until the phone listens.
@MainActor private func hears() async throws {
    for _ in 0..<150 {
        if await microphone.listening { return }
        try await Task.sleep(for: .milliseconds(20))
    }
    throw Failed(message: "the phone is not listening")
}

/// Turns, bends, icons and places on the glasses' Navigation page.
@MainActor func navMoreTests() async {
    await test("turn arrows: the words say which, the map says how sharp, and in another language the map says all") {
        let cases: [(String, Double?, String)] = [
            ("Turn left onto Main St", -88, "tl"), ("Turn left onto Main St", nil, "tl"), ("Turn right", 30, "br"), ("Turn left", -140, "hl"),
            // The map and the words disagree: the words are what the driver hears.
            ("Turn left", 60, "tl"), ("Slight right onto Oak Ave", 80, "br"), ("Make a sharp left", -90, "hl"), ("Bear left", nil, "bl"),
            ("Make a U-turn", 179, "ul"), ("Keep left at the fork", 5, "kl"), ("Keep right to stay on I-5", nil, "kr"),
            ("Take exit 12B on the right", nil, "xr"), ("Take the ramp onto US-26 West", 25, "xr"), ("Take exit 3 toward Salem", -12, "xl"),
            ("Merge onto I-5 North", -9, "ml"), ("Merge right onto OR-217", nil, "mr"),
            ("At the roundabout, take the third exit onto Elm St", -90, "o36"), ("At the roundabout, take the 1st exit", 88, "o12"),
            ("Take exit 2 at the roundabout", 0, "o20"), ("Enter the roundabout", nil, "o00"),
            ("Arrive at your destination on the left", nil, "a"), ("The destination is on your right", nil, "a"),
            ("Continue on Main St", 40, "s"), ("Start on Main St", nil, "s"), ("Turn left onto Exit Road", -90, "tl"), ("Turn right onto Left Bank Way", 90, "tr"),
            ("Links abbiegen auf Hauptstraße", -85, "tl"), ("Weiter", 10, "s"), ("Leicht rechts", 35, "br"), ("Wenden", 175, "ur"), ("", nil, "s"),
        ]
        for (words, angle, wanted) in cases {
            let got = TurnKind.code(words, angle: angle)
            try expect(got == wanted, "\"\(words)\" at \(angle.map { "\($0)" } ?? "no angle"): \(got), not \(wanted)")
        }
        // A corner of three short pieces, as the map rounds it off; near an end there is no telling.
        let corner = drawn([(200, 0), (4, 30), (4, 60), (200, 90)])
        let angle = TurnKind.angle(corner.path, corner.along, at: 204)
        try expect(angle.map { abs($0 - 90) < 6 } == true, "\(String(describing: angle))")
        try expect(TurnKind.angle(corner.path, corner.along, at: 405) == nil && TurnKind.angle([], [], at: 0) == nil, "at the end")
        // Straight over a roundabout, whose ring goes off to the right first.
        let ring = drawn([(150, 0), (12, 60), (12, 20), (12, 340), (12, 300), (150, 0)])
        let over = TurnKind.angle(ring.path, ring.along, at: 174, wide: true)
        try expect(over.map { abs($0) < 22 } == true, "\(String(describing: over))")

        // The most of everything still fits what the glasses keep.
        let long = String(repeating: "Straße ", count: 40)
        for (walking, travel) in [(nil, "d199 km/h"), (359.0, "w")] as [(Double?, String)] {
            let text = NavMap.text(toTurn: 1_234_567, instruction: long, remaining: 9_999_999, seconds: 999_999, arrival: "10:53 PM", then: long, destination: long,
                                   imperial: true, walking: walking, travel: travel, soon: true, exact: "o37")
            try expect(text.utf8.count <= 240 && text.hasSuffix("\u{1f}\(travel)\u{1f}1\u{1f}o37") && text.components(separatedBy: "\u{1f}").count == 10, "\(text.utf8.count): \(text)")
        }
    }

    await test("bends: which way, how sharp and how far, not where there is a turn to take, and coming closer in steps") {
        // A bend of 90 degrees right in 110 m, a hairpin left in 40, and a corner of 90 where a street is to be taken.
        var legs: [(metres: Double, bearing: Double)] = [(500, 0)]
        for part in 1...11 { legs.append((10, Double(part) * 90 / 11)) }
        legs.append((400, 90))
        for part in 1...4 { legs.append((10, 90 - Double(part) * 45)) }
        legs += [(600, 270), (600, 0), (3000, 3)]
        let road = drawn(legs)
        let turn = 500.0 + 110 + 400 + 40 + 600
        let bends = BendFinder.find(road.path, road.along, turns: [turn])
        try expect(bends.map(\.sharp) == [2, 3] && bends.map { $0.turns > 0 } == [true, false], "\(bends)")
        try expect(abs(bends[0].start - 500) < 25 && abs(bends[1].start - 1010) < 25, "\(bends)")
        try expect(BendFinder.find(road.path, road.along, turns: []).count == 3, "with no turn there the corner is a bend")
        // A wide curve of a motorway, a wavering line and next to nothing.
        try expect(BendFinder.find(drawn((0..<60).map { (20, Double($0) * 1.5) }).path, (0...60).map { Double($0) * 20 }, turns: []).isEmpty, "a motorway")
        let wavers = drawn((0..<60).map { (30, $0 % 2 == 0 ? 2 : -2) })
        try expect(BendFinder.find(wavers.path, wavers.along, turns: []).isEmpty && BendFinder.find([], [], turns: []).isEmpty, "nothing")

        func says(_ at: Double, _ imperial: Bool = true) -> String { BendFinder.text(bends, at: at, imperial: imperial).replacingOccurrences(of: "\u{1f}", with: "/") }
        try expect(says(bends[0].start - 91) == "r2 300 ft/l3 2000 ft", says(bends[0].start - 91))
        try expect(says(bends[0].start - 91, false).hasPrefix("r2 100 m/l3 "), says(bends[0].start - 91, false))
        try expect(says(bends[0].start + 20).hasPrefix("r2 now/l3 "), says(bends[0].start + 20))
        try expect(says(bends[0].end + 1).hasPrefix("l3 ") && says(bends[1].end + 1).isEmpty, "gone by")
        // On the way through both at 50 km/h: how often there is something to send.
        var sent = 0, was = "", place = 0.0
        while place < 1100 {
            let words = says(place)
            if words != was { (sent, was) = (sent + 1, words) }
            place += 13.9
        }
        try expect(sent < 40, "\(sent)")
        log("     the bends went \(sent) times in 80 seconds")
    }

    await test("the speed without a map: the bends and the words go to the glasses, the streets do not, and a press ends the route") {
        let words = { (speed: Int) in
            NavMap.text(toTurn: 204, instruction: "Turn left onto Main St", remaining: 4383, seconds: 472, arrival: "10:53 PM", then: "", destination: "Library",
                        imperial: true, travel: "d\(speed) mph", exact: "tl")
        }
        await wearer("map")
        bridge.post(.nav(NavFrame(text: words(41), pose: "8090007f", route: "808080908890", roads: ["180809080"])))
        try await shows("the route on the map") { $0[0].contains("map=there roads=1 route=3") }
        await wearer("speed")
        for _ in 0..<150 where mapPages.lines.last != "open look 2" { try await Task.sleep(for: .milliseconds(20)) }
        try expect(mapPages.lines.last == "open look 2", "\(mapPages.lines.suffix(4))")
        let had = await responder.written.reduce(0) { $0 + $1.count }
        bridge.post(.nav(NavFrame(text: words(42), pose: "80a0007f", route: "80808090", roads: ["180809080", "180809080"], bends: "r3 300 ft\u{1f}l1 1000 ft")))
        try await shows("the bends") { $0[0].contains("travel=d42 mph ahead=r3 300 ft/l1 1000 ft") && $0[0].contains("roads=1 route=3") }
        log("     with the bends: \(await responder.written.reduce(0) { $0 + $1.count } - had) bytes")
        await wearer("end")
        for _ in 0..<150 where mapPages.lines.last != "end look 2" && mapPages.lines.last != "end" { try await Task.sleep(for: .milliseconds(20)) }
        try expect(mapPages.lines.contains("end"), "\(mapPages.lines.suffix(4))")
        bridge.post(.nav(.off))
        await wearer("home")
    }

    await test("a place by voice: said on the glasses, found, listed with how far, and picked there") {
        for (said, wanted) in [("Find me the nearest petrol station.", "petrol station"), ("Coffee near me", "Coffee"), ("Take me to The Home Depot, please", "Home Depot"),
                               ("Union Station", "Union Station"), ("a", "a"), (" ... ", ""), ("Where's the closest hospital?", "hospital")] {
            try expect(NearText.wanted(said) == wanted, "\(said): \(NearText.wanted(said))")
        }
        let long = NearText.list(String(repeating: "Straße ", count: 30), (0..<9).map { (String(repeating: "Große ", count: 20), 1_500_000 + Double($0)) }, imperial: true)
        try expect(long.utf8.count <= 240 && long.components(separatedBy: "\u{1f}").count == 7, "\(long.utf8.count)")

        await wearer("map")
        await microphone.setSaid("Find a gas station.")
        await wearer("find")
        try await shows("listening") { $0[0].contains("near=Listening/") }
        try await hears()
        await microphone.pause()
        try await shows("the list") { $0[0].contains("near=Idle/gas station/0.4 mi Shell/1.2 mi Chevron Broadway and") }
        await wearer("down")
        await wearer("press")
        for _ in 0..<150 where mapPages.lines.last != "go" { try await Task.sleep(for: .milliseconds(20)) }
        // (Place 1, the second: the look is left out for 0 and 1.)
        try expect(mapPages.lines.contains("go"), "\(mapPages.lines.suffix(4))")

        // Nothing said; and called off while it listens to the end.
        await microphone.setSaid("")
        await wearer("find")
        try await shows("listening") { $0[0].contains("near=Listening/") }
        try await hears()
        await wearer("press")
        try await shows("nothing heard") { $0[0].contains("near=Idle/\(NearText.unheard)") }
        await wearer("press")
        await wearer("home")
    }

    await test("signs on the map: a few, the nearest, no bus stops, and no petrol on foot") {
        for (name, yes) in [("Portland Union Station", true), ("Hauptbahnhof", true), ("Gare de Lyon", true), ("SW 5th & Oak", false), ("Main Bus Station", true), ("Station Rd Bus Stop", false), ("Gareth Ave", false)] {
            try expect(MapMarks.station(name) == yes, name)
        }
        let line = drawn((0..<40).map { _ in (50, 90) }).path
        let fuel = line.map { MapMarks.Mark(kind: .fuel, place: $0) }, trains = line.map { MapMarks.Mark(kind: .station, place: $0) }
        let all = MapMarks.pick((fuel + trains).reversed(), near: start, riding: true)
        try expect(all.count == 6 && all[0].place == start && all.filter { $0.kind == .fuel }.map(\.place) == [line[0], line[2], line[4]], "\(all)")
        try expect(MapMarks.pick(fuel + trains, near: start, riding: false).allSatisfy { $0.kind == .station }, "on foot")
        // Those off the map are left out.
        let text = MapMarks.text([.init(kind: .hospital, place: line[2]), .init(kind: .fuel, place: line[30])], anchor: start)
        try expect(text == "h9480", text)

        /// The fields sent since `start`, and the bytes of it all.
        func went(since start: Int) async -> (fields: [String], bytes: Int) {
            let sent = await responder.written.dropFirst(start)
            let fields = sent.flatMap { String(decoding: $0, as: UTF8.self).matches(of: /"field":"(\w+)"/).map { String($0.output.1) } }
            return (fields, sent.reduce(0) { $0 + $1.count })
        }
        await wearer("map")
        var frame = NavFrame(text: IdleMap.text("Main St", travel: "w"), pose: "80800000", roads: ["180809080"])
        frame.marks = text
        bridge.post(.nav(frame))
        try await shows("the sign") { $0[0].contains("map=there") && $0[0].contains("marks=h9480") }
        // The dashboard left just before asks for all of its own again: that is not the signs'.
        try await quiet()
        for marks in ["", "h9480f8080k7070t6060e5050", text] {
            let start = await responder.written.count
            frame.marks = marks
            bridge.post(.nav(frame))
            try await shows("the signs") { $0[0].contains("map=there") && $0[0].hasSuffix("marks=\(marks)") || $0[0].contains("marks=\(marks) ") }
            try await quiet()
            let went = await went(since: start)
            // Forty bytes are what any field costs: its name and the frame around it.
            try expect(went.fields == ["navMarks"] && went.bytes <= marks.utf8.count + 50, "\(marks): \(went)")
            if marks == text { log("     a change of signs is \(went.bytes) bytes") }
        }
        bridge.post(.nav(.off))
        await wearer("home")
    }
}
