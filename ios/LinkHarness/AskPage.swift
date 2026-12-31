import Foundation

/// `LiveMicrophone` notes its first sound for the crash log, which is not here.
enum Crumbs {
    static func mark(_ what: String) {}
}

/// Ask on the glasses: one question, and a conversation. Called with the page open and nothing asked.
@MainActor func askPageTests() async {
    /// What came from the glasses, with the crown pressed again before they had heard that Lens listens.
    func listen(_ how: AskTalk.How) { bridge.post(.action(GlassesWire.Action(kind: .listen, index: how.rawValue, rev: 0, arg: 0))) }
    func say(_ words: String) async throws {
        await microphone.setSaid(words)
        await wearer("press")
        try await shows("listening") { $0.contains("Listening...") }
        await spoken()
    }
    /// The words are spoken, which takes a moment: time goes by for the glasses only when they are told.
    func spoken() async {
        await responder.command("T 100")
        await microphone.pause()
    }

    await test("a question ends when the speaker does, though the glasses send no more than a second and a half of quiet") {
        let live = LiveMicrophone()
        live.capture(true)
        var prompt = SpokenPrompt()
        /// Twenty milliseconds at a time, as loud as that.
        func sound(_ frames: Int, _ loud: Double) -> [[Int16]] {
            (0..<frames / 2).map { _ in (0..<640).map { Int16(loud * sin(Double($0) * 0.17)) } }
        }
        // Two and a half seconds of quiet that is not sent, the lead before speech, a question of two seconds, and the
        // tail after it (`TAIL_FRAMES`, 75). Nothing comes after that.
        let sent = sound(15, 60) + sound(100, 3000) + sound(75, 60)
        var ended: Double?
        for tick in 0..<400 {
            let at = Double(tick) / 10
            // The blocks keep pace with the speaker: five pieces of 40 ms in 200.
            if at > 2.5, tick % 2 == 0 {
                let from = (tick - 26) / 2 * 5
                for piece in sent.dropFirst(from).prefix(5) { live.add(piece) }
            }
            let now = live.moment
            try expect(now.quiet < 1.6, "the quiet that was waited for never comes: \(now.quiet)")
            if prompt.look(at: at, capturing: true, spoke: now.spoke, seconds: now.seconds, quiet: now.quiet) == .said {
                ended = at
                break
            }
        }
        // Spoken from 2.9 to 4.9 seconds.
        try expect(ended.map { (5.8...7.2).contains($0) } == true, "it ended at \(String(describing: ended))")
    }

    await test("a question is given time for the microphone to open, a moment to think, and an end") {
        func run(open: Double?, speaks: Range<Double>?, pauses: ClosedRange<Double>? = nil, stops: Double = .infinity) -> (SpokenPrompt.State, Double) {
            var prompt = SpokenPrompt()
            var last = 0.0
            for tick in 0..<1000 {
                let at = Double(tick) / 10
                let spoke = speaks.map { at >= $0.lowerBound } ?? false
                let loud = speaks?.contains(at) == true && pauses?.contains(at) != true
                if loud, at < stops { last = at }
                let state = prompt.look(at: at, capturing: open.map { at >= $0 } ?? false, spoke: spoke,
                                        seconds: spoke ? min(at, stops) : 0.3, quiet: min(at, stops) - last)
                if state != .opening, state != .listening { return (state, at) }
            }
            return (.listening, 100)
        }
        let nobody = run(open: 2, speaks: nil)
        try expect(nobody.0 == .nobody && abs(nobody.1 - 10) < 0.15, "eight seconds from when it was open: \(nobody)")
        let late = run(open: 3, speaks: 9..<11)
        try expect(late.0 == .said && abs(late.1 - 12.3) < 0.25, "\(late)")
        let shut = run(open: nil, speaks: nil)
        try expect(shut.0 == .closed && abs(shut.1 - 6) < 0.15, "\(shut)")
        let thinks = run(open: 0, speaks: 1..<5, pauses: 2.0...3.0)
        try expect(thinks.0 == .said && thinks.1 > 6, "a short pause ended it: \(thinks)")
        let gone = run(open: 0, speaks: 1..<30, stops: 3)
        try expect(gone.0 == .said && abs(gone.1 - 7) < 0.25, "the link stopped: \(gone)")
        let long = run(open: 0, speaks: 1..<90)
        try expect(long.0 == .said && abs(long.1 - 40) < 0.15, "\(long)")
        for (why, word) in [("folded", "Put them on"), ("update", "updating"), ("early", "just started"), ("fault", "did not start")] {
            try expect(SpokenPrompt.closed(why).message.contains(word) && SpokenPrompt.closed(why).message.utf8.count <= GlassesWire.Field.status.capacity, why)
        }
    }

    await test("what goes along with a question is the last eight turns, 6,000 characters and five minutes") {
        let talk = AskTalk(), start = Date()
        for number in 1...10 { talk.add(AskTurn(question: "Q\(number)", answer: "A\(number)"), at: start) }
        try expect(talk.turns(at: start + 299).map(\.question) == (3...10).map { "Q\($0)" }, "\(talk.turns(at: start))")
        try expect(talk.turns(at: start + 301).isEmpty && talk.turns(at: start).isEmpty, "a new conversation after five minutes")
        for number in 1...4 { talk.add(AskTurn(question: "\(number)", answer: String(repeating: "x", count: 1999)), at: start) }
        try expect(talk.turns(at: start).map(\.question) == ["2", "3", "4"], "too much goes along")
        talk.forget()
        try expect(talk.turns(at: start).isEmpty, "a new topic")
    }

    await test("the glasses say Listening once their microphone is open, and Writing down as soon as it is over") {
        await microphone.setSlow(true)
        await microphone.setSaid("How far is the moon?")
        await wearer("press")
        try await shows("starting") { $0.contains("Starting the microphone...") }
        await microphone.open()
        try await shows("listening") { $0.contains("Listening...") }
        await wearer("down")
        try await shows("stopped") { $0[1] == "ASK" }
        try expect(!(await microphone.listening), "it is still listening")
        await microphone.setSlow(false)
    }

    await test("a second press before the glasses heard that Lens listens does not lose the question") {
        talk.forget()
        await bridge.setSendAfter(.milliseconds(700))
        await microphone.setSaid("How far is the moon?")
        let before = await microphone.begun
        listen(.spoken)
        listen(.spoken)
        try await shows("listening") { $0.contains("Listening...") }
        try await Task.sleep(for: .milliseconds(200))
        try expect(await microphone.begun == before + 1, "it was asked to listen twice")
        await microphone.pause()
        try await called("asked", ["ask:How far is the moon?"])
        try await shows("answer") { $0.contains("Two things: standup at 10 and the roadmap review at 4.") }
    }

    await test("a question can be asked although Translate was left running") {
        bridge.post(.action(GlassesWire.Action(kind: .translate, index: 0, rev: 0, arg: 1)))
        for _ in 0..<100 where !(await microphone.translatingNow) { try await Task.sleep(for: .milliseconds(20)) }
        try await say("How far is the sun?")
        try await called("asked", ["ask:How far is the sun?"])
        try expect(!(await microphone.translatingNow), "it still translates")
        try await shows("answer") { $0.contains("How far is the sun?") && $0.contains("Two things: standup at 10 and the roadmap review at 4.") }
    }

    await test("after an answer the page listens by itself, and what is said goes on from it") {
        await desktop.setAnswer("Mars is next, then Jupiter. More?")
        await responder.command("T 6000")
        try await shows("listening for more, the answer still there") {
            $0[1] == "ASK - LISTENING" && $0.contains("How far is the sun?") && $0.last == "Listening for more - turn: stop"
        }
        await microphone.setSaid("And after that?")
        await spoken()
        try await shows("what was heard") { $0.contains("And after that?") && $0.last == "Turn: discard" }
        try await called("sent by itself", ["ask:And after that?"])
        let turns = await desktop.turns
        try expect(turns.map(\.question) == ["How far is the moon?", "How far is the sun?"], "what went along: \(turns)")
        try await shows("answer") { $0.contains("Mars is next, then Jupiter. More?") }
    }

    await test("nobody saying more ends it without a word, and it does not listen again") {
        await responder.command("T 6000")
        try await shows("listening for more") { $0[1] == "ASK - LISTENING" }
        let before = await microphone.begun
        await microphone.nobody()
        try await shows("the answer, to be read") { $0[1] == "ASK" && $0.contains("Mars is next, then Jupiter. More?") && $0.last == "Press: speak - hold: new topic" }
        await responder.command("T 20000")
        try await Task.sleep(for: .milliseconds(300))
        try expect(await microphone.begun == before, "it listened again")
        // The display may have gone dark meanwhile.
        await wearer("wake")
    }

    await test("in a conversation a question goes by itself also where a press is asked for, and a turn stops it") {
        await bridge.setSendAfter(nil)
        // Out with two turns and in again: the conversation is still there. (Holding the crown would begin a new one.)
        await wearer("up", "up")
        try await shows("left") { $0[0] != "Dashboard Ask" }
        await wearer("press")
        try await shows("ask") { $0[0] == "Dashboard Ask" }
        try await say("Not this.")
        try await shows("heard") { $0.contains("Not this.") && $0.last == "Turn: discard" }
        await wearer("down")
        try await shows("discarded") { !$0.contains("Not this.") }
        try await Task.sleep(for: .milliseconds(1000))
        try await called("nothing sent", [])
        try await say("Is there water?")
        try await called("asked", ["ask:Is there water?"])
        try expect(await desktop.turns.count == 3, "the turns before it")
        try await shows("answer") { $0.contains("Is there water?") && $0.contains("Mars is next, then Jupiter. More?") }
    }

    await test("holding the crown begins a new topic") {
        await responder.command("T 100")
        await wearer("long")
        try await shows("listening afresh") { $0.contains("Listening...") }
        try expect(talk.turns(at: Date()).isEmpty, "the turns before are still there")
        await bridge.setSendAfter(.milliseconds(700))
        await microphone.setSaid("Who wrote Dune?")
        await spoken()
        try await called("asked", ["ask:Who wrote Dune?"])
        try expect(await desktop.turns.isEmpty, "the old topic went along")
        try await shows("answer") { $0.contains("Who wrote Dune?") && $0.contains("Mars is next, then Jupiter. More?") }
    }

    await test("the relay's older answer does not take the place of the one just given") {
        var feed = await desktop.feed
        (feed.lastQuestion, feed.lastAnswer, feed.lastAt) = ("An old one?", "Old.", "2026-01-05T10:00:00Z")
        await desktop.setFeed(feed)
        bridge.post(.fetch)
        try await shows("the feed's") { $0.contains("Old.") }
        await desktop.setAnswer("Frank Herbert.")
        try await say("Who wrote it?")
        try await shows("answer") { $0.contains("Frank Herbert.") }
        bridge.post(.fetch)
        try await quiet()
        try await shows("still the answer") { $0.contains("Frank Herbert.") }
        _ = await desktop.takeCalls()
    }

    await test("while an answer is waited for the page says so, and why when none comes") {
        await desktop.setAnswer("", fails: "Can't reach your relay.")
        try await say("Is it long?")
        try await shows("reason") { $0[1] == "ASK" && $0.contains("Can't reach your relay.") }
        // Then the last answer again.
        try await shows("the one before") { $0.contains("Old.") }
        await desktop.setAnswer("Never.", mute: true)
        try await say("Is it good?")
        try await shows("thinking") { $0.contains("Is it good?") && $0.contains("Thinking...") && $0.last == "Turn: cancel" }
        try await shows("given up") { $0.contains("No answer came. Press to ask again.") }
        try await shows("the one before") { $0.contains("Old.") }
        // Called off with a turn: what comes of it later is not shown.
        try await say("Is it old?")
        try await shows("thinking") { $0.contains("Thinking...") }
        await wearer("down")
        try await shows("called off") { $0[1] == "ASK" && !$0.contains("Thinking...") }
        _ = await desktop.takeCalls()
    }

    await test("each thing that goes wrong with a press is said on the page") {
        await wearer("press")
        try await shows("listening") { $0.contains("Listening...") }
        await microphone.nobody()
        try await shows("nobody") { $0.contains("I heard nobody speak. Press to try again.") }
        try await say("")
        try await shows("no words") { $0.contains("Couldn't make out the words. Press to try again.") }
        try await called("nothing asked", [])
        // As it was found.
        await desktop.setAnswer("Two things: standup at 10 and the roadmap review at 4.")
        var feed = await desktop.feed
        (feed.lastQuestion, feed.lastAnswer, feed.lastAt) = (nil, nil, nil)
        await desktop.setFeed(feed)
        await bridge.setSendAfter(nil)
        try await Task.sleep(for: .milliseconds(600))
        bridge.post(.fetch)
        try await shows("nothing asked yet") { $0.contains("Ask a question out loud.") }
    }
}
