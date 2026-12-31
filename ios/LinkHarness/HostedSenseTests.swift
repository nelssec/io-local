import Foundation

/// Stands in for the phone and the glasses' microphone: gives what a test says, and counts what is left running.
@MainActor private final class World {
    var allowed: Set<HostedSense> = Set(HostedSense.allCases)
    var places: [Int: HostedSources.Tell<HostedFix>] = [:]
    var headings: [Int: HostedSources.Tell<HostedHeading>] = [:]
    var ear: (@MainActor @Sendable (HostedHeard) -> Void)?
    var refusal: HostedRefusal?
    /// As one that hangs: it does not answer to being finished.
    var deaf = false
    var begun = 0, finished = 0, cancelled = 0
    private var count = 0

    private func next() -> Int {
        count += 1
        begun += 1
        return count
    }

    /// Nothing is asked of the phone or the glasses.
    var still: Bool { places.isEmpty && headings.isEmpty && ear == nil }

    var sources: HostedSources {
        HostedSources(
            allowed: { self.allowed.contains($0) },
            location: { tell in
                let id = self.next()
                self.places[id] = tell
                return { self.places[id] = nil }
            },
            heading: { tell in
                let id = self.next()
                self.headings[id] = tell
                return { self.headings[id] = nil }
            },
            listen: { told in
                if let refusal = self.refusal { throw refusal }
                self.begun += 1
                self.ear = told
                return .init(finish: {
                    self.finished += 1
                    if !self.deaf { self.say(.closed) }
                }, cancel: {
                    self.cancelled += 1
                    self.ear = nil
                })
            })
    }

    func at(_ latitude: Double, _ longitude: Double = 13.40495, age: Double = 0, speed: Double? = 1.5) {
        for tell in places.values { tell(.success(.init(latitude: latitude, longitude: longitude, accuracy: 5, speed: speed, course: 90, at: Date().addingTimeInterval(-age)))) }
    }
    func face(_ degrees: Double) { for tell in headings.values { tell(.success(.init(degrees: degrees, calibrated: true, trueNorth: true))) } }
    func say(_ heard: HostedHeard) {
        let ear = ear
        switch heard {
        case .done, .failed: self.ear = nil
        default: break
        }
        ear?(heard)
    }
}

private let asksAll = ",\"permissions\":[\"iolocal.location\",\"iolocal.heading\",\"iolocal.listen\"]"

/// What an app printed; and nothing of it may be in the log.
private extension Said {
    var printed: [String] { all.compactMap { if case .console(let words) = $0 { words } else { nil } } }
}

@MainActor private func begin(_ script: String, _ world: World, on: Set<HostedSense> = Set(HostedSense.allCases), onGlasses: Bool = true) throws -> (HostedSandbox, Said) {
    try begin(script, asksAll, world, on: on, onGlasses: onGlasses)
}

@MainActor private func begin(_ script: String, _ more: String, _ world: World, on: Set<HostedSense> = Set(HostedSense.allCases), onGlasses: Bool = true) throws -> (HostedSandbox, Said) {
    let said = Said()
    let sandbox = HostedSandbox(try ZipMaker.app(script, more), grants: .init(senses: on, sources: world.sources), wires: .fake) { said.note($0) }
    said.sandbox = sandbox
    sandbox.start(onGlasses: onGlasses)
    return (sandbox, said)
}

private let tries = """
const attempt = (name, work) => { try { work(); console.log(name + ': ok'); } catch (e) { console.log(name + ': ' + e.message); } };
"""

