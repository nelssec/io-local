import Foundation

/// The teleprompter: against the firmware's own desk, store and page.
@MainActor func prompterTests() async {
    let desk = PrompterDesk(session: session)
    let talk = "Good evening, and thank you all for coming.\n\nWhen we started, there were four of us in a room with one window.\n\nTonight there are three hundred of you."
    func ready(_ name: String, _ text: String) throws -> PrompterWire.Ready { try PrompterWire.Ready(name: name, text: text) }
    /// `letters` letters of plain words, other ones for each `seed`.
    func long(_ letters: Int, _ seed: Int) -> String {
        String((0..<(letters / 5)).map { "w\($0 + seed) " }.joined().prefix(letters - 1)) + "."
    }
    func refused(_ words: String, _ body: () async throws -> Void) async throws {
        do { try await body() } catch let problem as DashboardFiles.Problem {
            return try expect(problem.words.contains(words), problem.words)
        }
        throw Failed(message: "let through, not: \(words)")
    }
    await wearer("home")

    await test("teleprompter: none at first, and glasses without one are told apart") {
        let state = await desk.state()
        try expect(state?.slots.isEmpty == true && state?.freePages == 32 && state?.speed == 130 && state?.known == true, "\(String(describing: state))")
        do { _ = try await session.prompter(.show, Data([1, 7, 99]), id: 1, patience: .milliseconds(300)); throw Failed(message: "answered") } catch is RNLink.Failure {}
    }

    await test("teleprompter: words from anywhere become what the glasses can draw") {
        let one = try ready("  Opening \u{201C}night\u{201D} \u{1F389} ", "\u{201C}Hello\u{201D}\u{2026}  it\u{2019}s\u{A0}me\r\n\r\n\r\n\r\nZo\u{EB} \u{1F600}\u{2014}yes\u{2028}end\n\n")
        try expect(one.name == "Opening \"night\"", one.name)
        try expect(String(decoding: one.text, as: UTF8.self) == "\"Hello\"... it's me\n\nZo\u{EB} -yes\nend", String(decoding: one.text, as: UTF8.self))
        try expect(try ready("\u{1F389}", "a").name == "Script", "a name of nothing")
        try await refused("no words") { _ = try ready("x", " \n\u{1F600}\n") }
        try await refused("too long") { _ = try ready("x", long(PrompterWire.maxText + 100, 0)) }
        try expect(try ready("x", long(PrompterWire.maxText, 0)).text.count == PrompterWire.maxText, "the longest")
        try expect(PrompterWire.minutes(letters: 7_800, speed: 130) == "10 min" && PrompterWire.minutes(letters: 390, speed: 130) == "40 s", "the time")
    }

    await test("teleprompter: scripts of any length are sent, listed, replaced and deleted") {
        let progress = Progress()
        let first = try ready("Opening night", talk), longest = try ready("The longest", long(PrompterWire.maxText, 0)), other = try ready("Other", long(5_000, 3))
        try expect(try await desk.send(first, in: 0) == 1, "not the first free place")
        try expect(try await desk.send(longest, in: 0) { progress.note($0) } == 2, "not the next")
        try expect(try await desk.send(other, in: 0) == 3 && progress.last > 0.8, "\(progress.last)")
        var state = await desk.state()
        try expect(state?.slots.map(\.id) == [1, 2, 3] && state?.holds(longest)?.id == 2 && state?.holds(other)?.id == 3 && state?.freePages == 32 - 1 - 8 - 3, "\(String(describing: state))")
        // Sent again as it is, nothing moves; changed, it stays in its place.
        try expect(try await desk.send(first, in: 1) == 1, "moved")
        let changed = try ready("Opening night", talk + "\n\nThank you.")
        try expect(try await desk.send(changed, in: 1) == 1, "moved")
        state = await desk.state()
        try expect(state?.holds(first) == nil && state?.holds(changed)?.id == 1, "not replaced")
        try await desk.delete(3)
        try await desk.delete(3)
        try expect(await desk.state()?.slots.map(\.id) == [1, 2], "not deleted")
    }

    await test("teleprompter: with no room, that is said; a longer version takes the place of its own older one") {
        let more = try (3...4).map { try ready("Long \($0)", long(PrompterWire.maxText, $0 * 1_000)) }
        for script in more { _ = try await desk.send(script, in: 0) }
        // 1 + 8 + 8 + 8 of the 32 pages.
        try await refused("no room") { _ = try await desk.send(try ready("One more", long(PrompterWire.maxText, 9_000)), in: 0) }
        try expect(await desk.state()?.slots.count == 4, "something went")
        let later = try ready("Long 3, later", long(PrompterWire.maxText, 7_000))
        let slot = try await desk.send(later, in: 3)
        let state = await desk.state()
        try expect(state?.holds(later)?.id == slot && state?.holds(more[0]) == nil && state?.slots.count == 4, "\(String(describing: state))")
        for slot in state?.slots.map(\.id).filter({ $0 > 1 }) ?? [] { try await desk.delete(slot) }
    }

    await test("teleprompter: opened from the phone it scrolls after three seconds, and is steered from the glasses") {
        let news = Task { () -> [PrompterWire.Place] in
            var all: [PrompterWire.Place] = []
            for await place in session.prompterNews { all.append(place); if all.count == 3 { break } }
            return all
        }
        try await desk.show(1, run: true)
        await responder.command("T 1000")
        try await shows("open, not yet scrolling") { $0[0].hasPrefix("Prompter open=1 by hand wpm=130 line=0") && $0[1].hasPrefix("Good evening") }
        await responder.command("T 5000")
        try await shows("scrolling") { $0[0].hasPrefix("Prompter open=1 scrolling") }
        await wearer("down")
        await responder.command("T 200")
        try await desk.run(false)
        try await shows("paused, faster") { $0[0].hasPrefix("Prompter open=1 by hand wpm=140") }
        await responder.command("T 1000")
        let said = await news.value
        try expect(said.first?.running == false && said.last?.slot == 1 && said.contains { $0.running }, "\(said)")
        try expect(await desk.state()?.speed == 140, "the speed was not kept")
    }

    await test("teleprompter: a word from the phone moves the page to its line") {
        // The 14th word of the second paragraph's first lines; "Tonight" is word 22.
        try await session.postHosted([PrompterWire.place(1, word: 22)])
        await responder.command("T 2000")
        try await shows("the third paragraph") { $0[0].contains(" by hand ") && $0[1].hasPrefix("Tonight there are") }
        try await session.postHosted([PrompterWire.place(1, word: 0)])
        await responder.command("T 2000")
        try await shows("the start") { $0[1].hasPrefix("Good evening") }
    }

    await test("teleprompter: it follows the voice from a press, and the crown takes over") {
        let places = Places()
        let news = Task { for await place in session.prompterNews { await places.add(place) } }
        defer { news.cancel() }
        func told(_ what: String, _ fits: @Sendable (PrompterWire.Place?) -> Bool) async throws {
            await responder.command("T 100")
            for _ in 0..<40 { if fits(await places.last) { return }; try await Task.sleep(for: .milliseconds(25)) }
            throw Failed(message: "\(what): \(String(describing: await places.last))")
        }
        var pace = FollowPace(slot: 1, count: 28)
        try await desk.tell(PrompterWire.follow(1, .waits))
        try await desk.tell(PrompterWire.follow(0, .waits))
        try await told("asked where it is") { $0?.slot == 1 && $0?.following == false }
        try await shows("an offer changes nothing") { $0[0].contains(" by hand ") }
        await wearer("press")
        try await told("a press") { $0?.following == true && $0?.word == 0 }
        try await shows("waiting") { $0[0].contains(" waiting ") }
        try await desk.tell(try unwrap(pace.next(hears: true, place: 23, pace: 120, at: 1)))
        await responder.command("T 3000")
        try await shows("the third paragraph") { $0[0].contains(" following ") && $0[1].hasPrefix("Tonight there are") }
        await wearer("up")
        try await told("the crown") { $0?.following == false }
        try await desk.tell(try unwrap(pace.next(hears: true, place: 4, pace: 120, at: 2)))
        await responder.command("T 2000")
        try await shows("by hand") { $0[0].contains(" by hand ") && !$0[1].hasPrefix("Good evening") }
        // Picked in Lens; and the pause of listening is said there.
        try await desk.tell(PrompterWire.follow(1, .begin))
        try await told("from Lens") { $0?.following == true }
        try await desk.tell(PrompterWire.follow(1, .paused))
        try await told("paused") { $0?.following == false }
        // Left, the phone hears of it, so that it need not go on listening for the script.
        try await desk.tell(PrompterWire.follow(1, .begin))
        try await told("again") { $0?.following == true }
        await wearer("long")
        try await told("left") { $0?.slot == 0 }
    }

    await test("teleprompter: line by line, the next line comes when this one has been said and never before") {
        try await desk.show(1, run: false)
        await responder.command("T 500")
        try await shows("open") { $0[0].hasPrefix("Prompter open=1 by hand") }
        // It opens where it was left.
        try await session.postHosted([PrompterWire.place(1, word: 0)])
        await responder.command("T 2000")
        try await shows("the start") { $0[1].hasPrefix("Good evening") }
        var pace = FollowPace(slot: 1, count: 28, lines: true)
        try await desk.tell(PrompterWire.follow(1, .begin, lines: true))
        try await shows("the first line") { $0[0].contains(" waiting ") && $0[1].hasPrefix("Good evening") }
        try await desk.tell(try unwrap(pace.next(hears: true, place: 2, pace: 200, at: 1)))
        await responder.command("T 20000")
        try await shows("two words of it") { $0[1].hasPrefix("Good evening") }
        try await desk.run(true)
        await responder.command("T 9000")
        try await shows("told to scroll") { !$0[0].contains("scrolling") && $0[1].hasPrefix("Good evening") }
        try await desk.tell(PrompterWire.follow(1, .begin, lines: true))
        try await desk.tell(try unwrap(pace.next(hears: true, place: 23, pace: 200, at: 2)))
        await responder.command("T 2000")
        try await shows("further on") { $0[1].hasPrefix("Tonight there are") }
        await wearer("press")
        try await desk.tell(try unwrap(pace.next(hears: true, place: 2, pace: 200, at: 3)))
        await responder.command("T 2000")
        try await shows("paused") { $0[0].contains(" by hand ") && $0[1].hasPrefix("Tonight there are") }
        await wearer("long")
    }

    await test("teleprompter: line by line, nothing is sent ahead of the voice, and a rest once the word before it is there") {
        var pace = FollowPace(slot: 1, count: 50, lines: true)
        func bytes(_ data: Data?) -> [UInt8]? { data.map { [UInt8]($0) } }
        try expect(pace.rests(at: 0) == nil, "nothing was heard")
        try expect(bytes(pace.next(hears: true, place: 5, pace: 240, at: 1)) == [1, 7, 8, 1, 0x82, 5, 0, 240], "no word ahead")
        try expect(pace.rests(at: 1.1) == nil, "too soon")
        try expect(bytes(pace.rests(at: 2)) == [1, 7, 8, 1, 0x86, 5, 0, 0], "a rest")
        try expect(pace.next(hears: true, place: 5, pace: 240, at: 3) == nil, "nothing new")
        try expect(bytes(pace.next(hears: false, place: 5, pace: 240, at: 4)) == [1, 7, 8, 1, 0x81, 5, 0, 240], "waiting")
        var scrolling = FollowPace(slot: 1, count: 50)
        _ = scrolling.next(hears: true, place: 5, pace: nil, at: 1)
        try expect(scrolling.rests(at: 5) == nil, "the scrolling page has no use for it")
    }

    await test("teleprompter: the voice's place is sent three times a second at most, only when it changed, and back only for a line read again") {
        var pace = FollowPace(slot: 2, count: 50)
        func bytes(_ data: Data?) -> [UInt8]? { data.map { [UInt8]($0) } }
        try expect(bytes(pace.next(hears: false, place: 0, pace: nil, at: 0)) == [1, 7, 8, 2, 1, 0, 0, 0], "waiting")
        try expect(pace.next(hears: false, place: 0, pace: nil, at: 5) == nil, "said again")
        try expect(bytes(pace.next(hears: true, place: 3, pace: nil, at: 6)) == [1, 7, 8, 2, 2, 3, 0, 0], "the first word")
        try expect(pace.next(hears: true, place: 4, pace: nil, at: 6.2) == nil, "too soon")
        // At 120 a minute that is two words.
        try expect(bytes(pace.next(hears: true, place: 5, pace: 120, at: 6.4)) == [1, 7, 8, 2, 2, 7, 0, 120], "two words ahead")
        try expect(pace.next(hears: true, place: 5, pace: 60, at: 7) == nil, "slower, and never back for it")
        try expect(bytes(pace.next(hears: true, place: 1, pace: 120, at: 8)) == [1, 7, 8, 2, 2, 1, 0, 120], "read again")
        try expect(bytes(pace.next(hears: true, place: 50, pace: 240, at: 9)) == [1, 7, 8, 2, 2, 50, 0, 240], "no further than the end")
        pace.moved(to: 10)
        try expect(bytes(pace.next(hears: true, place: 10, pace: nil, at: 10)) == [1, 7, 8, 2, 2, 10, 0, 0], "moved by hand")
        var sent = 0
        var busy = FollowPace(slot: 1, count: 1_000)
        for tick in 0..<200 where busy.next(hears: true, place: tick, pace: 200, at: Double(tick) * 0.05) != nil { sent += 1 }
        try expect(sent <= 30, "\(sent) in ten seconds")
    }

    await test("teleprompter: the scripts are there after a restart, and are picked and read without the phone") {
        _ = try await desk.send(try ready("Second", long(3_000, 5)), in: 0)
        await responder.command("D start")
        await responder.command("C 0")
        await wearer("prompter")
        try await shows("the list") { $0[0] == "Prompter list" && $0[1] == "> Opening night" && $0[2] == "  Second" }
        await wearer("down", "press")
        await responder.command("T 200")
        try await shows("the second script") { $0[0].hasPrefix("Prompter open=2 by hand") && $0[1].hasPrefix("w5 w6") }
        await wearer("down")
        await responder.command("T 1000")
        try await shows("one line on") { $0[0].contains("line=1") }
        await wearer("press")
        await responder.command("T 20000")
        try await shows("scrolling by itself") { $0[0].contains(" scrolling ") && !$0[0].hasSuffix("line=1") }
        await wearer("long")
        try await shows("home") { $0[0].hasPrefix("Dashboard") }
        await responder.command("C 1")
    }

    await test("teleprompter: in the first 75 seconds a script waits, and the phone with it") {
        await responder.command("D early")
        let sending = Task { try await desk.send(try ready("Waits", long(2_500, 1)), in: 0) }
        try await Task.sleep(for: .milliseconds(600))
        await responder.command("D late")
        await responder.command("T 100")
        try await Task.sleep(for: .milliseconds(100))
        await responder.command("T 100")
        try expect(try await sending.value == 3, "not there")
        for slot in 1...3 { try await desk.delete(slot) }
        try expect(await desk.state()?.slots.isEmpty == true, "left behind")
    }

    await test("teleprompter: a shared text is a script and a shared place still a place") {
        let map = URL(string: "https://maps.apple.com/?address=5%20Oak%20Ave&ll=44.1,-123.1&q=Hardware%20Store")!
        let words = "First line & more + 100 %?\n" + String(repeating: "So it goes on. ", count: 20)
        try expect(SharedScript.read(url: map, text: words) == nil, "a map link became a script")
        try expect(SharedScript.read(url: nil, text: "Corner Bakery\n100 Main St\nhttps://example.com/x") == nil, "an address became a script")
        let link = SharedScript.read(url: URL(string: "https://example.com/story"), text: words)?.link
        try expect(link.flatMap(SharedScript.init(link:))?.text == words.trimmingCharacters(in: .whitespacesAndNewlines), "\(String(describing: link))")
        try expect(link.flatMap(SharedPlace.init(link:)) == nil && SharedScript(link: URL(string: "lens://drive?name=x")!) == nil && SharedScript(link: URL(string: "lens://script?text=%20")!) == nil, "mixed up")
        try expect(SharedScript.read(url: nil, text: "a\nb\nc\nd\ne") != nil, "five lines")
    }

    await test("teleprompter: scripts are kept on the phone, and a file that is not one is passed over") {
        let folder = FileManager.default.temporaryDirectory.appending(path: "scripts-\(UUID().uuidString)", directoryHint: .isDirectory)
        defer { try? FileManager.default.removeItem(at: folder) }
        let files = try ScriptFiles(folder: folder)
        var one = ScriptFiles.Script(name: ScriptFiles.name(for: "\n  Good evening, and thank you all for coming"), text: talk, changed: Date(timeIntervalSince1970: 1))
        try expect(one.name == "Good evening, and thank you", one.name)
        try files.save(one)
        try files.save(ScriptFiles.Script(name: "B", text: "b"))
        try Data("x".utf8).write(to: folder.appending(path: "bad.script"))
        try expect(try ScriptFiles(folder: folder).list().map(\.name) == ["B", one.name], "\(files.list())")
        (one.slot, one.sent) = (3, 7)
        try files.save(one)
        try expect(files.list().count == 2 && files.list().last == one, "saved as another")
        try files.delete(one.id)
        try expect(files.list().map(\.name) == ["B"], "not deleted")
        try await refused("too long") { try files.save(ScriptFiles.Script(name: "x", text: String(repeating: "a", count: ScriptFiles.maxLetters + 1))) }
    }
    await wearer("home")
}

private actor Places {
    private(set) var last: PrompterWire.Place?
    func add(_ place: PrompterWire.Place) { last = place }
}

private func unwrap(_ data: Data?) throws -> Data {
    guard let data else { throw Failed(message: "nothing to send") }
    return data
}
