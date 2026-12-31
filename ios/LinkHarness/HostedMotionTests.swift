import Foundation

/// The switch, as it is at the moment.
@MainActor private final class Switch {
    var on = true
    var sources: HostedSources {
        HostedSources(allowed: { $0 == .motion && self.on }, location: { _ in {} }, heading: { _ in {} }, listen: { _ in throw HostedRefusal.paused })
    }
}

private let asksMotion = ",\"permissions\":[\"iolocal.motion\"]"

private extension Said {
    var printed: [String] { all.compactMap { if case .console(let words) = $0 { words } else { nil } } }
}

private let tellsMoves = """
let nods = 0, looks = 0;
const show = (words) => iolocal.draw((c) => c.text(words, 270, 100));
const paint = () => show('nods ' + nods + ' looks ' + looks);
iolocal.on('turn', (steps) => { iolocal.on('glance', steps > 0 ? look : null); show('turned'); });
const look = (m) => { if (m.problem) return console.log('glance: ' + m.problem); looks += 1; console.log('glance'); paint(); };
const nod = (m) => { if (m.problem) return console.log('nod: ' + m.problem); nods += 1; console.log('nod'); paint(); };
try { iolocal.on('nod', nod); console.log('up'); paint(); } catch (e) { console.log(e.message); show(e.message); }
"""