@MainActor private func senserTests() async {
    await test("hosted senses: without the switch each says so in words, also after it was on; without the manifest nothing can be had") {
        let script = tries + """
        attempt('on location', () => iolocal.on('location', () => console.log('GOT')));
        attempt('on heading', () => iolocal.on('heading', () => console.log('GOT')));
        attempt('listen', () => iolocal.listen.start());
        iolocal.location.get().catch((e) => { console.log('get: ' + e.message); });
        iolocal.heading.get().catch((e) => { console.log('get: ' + e.message); }).then(() => console.log('done'));
        """
        let world = World()
        let (_, off) = try begin(script, world, on: [])
        try await until("refused") { off.logs.contains { $0.hasSuffix("done") } }
        for words in ["on location: Location is off for this app. Switch it on in Lens.", "on heading: Heading is off for this app. Switch it on in Lens.",
                      "listen: Listening is off for this app. Switch it on in Lens.", "get: Location is off for this app. Switch it on in Lens.", "get: Heading is off for this app. Switch it on in Lens."] {
            try expect(off.logs.contains { $0.hasSuffix(": " + words) }, "\(words) is not in \(off.logs)")
        }
        // Switched on, whatever the manifest says: only what it names is there.
        let (_, unasked) = try begin(script, "", world)
        try await until("refused") { unasked.printed.contains("done") }
        try expect(unasked.printed.contains("on location: The manifest of this app does not ask for iolocal.location."), "\(unasked.printed)")
        try expect(unasked.printed.contains("listen: The manifest of this app does not ask for iolocal.listen."), "\(unasked.printed)")
        try expect(world.begun == 0, "something was started")
        // The switch of this very moment counts, not the one it started with.
        world.allowed = []
        let (_, late) = try begin(script, world)
        try await until("refused") { late.printed.contains("done") }
        try expect(late.printed.contains("on location: Location is off for this app. Switch it on in Lens.") && world.begun == 0, "\(late.printed)")
    }

    await test("hosted senses: positions come once a second at most, none that is old, and none after the switch goes off") {
        let world = World()
        let (_, said) = try begin("iolocal.on('location', (p) => console.log(p.problem || p.latitude + ' ' + p.speed + ' ' + (p.time instanceof Date) + ' ' + p.coarse)); console.log('up');", world)
        try await until("up") { said.printed.contains("up") && !world.places.isEmpty }
        world.at(1, age: 60)
        try await Task.sleep(for: .milliseconds(200))
        try expect(said.printed == ["up"], "an old one was given: \(said.printed)")
        let began = Date()
        for step in 1...24 {
            world.at(52 + Double(step) / 100)
            try await Task.sleep(for: .milliseconds(100))
        }
        let got = said.printed.dropFirst(), most = Int(Date().timeIntervalSince(began)) + 1
        try expect(got.count >= 2 && got.count <= most && got.first == "52.01 1.5 true false", "\(got)")
        // One is waiting for its turn as the switch goes off.
        world.at(60)
        world.allowed.remove(.location)
        try await until("told so") { said.printed.last == "Location is off for this app. Switch it on in Lens." }
        try expect(world.still && !said.printed.contains { $0.hasPrefix("60") }, "\(said.printed)")
    }

    await test("hosted senses: headings come five a second at most, and a source's trouble is told once, in words") {
        let world = World()
        let (_, said) = try begin("iolocal.on('heading', (h) => console.log(h.problem || h.degrees + ' ' + h.calibrated)); console.log('up');", world)
        try await until("up") { said.printed.contains("up") && !world.headings.isEmpty }
        for step in 0..<50 {
            world.face(-90 + Double(step))
            try await Task.sleep(for: .milliseconds(20))
        }
        let got = said.printed.dropFirst()
        try expect(got.first == "270 true" && (3...9).contains(got.count), "\(got.count): \(got)")
        for _ in 0..<3 { for tell in world.headings.values { tell(.failure(.init(words: "No compass."))) } }
        try await until("told") { said.printed.contains("No compass.") }
        try await Task.sleep(for: .milliseconds(300))
        try expect(said.printed.count { $0 == "No compass." } == 1, "\(said.printed)")
    }

    await test("hosted senses: a coarse position is on a grid of about a kilometre and brings no speed; one asked for once stops by itself") {
        let world = World()
        let script = "iolocal.location.get().then((p) => console.log([p.latitude, p.longitude, p.accuracy, p.speed, p.course, p.coarse].join('|')));"
        let (_, said) = try begin(script, ",\"permissions\":[\"\(HostedSense.coarse)\"]", world)
        try await until("asked") { !world.places.isEmpty }
        world.at(52.52437, 13.41053)
        try await until("given") { !said.printed.isEmpty }
        let parts = said.printed[0].split(separator: "|", omittingEmptySubsequences: false).map(String.init)
        try expect(abs((Double(parts[0]) ?? 0) - 52.52) < 1e-9 && parts[2...] == ["1000", "", "", "true"] && world.still, "\(parts)")
        // Two places a few steps apart are the same place; one two kilometres off is not.
        func fix(_ latitude: Double, _ longitude: Double) -> HostedFix { .init(latitude: latitude, longitude: longitude, accuracy: 3, at: .now).coarse }
        let one = fix(60.0001, 10.0001), two = fix(60.0004, 10.0004), three = fix(60.02, 10.0001)
        try expect(one.longitude == two.longitude && one.latitude == two.latitude && three.latitude != one.latitude, "\(one) \(two)")
        for _ in 0..<500 {
            let real = (latitude: Double.random(in: -89.9...89.9), longitude: Double.random(in: -180...180)), rough = fix(real.latitude, real.longitude)
            let north = abs(rough.latitude - real.latitude) * 111.32, east = abs(rough.longitude - real.longitude) * 111.32 * cos(real.latitude * .pi / 180)
            try expect(north < 0.6 && east < 0.8 && (-180...180).contains(rough.longitude), "\(real) became \(rough)")
        }
    }

    await test("hosted senses: off the display everything stops, nothing is given, and it goes on when the app is back") {
        let world = World()
        let (sandbox, said) = try begin("""
        iolocal.on('location', (p) => console.log('at ' + p.latitude)); iolocal.on('heading', (h) => console.log('faces ' + h.degrees));
        iolocal.on('listen', (h) => console.log('heard ' + h.text + '|' + h.final + '|' + h.problem));
        iolocal.on('press', () => { iolocal.listen.start(); iolocal.location.get().catch((e) => console.log('get: ' + e.message)); console.log('pressed'); });
        """, world)
        try await until("up") { !world.places.isEmpty && !world.headings.isEmpty }
        world.at(1)
        sandbox.press()
        try await until("listening") { said.printed.contains("pressed") && sandbox.isListening }
        let place = world.places.values.first!, face = world.headings.values.first!, ear = world.ear!
        sandbox.pause()
        try await until("stopped") { world.still && !sandbox.isListening }
        try await until("told") { said.printed.contains("heard |true|The app is not on the display.") && said.printed.contains("get: The app is not on the display.") }
        // Whatever comes late is not passed on.
        place(.success(.init(latitude: 77, longitude: 0, accuracy: 1, at: .now)))
        face(.success(.init(degrees: 77, calibrated: true, trueNorth: true)))
        ear(.words("seventy-seven"))
        ear(.done("seventy-seven"))
        try await Task.sleep(for: .milliseconds(300))
        try expect(!said.printed.contains { $0.contains("77") || $0.contains("seventy") }, "\(said.printed)")
        sandbox.resume()
        try await until("on again") { !world.places.isEmpty && !world.headings.isEmpty }
        try expect(world.ear == nil, "listening went on by itself")
        sandbox.stop()
        try await until("over") { said.ended != nil }
        try expect(world.still, "something runs on after the app")
    }

    await test("hosted senses: an app that is not on the glasses is told nothing") {
        let world = World()
        let (_, said) = try begin(tries + """
        iolocal.on('location', () => console.log('GOT')); iolocal.location.get().catch((e) => console.log('get: ' + e.message)).then(() => console.log('done'));
        """, world, onGlasses: false)
        try await until("done") { said.printed.contains("done") }
        try expect(said.printed.contains("get: The app is not on the display.") && world.begun == 0, "\(said.printed)")
    }

    await test("hosted senses: listening starts from a press and from nothing else, once for a press") {
        let world = World()
        let (sandbox, said) = try begin(tries + """
        attempt('at the start', () => iolocal.listen.start());
        setTimeout(() => attempt('timer', () => iolocal.listen.start()), 100);
        iolocal.on('turn', () => attempt('turn', () => iolocal.listen.start()));
        iolocal.on('heading', () => attempt('event', () => iolocal.listen.start()));
        iolocal.on('press', async () => {
          attempt('press', () => iolocal.listen.start()); attempt('again', () => iolocal.listen.start());
          setTimeout(() => attempt('after the press', () => iolocal.listen.start()), 100);
        });
        """, world)
        sandbox.turn(1)
        try await until("up") { !world.headings.isEmpty }
        world.face(1)
        try await until("refused") { said.printed.count >= 4 }
        try expect(said.printed.allSatisfy { $0.hasSuffix(": Listening starts only from a press.") } && world.begun == 1 && !sandbox.isListening, "\(said.printed)")
        sandbox.press()
        try await until("tried") { said.printed.contains { $0.hasPrefix("after the press") } }
        try expect(said.printed.contains("press: ok") && said.printed.contains("again: Listening starts only from a press."), "\(said.printed)")
        try expect(said.printed.contains("after the press: Listening starts only from a press.") && world.begun == 2 && sandbox.isListening, "\(said.printed)")
    }

    await test("hosted senses: words come as they are made out and once more at the end, and what the app prints is in no log") {
        let world = World()
        let (sandbox, said) = try begin("""
        iolocal.on('listen', (h) => console.log(h.text + '|' + h.final + '|' + h.problem));
        iolocal.on('press', () => { try { iolocal.listen.start(); } catch (e) { console.log(e.message); } }); iolocal.on('turn', () => iolocal.listen.stop());
        """, world)
        world.refusal = .paused
        sandbox.press()
        try await until("refused") { said.printed == ["Listening is paused in Lens."] }
        try expect(!sandbox.isListening, "the mark is on")
        world.refusal = nil
        sandbox.press()
        try await until("open") { sandbox.isListening }
        world.say(.words("the blue"))
        try await until("so far") { said.printed.last == "the blue|false|null" }
        world.say(.closed)
        try expect(!sandbox.isListening, "the mark stays with the microphone given back")
        world.say(.words("too late"))
        world.say(.done("The blue door."))
        try await until("the end") { said.printed.last == "The blue door.|true|null" }
        try expect(!said.printed.contains { $0.contains("too late") } && said.logs.isEmpty, "\(said.printed) \(said.logs)")
        // Stopped by the app; and one that breaks off says why.
        sandbox.press()
        try await until("open") { sandbox.isListening }
        sandbox.turn(1)
        try await until("finished") { world.finished == 1 && !sandbox.isListening }
        world.say(.failed("The relay does not answer."))
        try await until("told") { said.printed.last == "|true|The relay does not answer." }
        // The switch goes off in the middle.
        sandbox.press()
        try await until("open") { sandbox.isListening }
        world.allowed.remove(.listen)
        world.say(.words("secret"))
        try await until("told") { said.printed.last == "|true|Listening is off for this app. Switch it on in Lens." }
        try expect(world.still && !sandbox.isListening && !said.printed.contains { $0.contains("secret") }, "\(said.printed)")
    }

    await test("hosted senses: a session ends after its longest time, also when the microphone does not answer; one thing said ends by Ask's rule") {
        for deaf in [false, true] {
            let world = World()
            world.deaf = deaf
            var open: [Bool] = [], given: [String] = []
            var pace = HostedSenser.Pace()
            pace.listen = 0.2
            let senser = HostedSenser(try ZipMaker.app("1", asksAll), on: [.listen], sources: world.sources, front: true, pace: pace, give: { given.append($0.text) }) { open.append($0) }
            try expect(senser.ask("start listen", pressed: true).isEmpty && open == [true], "\(open)")
            try await until("closed", seconds: 3) { open == [true, false] }
            try expect(world.finished == 1 && world.cancelled == (deaf ? 1 : 0) && given.isEmpty == !deaf, "\(world.finished) \(world.cancelled) \(given)")
            senser.end()
        }
        try expect(HostedSenser.longest == 30 && HostedSenser.Pace().listen == 30, "longer than said")
        // One that never stops speaking.
        var prompt = SpokenPrompt()
        prompt.most = HostedSenser.longest
        for tenth in 0...299 { try expect(prompt.look(at: Double(tenth) / 10, capturing: true, spoke: true, seconds: Double(tenth) / 10 + 0.1, quiet: 0) == .listening, "over after \(tenth)") }
        try expect(prompt.look(at: 30, capturing: true, spoke: true, seconds: 31, quiet: 0) == .said, "longer than 30 s")
    }

    await test("hosted senses: what is asked for and where it can go is said in words, and a version that asks for more starts with it off") {
        let old = try ZipMaker.app("1", ",\"permissions\":[\"\(HostedSense.coarse)\",\"iolocal.camera\"]")
        let new = try ZipMaker.app("2", ",\"permissions\":[\"iolocal.location\",\"iolocal.listen\"],\"networkHosts\":[\"a.example.com\",\"b.example.com\"],\"homeHosts\":[\"http://192.168.1.5:80\",\"http://192.168.1.6\"]")
        try expect(old.coarseLocation && !new.coarseLocation && old.notOffered == ["iolocal.camera"] && new.senses == [.location, .listen], "\(old.permissions)")
        try expect(old.asksWords(old: nil) == " It asks for your position to about 1 km. This is off until you switch it on below.", old.asksWords(old: nil))
        let more = new.asksWords(old: old)
        try expect(more.contains("your exact position") && more.contains("New in this version: your exact position, speed and direction of travel; what anybody near you says"), more)
        try expect(!new.asksWords(old: new).contains("New in") && (try ZipMaker.app("1")).asksWords(old: nil).isEmpty, "said without need")
        var allowed = HostedAllowed(file: "x")
        try expect(allowed.senses.isEmpty, "on from the start")
        try expect(old.switchWords(.location, allowed, .init()).hasSuffix("It has no address to send it to."), old.switchWords(.location, allowed, .init()))
        allowed.hosts = ["a.example.com"]
        allowed.home = ["http://192.168.1.6": ""]
        for sense in new.senses {
            let words = new.switchWords(sense, allowed, .init())
            try expect(words.hasSuffix("It can send it to: a.example.com, b.example.com (off now), http://192.168.1.6."), words)
        }
        try expect(new.switchWords(.listen, allowed, .init()).contains("whatever anybody near you says goes to this app as text"), "not said")
        // What an earlier Lens wrote has none of it, and what this one writes is read again.
        let earlier = try JSONDecoder().decode(HostedAllowed.self, from: Data(#"{"file":"x","hosts":[],"calendar":true}"#.utf8))
        allowed.senses = ["listen"]
        let again = try JSONDecoder().decode(HostedAllowed.self, from: JSONEncoder().encode(allowed))
        try expect(earlier.senses.isEmpty && again == allowed, "\(earlier) \(again)")
    }

    await test("hosted senses: a screen of an app that may listen leaves room for the microphone's mark") {
        let dots = { (count: Int) in "[" + Array(repeating: "[\"dot\",9,9,2]", count: count).joined(separator: ",") + "]" }
        let frame = try HostedSandbox.picture(dots(92), spare: true)
        let marked = HostedMark.over(frame)
        try expect(try HostedSandbox.picture(dots(92)) == frame && marked.starts(with: frame) && marked.count > frame.count, "\(frame.count) \(marked.count)")
        _ = try HostedSandbox.picture(dots(96))
        do {
            _ = try HostedSandbox.picture(dots(93), spare: true)
            throw Failed(message: "no room was kept")
        } catch is HostedCanvas.Problem {}
    }
}

@MainActor func hostedSenseTests() async {
    await senserTests()
    guard let folder = ProcessInfo.processInfo.environment["LENS_HOSTED_APPS"] else { return log("skip the sample of position, heading and words: LENS_HOSTED_APPS is not set") }

    await test("hosted senses on the glasses: the sample shows place, speed, heading and words; the mark is on while it listens; the log has none of it") {
        let package = try HostedPackage(Data(contentsOf: URL(filePath: folder).appending(path: "where-am-i.rpk")))
        let journal = Lines(), console = Lines(), states = Lines(), world = World()
        let runner = Stage.shared.play(journal: journal, console: console, states: states)
        let clock = Task { while !Task.isCancelled { await responder.command("T 50"); try? await Task.sleep(for: .milliseconds(50)) } }
        defer { clock.cancel() }
        func offer(_ on: Set<HostedSense>) async {
            await runner.offer([.init(offer: .init(id: 1, icon: HostedCanvas.iconID(package.icon) ?? 0, name: package.name), package: package, grants: .init(senses: on, sources: world.sources))])
        }
        func picture(_ name: String) async {
            await responder.command("T 700")
            await responder.command("V " + name)
        }
        func rev(_ screen: [String]) -> Int { Int(screen[0].split(separator: "=").last ?? "") ?? 0 }

        await offer([])
        await wearer("apps", "press")
        try await shows("why there is nothing") { $0.contains { $0.hasPrefix("Location is off for this app.") } && $0.contains { $0.hasPrefix("Heading is off") } }
        await wearer("press")
        try await shows("the same of listening") { $0.contains { $0.hasPrefix("Listening is off for this app.") } }
        await picture("where_off")
        // Switched on while it is open: it is started again.
        await offer(Set(HostedSense.allCases))
        try await shows("closed") { $0[0].hasPrefix("Dashboard") }
        await wearer("apps", "press")
        try await until("asked for") { !world.places.isEmpty && !world.headings.isEmpty }
        world.at(52.51627, 13.37770, speed: 5)
        world.face(43.7)
        let before = try await shows("where it is") { $0.contains { $0.contains("52.51627") } && $0.contains("18") && $0.contains { $0.hasPrefix("NE") } }
        await picture("where")
        await wearer("press")
        let during = try await shows("listening") { $0.contains("Listening") }
        try expect(rev(during) > rev(before), "\(before) \(during)")
        world.say(.words("is the bakery"))
        try await shows("words so far") { $0.contains("is the bakery") }
        await picture("where_listening")
        let open = rev(await responder.screen())
        world.say(.closed)
        // Nothing else changed: the screen is sent once more, without the mark.
        try await shows("the mark is off") { rev($0) > open && $0.contains("is the bakery") }
        world.say(.done("Is the bakery open?"))
        try await shows("the words") { $0.contains("Is the bakery open?") }
        await picture("where_heard")
        // Left while it listens: everything stops.
        await wearer("press")
        try await until("listening again") { world.ear != nil }
        await wearer("long")
        try await until("all is still") { world.still }
        try await until("let go after a while", seconds: 5) { states.all.last == "none" }
        for words in ["52.51", "13.37", "43.7", "bakery"] {
            try expect(!journal.all.contains { $0.contains(words) }, "\(words) is in the log: \(journal.all)")
        }
        try expect(!journal.all.contains { $0.contains("refused a screen") }, "\(journal.all)")
    }
}
