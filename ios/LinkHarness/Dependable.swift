import Foundation

/// Settings saved from another firmware (`SavedSettings`), when to start the link again (`LinkPower`), the one notification
/// (`LostGlassesRule`), why Lens was started (`LaunchNote`), and the journal's way to the relay (`LinkJournal`).
@MainActor func dependableTests(_ session: GlassesSession) async {
    await test("settings saved from a firmware with fewer or more of them are put back as far as both know them") {
        let now = try await session.readSettings()
        try expect(now.count == 14, "\(now.count)")
        // Saved from the firmware before the picture could be moved: twelve bytes.
        var old = Data(now.prefix(12))
        old[3] = 2
        old[4] = 77
        old[8] = 41
        guard let up = SavedSettings.restored(old, onto: now) else { throw Failed(message: "nothing to put back") }
        try expect(up.count == 14 && up.prefix(12) == old && up.suffix(2) == now.suffix(2), "\([UInt8](up))")
        // The glasses take it, and keep their own value for what was never saved.
        try expect(try await session.writeSettings(up) == up, "not taken")
        try expect(SavedSettings.restored(old, onto: try await session.readSettings()) == nil, "written a second time for nothing")
        // Saved from a firmware with two settings these glasses do not have.
        let new = Data(now.prefix(12)) + [21, 1, 9, 8]
        guard let down = SavedSettings.restored(new, onto: up) else { throw Failed(message: "nothing to put back") }
        try expect(down == Data(now.prefix(12)) + [21, 1], "\([UInt8](down))")
        try expect(try await session.writeSettings(down) == down, "not taken")
        // A change made meanwhile does not lose those two; the newer firmware gets them back.
        let saved = SavedSettings.kept(down, over: new)
        try expect(saved == down + [9, 8] && SavedSettings.restored(saved, onto: down + [0, 0]) == saved, "\([UInt8](saved))")
        try expect(SavedSettings.kept(now, over: old) == now && SavedSettings.kept(now, over: nil) == now, "an older, shorter one was kept")
        // The same length, as before; and nothing that is not such a record is ever written.
        try expect(SavedSettings.restored(down, onto: now) == down && SavedSettings.restored(now, onto: now) == nil, "the same length")
        try expect(SavedSettings.restored(Data([1, 7, 3, 3]), onto: now) == nil && SavedSettings.restored(Data(), onto: now) == nil && SavedSettings.restored(old, onto: Data()) == nil, "another record")
        _ = try await session.writeSettings(now)
    }

    await test("a link waits for Bluetooth and asks again when it is back, and one that had the glasses ends and leaves them asked for") {
        let step = { (radio: LinkPower.Radio, asked: Bool, linked: Bool, patient: Bool) in LinkPower.step(radio, asked: asked, linked: linked, patient: patient) }
        // Looking for the glasses, Bluetooth goes off and comes on.
        try expect(step(.on, false, false, true) == .connect, "at the start")
        try expect(step(.on, true, false, true) == .nothing, "asked twice")
        try expect(step(.off, true, false, true) == .wait(why: "Bluetooth is off."), "gave up")
        try expect(step(.on, false, false, true) == .connect, "not asked for again")
        // iOS starts its Bluetooth afresh, which says nothing on or off.
        for asked in [true, false] {
            guard case .wait = step(.resetting, asked, false, true) else { throw Failed(message: "ended by iOS starting Bluetooth afresh") }
        }
        try expect(step(.unknown, false, false, true) == .nothing, "before iOS has said anything")
        // With the glasses on it the link is over, and they are asked for again.
        for radio in [LinkPower.Radio.off, .resetting] {
            for patient in [true, false] {
                guard case .end(_, keep: true) = step(radio, true, true, patient) else { throw Failed(message: "\(radio) kept a link that is gone") }
            }
        }
        // A job that does not wait is told at once; a refusal ends either.
        try expect(step(.off, false, false, false) == .end(why: "Bluetooth is off.", keep: false), "waited")
        guard case .end(_, keep: false) = step(.unauthorized, false, false, true) else { throw Failed(message: "waits for leave it does not have") }
    }

    await test("lost glasses are told of once a day at most, only if they were open, and not when they come back in time") {
        let noon = Date(timeIntervalSince1970: 1_800_000_000), minute = 60.0, hour = 3600.0
        var rule = LostGlassesRule()
        try expect(rule.down(at: noon) == nil, "never seen open")
        rule.seen(worn: true)
        try expect(rule.down(at: noon) == noon + 15 * minute, "not after fifteen minutes")
        // An update: back within the minute.
        try expect(rule.back(at: noon + 30) && !rule.back(at: noon + 31), "not taken back once")
        try expect(rule.down(at: noon + minute) == noon + 16 * minute, "one that was never shown counted")
        // Lens was ended and started again meanwhile; the link comes and goes with nothing between.
        rule = try JSONDecoder().decode(LostGlassesRule.self, from: JSONEncoder().encode(rule))
        try expect(rule.down(at: noon + 5 * minute) == nil, "a second one beside the first")
        // Shown at 12:16. Back, and lost again the same day: nothing.
        try expect(!rule.back(at: noon + 20 * minute), "taken back after it was shown")
        for later in [30 * minute, 10 * hour, 23 * hour] {
            try expect(rule.down(at: noon + later) == nil, "twice in a day, after \(later) s")
            _ = rule.back(at: noon + later + 10)
        }
        // The next day, folded, and then open.
        rule.seen(worn: false)
        try expect(rule.down(at: noon + 25 * hour) == nil, "folded glasses missed")
        rule.seen(worn: true)
        try expect(rule.down(at: noon + 25 * hour) == noon + 25 * hour + 15 * minute, "not the next day")
    }

    await test("the glasses say whether they are open or folded, and Lens hears it") {
        let opened = session.opened
        let last = Task { () -> [Bool] in
            var said: [Bool] = []
            for await open in opened {
                if said.last != open { said.append(open) }
                if said == [true, false, true] || said == [false, true] { break }
            }
            return said
        }
        await wearer("fold", "unfold")
        let late = Task { try await Task.sleep(for: .seconds(3)); last.cancel() }
        let said = await last.value
        late.cancel()
        try expect(said.last == true && said.contains(false), "\(said)")
    }

    await test("each start of Lens says its version and why, as far as that is known") {
        let last = LaunchNote(version: "1.0 (5)", phoneStarted: 1000)
        let says = { (note: LaunchNote, last: LaunchNote?, why: LaunchNote.Reason) in note.words(after: last, why) }
        try expect(says(last, nil, .init()) == "Lens 1.0 (5) started: opened on the screen", says(last, nil, .init()))
        try expect(says(.init(version: "1.0 (6)", phoneStarted: 1000), last, .init()).contains("first start of this version, after 1.0 (5)"), "an update")
        let again = says(.init(version: "1.0 (5)", phoneStarted: 1001), last, .init(forGlasses: true, background: true))
        try expect(again.contains("by iOS for the glasses") && again.contains("iOS or the user had ended Lens"), again)
        try expect(says(.init(version: "1.0 (5)", phoneStarted: 9000), last, .init(background: true)).contains("in the background, iOS does not say for what; the iPhone was started again"), "a restart")
        let locked = says(.init(version: "1.0 (6)", phoneStarted: 9000), nil, .init(forGlasses: true, unlocked: false))
        try expect(locked == "Lens 1.0 (6) started: by iOS for the glasses; before the first unlock", locked)
    }

    await journalTests()
}

