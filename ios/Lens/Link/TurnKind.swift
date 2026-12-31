import Foundation

/// Which arrow the glasses draw for a turn (`turns.rs`). Apple gives a step its instruction in words and its line on the map, and
/// nothing that says which kind of turn it is. So the words decide, where they are English, and the angle of the route at the turn says
/// how sharp it is. In another language the angle is all there is.
enum TurnKind {
    /// Degrees from straight on, up to which it is no turn; a slight one; a turn; a sharp one. Beyond, it is the way back.
    static let straight = 20.0, slight = 50.0, turn = 125.0, sharp = 165.0

    /// `angle`: how far the route turns there, degrees to the right, -180 to 180; nil when it is not known.
    static func code(_ instruction: String, angle: Double?) -> String {
        let words = instruction.lowercased()
        // What is after "onto" or "toward" is a name: "Turn left onto Exit Road".
        let act = [" onto ", " on to ", " toward", " towards ", " for "].compactMap { words.range(of: $0)?.lowerBound }.min().map { String(words[..<$0]) } ?? words
        func says(_ any: String...) -> Bool { any.contains { act.contains($0) } }
        let side = says("left") ? "l" : says("right") ? "r" : nil
        let bends = angle.map { $0 < 0 ? "l" : "r" }

        if says("roundabout", "rotary", "traffic circle") {
            let out = angle.map { Int(($0 / 45).rounded() + 8) % 8 }
            return "o\(exit(act) ?? 0)\(out ?? 0)"
        }
        if says("u-turn", "u turn") { return "u" + (side ?? "l") }
        if says("destination", "arrive") { return "a" }
        if says("merge") { return "m" + (side ?? bends ?? "l") }
        if says("exit", "ramp") { return "x" + (side ?? bends ?? "r") }
        if says("keep", "fork") { if let side { return "k" + side } }
        if let side {
            if says("slight", "bear", "veer") { return "b" + side }
            if says("sharp") { return "h" + side }
            // How sharp by the map, when the map turns the same way as the words.
            guard let angle, side == bends else { return "t" + side }
            return (abs(angle) <= slight - 10 ? "b" : abs(angle) > turn ? "h" : "t") + side
        }
        if says("continue", "straight", "proceed", "start", "head ") { return "s" }
        guard let angle, let bends, abs(angle) > straight else { return "s" }
        return (abs(angle) <= slight ? "b" : abs(angle) <= turn ? "t" : abs(angle) <= sharp ? "h" : "u") + bends
    }

    /// The number of the exit from a roundabout: "take the third exit", "take exit 3", "take the 3rd exit".
    static func exit(_ words: String) -> Int? {
        let names = ["first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth"]
        let parts = words.split { !$0.isLetter && !$0.isNumber }.map(String.init)
        for (at, part) in parts.enumerated() where part == "exit" {
            let beside = [at > 0 ? parts[at - 1] : "", at + 1 < parts.count ? parts[at + 1] : ""]
            for word in beside {
                if let name = names.firstIndex(of: word) { return name + 1 }
                if let number = Int(word.prefix { $0.isNumber }), (1...9).contains(number) { return number }
            }
        }
        return nil
    }

    /// The place `metres` along the route.
    static func place(_ path: [NavMap.Place], _ along: [Double], at metres: Double) -> NavMap.Place? {
        guard path.count == along.count, path.count >= 2, let last = along.last else { return nil }
        let wanted = min(max(0, metres), last)
        var low = 1, high = along.count - 1
        while low < high {
            let middle = (low + high) / 2
            if along[middle] < wanted { low = middle + 1 } else { high = middle }
        }
        let a = path[low - 1], b = path[low], span = along[low] - along[low - 1]
        let t = span > 0 ? (wanted - along[low - 1]) / span : 0
        return .init(lat: a.lat + (b.lat - a.lat) * t, lon: a.lon + (b.lon - a.lon) * t)
    }

    /// Degrees to the right from one bearing to another, -180 to 180.
    static func between(_ from: Double, _ to: Double) -> Double {
        let turned = (to - from).truncatingRemainder(dividingBy: 360)
        return turned > 180 ? turned - 360 : turned <= -180 ? turned + 360 : turned
    }

    /// How far the route turns at the place `at` along it: the way into it against the way out, each over `reach` metres and not of the
    /// corner itself, which the map rounds off. A roundabout is wider, and needs more. Nil at an end of the route.
    static func angle(_ path: [NavMap.Place], _ along: [Double], at: Double, wide: Bool = false) -> Double? {
        let near = wide ? 35.0 : 8.0, reach = wide ? 75.0 : 30.0
        guard let last = along.last, at - near > 5, at + near < last - 5,
              let a = place(path, along, at: at - reach), let b = place(path, along, at: at - near),
              let c = place(path, along, at: at + near), let d = place(path, along, at: at + reach) else { return nil }
        return between(NavMap.bearing(a, b), NavMap.bearing(c, d))
    }
}
