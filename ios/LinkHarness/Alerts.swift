import Foundation

/// The phone's notifications on the glasses: the rules Lens sets, against the firmware's own
/// shell, and the history as the wearer reads it.
@MainActor func alertTests() async {
    @MainActor func told(_ command: String) async -> String {
        let line = await responder.command(command).first { $0.hasPrefix(command.prefix(2)) } ?? ""
        let hex = Array(line.dropFirst(2))
        return String(decoding: stride(from: 0, to: hex.count - 1, by: 2).compactMap { UInt8(String(hex[$0...$0 + 1]), radix: 16) }, as: UTF8.self)
    }
    /// Something happens to a notification on the phone. Returns the banner that shows, "7000 Messages: Jo: Hello".
    @MainActor func phone(_ what: String) async -> String { await told("A " + what) }
    /// Long enough for a banner to go.
    @MainActor func later() async { await responder.command("T 12000") }
    var choice = NotifyApps.Choice()
    choice.on = true
    bridge.post(.notify(NotifyApps.rows(choice)))
    try? await Task.sleep(for: .milliseconds(300))
    // Nothing on: no meeting recorded, none in the calendar.
    let (mode, agenda) = (await told("F 21"), await told("F 30"))
    try? await session.put(.mode, "")
    try? await session.put(.agenda, "")
    await wearer("home")

    await test("the rules for alerts are read, set and read back, and older firmware does not answer") {
        let first = try await session.alertRules()
        try expect(first.rules == AlertRules() && first.head != nil, "as they come: \(first)")
        var rules = AlertRules()
        rules.showSeconds = 10
        rules.holdFor = [.meeting, .mirror]
        rules.letCalls = true
        (rules.quiet, rules.quietFrom, rules.quietTo) = (true, 22 * 60 + 30, 7 * 60)
        rules.look = .untilDismissed
        try expect(AlertRules.message(rules) == Data([1, 0x0C, 1, 1, 10, 9, 1, 1, 0x46, 0x05, 0xA4, 0x01, 255]), "the bytes")
        let set = try await session.alertRules(rules)
        let back = try await session.alertRules()
        try expect(set.rules == rules && back.rules == rules, "\(set), then \(back)")
        try expect(try await session.alertRules(AlertRules()).rules == AlertRules(), "not put back")

        var shown = AlertRulesShown()
        do {
            _ = try await session.alertRules(patience: .milliseconds(300), tag: 0x7E)
            throw Failed(message: "tag 0x7E was answered")
        } catch is RNLink.Failure { shown.unknown() }
        try expect(shown.has == false && shown.rules == nil, "\(shown)")
        // Two quick changes: the answer to the first does not undo the second.
        shown.connected()
        shown.answered(AlertRules(), turn: shown.turn)
        shown.changing(rules)
        let early = shown.turn
        var second = rules
        second.showSeconds = 5
        shown.changing(second)
        shown.answered(rules, turn: early)
        try expect(shown.rules == second, "\(shown)")
        shown.failed(turn: shown.turn)
        try expect(shown.rules == rules, "\(shown)")
    }

    await test("the angle set from where the wearer looks is a little below it, and never straight ahead") {
        try expect(AlertRules.wakeAngle(lookingUp: 25.4) == 23 && AlertRules.wakeAngle(lookingUp: 80) == 58, "up")
        try expect(AlertRules.wakeAngle(lookingUp: 6) == nil && AlertRules.wakeAngle(lookingUp: -20) == nil, "ahead or down")
    }

    await test("an alert is held or shown as the rules say, and is in the history either way") {
        var rules = AlertRules()
        rules.showSeconds = 5
        rules.holdFor = [.meeting]
        rules.letCalls = true
        _ = try await session.alertRules(rules)
        try await shows("the four apps") { $0[0].contains(" notify=4 ") }
        let first = await phone("new 1 4 com.apple.MobileSMS|Jo|Hello||Clear")
        try expect(first == "5000 Messages: Jo: Hello", "\(first); mode \(await told("F 21")), agenda \(await told("F 30")), \(await responder.screen())")
        await later()
        try await session.put(.mode, "REC 3m - Standup")
        let held = await phone("new 2 4 com.apple.MobileSMS|Priya|Where are you?||Clear")
        let call = await phone("new 3 1 com.apple.mobilephone|Dana|Incoming call|Answer|Decline")
        try expect(held == "" && call == "5000 Phone: Dana: Incoming call", "\(held), \(call)")
        // The call is over on the phone: its banner and its entry go.
        try expect(await phone("gone 3 1 com.apple.mobilephone") == "", "still showing")
        _ = await phone("new 4 4 com.example.game|Game|Come back||")
        await later()
        await wearer("more", "press")
        var words = await responder.screen()
        try expect(words[1].hasPrefix("NOTIFICATIONS - 2") && words[2].hasPrefix("> Messages - Priya"), "\(words)")
        // "Reply" comes first: see `replyTests`.
        await wearer("press", "down", "down")
        words = await responder.screen()
        try expect(words.contains("Where are you?") && words.contains("Back  Reply  [Clear]  Remove from the list"), "\(words)")
        await wearer("press")
        words = await responder.screen()
        try expect(words.contains("Sent to the phone: Clear"), "\(words)")
        // The phone clears it, which is how the glasses hear that it was done.
        _ = await phone("gone 2 4 com.apple.MobileSMS")
        await responder.command("T 100")
        words = await responder.screen()
        try expect(words[1].hasPrefix("NOTIFICATIONS - 1") && words[2].hasPrefix("> Messages - Jo"), "\(words)")
        await wearer("long")
        words = await responder.screen()
        try expect(words[1].hasPrefix("NOTIFICATIONS - 0"), "not cleared: \(words)")
        await wearer("home")
    }

    _ = try? await session.alertRules(AlertRules())
    bridge.post(.notify([]))
    try? await session.put(.mode, mode)
    try? await session.put(.agenda, agenda)
    try? await Task.sleep(for: .milliseconds(300))
}