/// A desktop that takes the journal: what came, and what it answers.
private final class JournalDesk: @unchecked Sendable {
    private let lock = NSLock()
    private var batches: [JournalBatch] = []
    private var down = false
    func take(_ batch: JournalBatch) -> Int? {
        lock.withLock {
            batches.append(batch)
            return down ? nil : batch.from + batch.lines.count
        }
    }
    func setDown(_ value: Bool) { lock.withLock { down = value } }
    var all: [JournalBatch] { lock.withLock { batches } }
    /// The lines without their times.
    var words: [[String]] { all.map { $0.lines.map { String($0.split(separator: " ").last ?? "") } } }
    func wait(for count: Int) async throws {
        for _ in 0..<300 where all.count < count { try await Task.sleep(for: .milliseconds(10)) }
        try expect(all.count == count, "\(all.count) batches, not \(count): \(words)")
    }
}

@MainActor private func journalTests() async {
    await test("the journal goes to the desktop in batches of new lines, sooner when something went wrong, and again what did not arrive") {
        let desk = JournalDesk()
        let journal = JournalKeeper(soon: .milliseconds(20), batch: .milliseconds(400))
        journal.deliver { desk.take($0) }
        for word in ["a", "b", "c"] { journal.note(word) }
        try await Task.sleep(for: .milliseconds(150))
        try expect(desk.all.isEmpty, "a line was sent by itself")
        try await desk.wait(for: 1)
        journal.note("d")
        journal.note("e\nf", soon: true)
        try await desk.wait(for: 2)
        try expect(desk.words == [["a", "b", "c"], ["d", "f"]] && desk.all[1].from == 3 && desk.all[1].text.split(separator: "\n").count == 2, "\(desk.words)")
        // Out of reach: the same lines go with the next batch, and those noted since.
        desk.setDown(true)
        journal.note("g", soon: true)
        try await desk.wait(for: 3)
        desk.setDown(false)
        journal.note("h")
        try await desk.wait(for: 4)
        try expect(desk.words.suffix(2) == [["g"], ["g", "h"]] && desk.all[3].from == 5, "\(desk.words)")
        // Nothing new, nothing sent.
        try await Task.sleep(for: .milliseconds(600))
        try expect(desk.all.count == 4, "sent with nothing to say")
        try expect(desk.all[3].whole.split(separator: "\n").count == 7, "the whole of it")
        // More than is held: what is gone is passed over, by its number.
        for at in 0..<(JournalKeeper.most + 10) { journal.note("n\(at)", soon: at == JournalKeeper.most + 9) }
        try await desk.wait(for: 5)
        try expect(desk.all[4].from == 17 && desk.all[4].lines.count == JournalKeeper.most, "from \(desk.all[4].from), \(desk.all[4].lines.count) lines")
    }

    await test("the journal goes on over a restart of Lens where the desktop left off, and takes in what was noted before the first unlock") {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("lens-journal-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: folder) }
        let file = folder.appendingPathComponent("link-journal.txt")
        let desk = JournalDesk()
        func started() -> JournalKeeper {
            let journal = JournalKeeper(soon: .milliseconds(20), batch: .seconds(60))
            journal.keep(at: file)
            journal.deliver { desk.take($0) }
            return journal
        }
        // The file cannot be made yet: lines are held, and nothing goes out under a passing name.
        let locked = started()
        locked.note("early", soon: true)
        try await Task.sleep(for: .milliseconds(100))
        try expect(desk.all.isEmpty, "sent before its file could be read")
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        locked.keep(at: file)
        locked.note("unlocked", soon: true)
        try await desk.wait(for: 1)
        // Ended with one line that never went.
        try await Task.sleep(for: .milliseconds(50))
        locked.note("unsent")
        let next = started()
        next.note("again", soon: true)
        try await desk.wait(for: 2)
        try expect(desk.words == [["early", "unlocked"], ["unsent", "again"]], "\(desk.words)")
        try expect(desk.all[0].journal == desk.all[1].journal && desk.all[1].from == 2, "\(desk.all.map(\.from))")
        // A long run: the file is cut at the next start, and the numbers go on.
        for at in 0..<250 { next.note("n\(at)") }
        next.note("last", soon: true)
        try await desk.wait(for: 3)
        try await Task.sleep(for: .milliseconds(50))
        let third = started()
        third.note("new", soon: true)
        try await desk.wait(for: 4)
        try expect(desk.all[3].from == 255 && desk.words[3] == ["new"], "\(desk.all[3].from) \(desk.words[3])")
        // The file of a Lens that sent the whole each time: the desktop has those lines.
        let old = folder.appendingPathComponent("old.txt")
        try "6:40:12 PM one\n6:40:13 PM two\n".write(to: old, atomically: true, encoding: .utf8)
        let after = JournalKeeper(soon: .milliseconds(20), batch: .seconds(60))
        after.keep(at: old)
        after.deliver { desk.take($0) }
        after.note("three", soon: true)
        try await desk.wait(for: 5)
        try expect(desk.words[4] == ["three"] && desk.all[4].from == 2 && desk.all[4].journal != desk.all[0].journal, "\(desk.words[4])")
    }
}