@MainActor func hostedMotionTests() async {
    func begin(_ script: String, _ way: Switch, more: String = asksMotion, on: Set<HostedSense> = [.motion], onGlasses: Bool = true) throws -> (HostedSandbox, Said) {
        let said = Said()
        let sandbox = HostedSandbox(try ZipMaker.app(script, more), grants: .init(senses: on, sources: way.sources), wires: .fake) { said.note($0) }
        said.sandbox = sandbox
        sandbox.start(onGlasses: onGlasses)
        return (sandbox, said)
    }

    await test("hosted movements: not without the manifest and the switch, and an app is told only of the kind it asked for") {
        let way = Switch()
        let (_, off) = try begin(tellsMoves, way, on: [])
        try await until("refused") { off.logs.contains { $0.hasSuffix("Movement is off for this app. Switch it on in Lens.") } }
        let (_, unasked) = try begin(tellsMoves, way, more: "")
        try await until("refused") { unasked.printed.contains("The manifest of this app does not ask for iolocal.motion.") }
        let (away, form) = try begin(tellsMoves, way, onGlasses: false)
        try await until("up") { form.printed.contains("up") }
        away.moved(.nod)
        let (sandbox, said) = try begin(tellsMoves, way)
        try await until("asked") { said.printed.contains("up") && sandbox.motion == HostedMotion(kinds: .nod) }
        sandbox.moved(.glance)
        sandbox.moved(.nod)
        try await until("told") { said.printed.contains("nod") }
        try expect(!said.printed.contains("glance") && form.printed == ["up"] && away.motion == .none, "\(said.printed) \(form.printed)")
        sandbox.turn(1)
        try await until("both") { sandbox.motion.kinds == [.nod, .glance] }
        sandbox.turn(-1)
        try await until("one again") { sandbox.motion.kinds == .nod }
        try expect(said.logs.isEmpty, "in the log: \(said.logs)")
    }

    await test("hosted movements: nothing off the display or with the switch off, and glasses that cannot do it are said to be too old") {
        let way = Switch()
        let (sandbox, said) = try begin(tellsMoves, way)
        try await until("asked") { sandbox.motion.kinds == .nod }
        sandbox.pause()
        try await until("nothing is looked out for") { sandbox.motion == .none }
        sandbox.moved(.nod)
        sandbox.resume()
        try await until("again") { sandbox.motion.kinds == .nod }
        try expect(!said.printed.contains("nod"), "\(said.printed)")
        way.on = false
        sandbox.moved(.nod)
        try await until("told so") { said.printed.last == "nod: Movement is off for this app. Switch it on in Lens." }
        try expect(!said.printed.contains("nod") && sandbox.motion == .none, "\(said.printed)")
        way.on = true
        let (old, words) = try begin(tellsMoves, way)
        try await until("asked") { old.motion.kinds == .nod }
        old.noMotion(HostedMotion.tooOld)
        try await until("told so") { words.printed.last == "nod: " + HostedMotion.tooOld }
        try expect(old.motion == .none, "still asked for")
    }

    await test("hosted movements: raw samples at the rate asked for, for the app in front, and never old ones") {
        func samples(_ rate: UInt8, _ time: UInt8) -> HostedMotion.Samples {
            .init([1, 4, 0x15, 1, 9, rate, time, 1, 0, 0, 5, 0] + (0..<5).flatMap { _ in [0, 0, 0x0C, 0xFE, 0xE8, 3, 0x83, 0xFF, 0, 0, 0x20, 0x4E] as [UInt8] })
        }
        let one = samples(25, 2)
        try expect(one.time == 258 && one.values == Array(repeating: [0, -0.5, 1, -12.5, 0, 2000], count: 5), "\(one)")
        let script = """
        iolocal.on('motion', (m) => console.log(m.problem || m.rate + '|' + m.time + '|' + m.samples.length + '|' + m.samples[0].join(' ')));
        for (const rate of [11, 25]) try { iolocal.motion.start(rate); console.log('started ' + rate); } catch (e) { console.log(e.message); }
        iolocal.on('turn', () => { iolocal.motion.stop(); console.log('stopped'); });
        """
        let way = Switch()
        let (_, off) = try begin(script, way, on: [])
        try await until("refused") { off.logs.contains { $0.hasSuffix("Movement is off for this app. Switch it on in Lens.") } }
        let (sandbox, said) = try begin(script, way)
        try await until("asked") { sandbox.motion == HostedMotion(kinds: [], rate: 25) }
        sandbox.moved(samples(50, 1))
        sandbox.moved(.nod)
        sandbox.moved(one)
        try await until("told") { said.printed.last == "25|258|5|0 -0.5 1 -12.5 0 2000" }
        try expect(said.printed.count == 3 && said.printed[0] == "The raw movement can be had 10, 25 or 50 times a second.", "\(said.printed)")
        sandbox.pause()
        try await until("nothing wanted") { sandbox.motion == .none }
        sandbox.moved(samples(25, 3))
        sandbox.resume()
        try await until("again") { sandbox.motion.rate == 25 }
        sandbox.turn(1)
        try await until("stopped") { said.printed.last == "stopped" && sandbox.motion == .none }
        sandbox.moved(samples(25, 4))
        try await Task.sleep(for: .milliseconds(200))
        try expect(said.printed.count == 4 && said.logs.isEmpty, "\(said.printed) \(said.logs)")
        // The switch goes off in the middle.
        let (late, words) = try begin(script, way)
        try await until("asked") { late.motion.rate == 25 }
        way.on = false
        late.moved(one)
        try await until("told so") { words.printed.last == "Movement is off for this app. Switch it on in Lens." }
        try expect(late.motion == .none && !words.printed.contains { $0.hasPrefix("25|") }, "\(words.printed)")
    }

    await test("hosted movements: in words for the owner, and as messages") {
        let old = try ZipMaker.app("1"), new = try ZipMaker.app("2", asksMotion)
        try expect(new.asksWords(old: old).contains("how you move your head") && new.asksWords(old: old).contains("New in this version") && new.notOffered.isEmpty, new.asksWords(old: old))
        try expect(new.switchWords(.motion, HostedAllowed(file: "x"), .init()).contains("more battery: about 1 to 2 percent an hour, which is an estimate"), "what it costs is not said")
        try expect([UInt8](HostedWire.motion(.init(kinds: [.nod, .glance], rate: 25), session: 7)) == [1, 4, 5, 7, 3, 25], "another message")
    }

    await test("hosted movements on the glasses: a nod and a look up reach the app that asked, a shake only turns the display off") {
        let journal = Lines(), console = Lines(), states = Lines(), way = Switch()
        let runner = Stage.shared.play(journal: journal, console: console, states: states)
        let clock = Task { while !Task.isCancelled { await responder.command("T 50"); try? await Task.sleep(for: .milliseconds(50)) } }
        defer { clock.cancel() }
        let package = try ZipMaker.app(tellsMoves, asksMotion, id: "local.test.moves")
        await runner.offer([.init(offer: .init(id: 1, icon: 0, name: "Moves"), package: package, grants: .init(senses: [.motion], sources: way.sources))])
        await wearer("apps", "press")
        try await shows("up") { $0.contains("nods 0 looks 0") }
        try await Task.sleep(for: .milliseconds(300))
        await wearer("glance", "nod")
        try await shows("the nod alone") { $0.contains("nods 1 looks 0") }
        await wearer("down")
        try await shows("asked for both") { $0.contains("turned") }
        try await Task.sleep(for: .milliseconds(300))
        await wearer("glance")
        try await shows("the look up") { $0.contains("nods 1 looks 1") }
        // Longer than the wait for glasses that do not answer: these did.
        try await Task.sleep(for: .seconds(4.5))
        try expect(!console.all.contains { $0.contains("Update the glasses") }, "\(console.all)")
        await wearer("shake")
        try await until("off") { states.all.last?.hasPrefix("waiting") == true }
        await wearer("nod", "glance")
        try await Task.sleep(for: .milliseconds(300))
        try expect(console.all == ["up", "nod", "glance"], "\(console.all)")
        try expect(!journal.all.contains { $0.contains("nod") || $0.contains("glance") }, "\(journal.all)")
        await wearer("wake", "home")
    }

    await test("hosted movements on the glasses: raw samples come at the rate asked for, and none before, after or beside that") {
        let journal = Lines(), console = Lines(), states = Lines(), way = Switch()
        let runner = Stage.shared.play(journal: journal, console: console, states: states)
        let clock = Task { while !Task.isCancelled { await responder.command("T 50"); try? await Task.sleep(for: .milliseconds(50)) } }
        defer { clock.cancel() }
        let package = try ZipMaker.app("""
        const show = (words) => iolocal.draw((c) => c.text(words, 270, 100));
        let last = 0; show('ready');
        iolocal.on('motion', (m) => { console.log(m.problem || (last ? m.time - last : 0) + ' ' + m.samples[4].join(' ')); last = m.time; });
        iolocal.on('press', () => { iolocal.motion.start(50); show('on'); });
        iolocal.on('turn', () => { iolocal.motion.stop(); show('off'); });
        """, asksMotion, id: "local.test.raw")
        await runner.offer([.init(offer: .init(id: 1, icon: 0, name: "Raw"), package: package, grants: .init(senses: [.motion], sources: way.sources))])
        await wearer("apps", "press")
        try await shows("up") { $0.contains("ready") }
        try await Task.sleep(for: .milliseconds(300))
        try expect(console.all.isEmpty, "unasked: \(console.all)")
        await wearer("press")
        try await until("samples") { console.all.count >= 6 }
        // A tenth of a second for five, whatever the display does; one can be left out for a busy app.
        let gaps = console.all.dropFirst().compactMap { Int($0.split(separator: " ")[0]) }
        try expect(gaps.allSatisfy { $0 >= 95 && ($0 + 5) % 100 <= 10 } && console.all.allSatisfy { $0.hasSuffix(" 0 0 1 0.5 0 -20") }, "\(console.all)")
        await wearer("down")
        try await shows("off") { $0.contains("off") }
        try await Task.sleep(for: .milliseconds(200))
        let then = console.all.count
        try await Task.sleep(for: .milliseconds(500))
        try expect(console.all.count == then, "after it was stopped")
        await wearer("press")
        try await until("again") { console.all.count > then }
        await wearer("long")
        try await until("left") { states.all.last?.hasPrefix("waiting") == true }
        try await Task.sleep(for: .milliseconds(200))
        let left = console.all.count
        try await Task.sleep(for: .milliseconds(500))
        try expect(console.all.count == left, "after it was left")
        try expect(!journal.all.contains { $0.contains("-20") }, "\(journal.all)")
    }
}
