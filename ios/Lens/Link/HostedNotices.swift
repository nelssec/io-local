import Foundation
import Observation

/// One notice an app has left with Lens: a few words to show at a time, or when the glasses come back.
struct HostedNotice: Codable, Sendable, Equatable {
    var app: String
    /// The app's own name: it stands over the words, so that nothing can pass for a message from somebody else.
    var name: String
    var text: String
    /// When to show it, or nil: when the glasses are connected again after some time away.
    var at: Date?
}

/// Notices of hosted apps that are shown when the app is closed. No code of an app runs for one: it is words and a time, left
/// here while the app was open, and Lens does the rest. An app may do this only after the owner has switched it on for it.
@MainActor @Observable
final class HostedNotices {
    static let textBytes = 80
    /// How far ahead one may be set.
    static let furthest: TimeInterval = 7 * 86_400
    /// Shown in an hour at most, of all apps together. What is over that is dropped, not kept for later.
    static let anHour = 6
    /// One whose time went by with the glasses away is shown when they are back, up to this late.
    static let late: TimeInterval = 3600
    /// A shorter drop of the link is not having been away.
    static let away: TimeInterval = 300

    private struct Kept: Codable, Equatable {
        var waiting: [String: HostedNotice] = [:]
        var shown: [Date] = []
        var down: Date?
    }

    private struct Ask: Decodable {
        var text: String
        /// Milliseconds since 1970, as JavaScript counts.
        var at: Double?
    }

    private var kept: Kept
    private(set) var connectedNow = false
    @ObservationIgnored private var alarm: Task<Void, Never>?
    @ObservationIgnored private let key: String
    @ObservationIgnored private let defaults: UserDefaults
    @ObservationIgnored private let now: @Sendable () -> Date
    @ObservationIgnored private let show: @MainActor (HostedNotice) -> Void

    init(key: String = "hostedAppsNotices", defaults: UserDefaults = .standard, now: @escaping @Sendable () -> Date = { Date() }, show: @escaping @MainActor (HostedNotice) -> Void) {
        (self.key, self.defaults, self.now, self.show) = (key, defaults, now, show)
        kept = defaults.data(forKey: key).flatMap { try? JSONDecoder().decode(Kept.self, from: $0) } ?? Kept()
    }

    private func save(_ new: Kept) {
        guard new != kept else { return }
        kept = new
        defaults.set(try? JSONEncoder().encode(new), forKey: key)
    }

    func waiting(_ app: String) -> HostedNotice? { kept.waiting[app] }

    /// What an app asked for, as JSON, or nothing to take its notice back. It has one: the next takes the place of the last.
    /// Returns nothing, or what is wrong, behind a "!" as every answer to an app.
    func ask(_ app: String, name: String, _ json: String) -> String {
        guard !json.isEmpty else {
            cancel(app)
            return ""
        }
        guard let ask = try? JSONDecoder().decode(Ask.self, from: Data(json.utf8)) else { return "!That notice cannot be read." }
        let text = GlassesWire.text(ask.text, bytes: Self.textBytes)
        guard !text.isEmpty else { return "!A notice needs words." }
        var at: Date?
        if let ms = ask.at {
            let ahead = ms / 1000 - now().timeIntervalSince1970
            guard ms.isFinite, ahead > -60, ahead <= Self.furthest else { return "!A notice is set for a time in the next seven days." }
            at = Date(timeIntervalSince1970: ms / 1000)
        }
        var new = kept
        new.waiting[app] = HostedNotice(app: app, name: name, text: text, at: at)
        save(new)
        turn()
        return ""
    }

    func cancel(_ app: String) {
        var new = kept
        new.waiting[app] = nil
        save(new)
        arm()
    }

    /// Only these apps are there, and may leave notices.
    func keepOnly(_ apps: Set<String>) {
        var new = kept
        new.waiting = new.waiting.filter { apps.contains($0.key) }
        save(new)
        arm()
    }

    func connected() {
        connectedNow = true
        // Nothing is known of when they were last here after a first start: that counts as long ago.
        let back = kept.down.map { abs(now().timeIntervalSince($0)) >= Self.away } ?? true
        var new = kept
        new.down = nil
        save(new)
        turn(back: back)
    }

    func disconnected() {
        guard connectedNow else { return }
        connectedNow = false
        var new = kept
        new.down = now()
        save(new)
        arm()
    }

    /// Show what is due, and set the clock for the next one.
    func turn(back: Bool = false) {
        guard connectedNow else { return }
        let time = now()
        var new = kept, due: [HostedNotice] = []
        new.shown = new.shown.filter { $0 <= time && time.timeIntervalSince($0) < 3600 }
        for one in kept.waiting.values.sorted(by: { ($0.at ?? .distantPast, $0.app) < ($1.at ?? .distantPast, $1.app) }) {
            if let at = one.at { guard at <= time else { continue } } else { guard back else { continue } }
            new.waiting[one.app] = nil
            if let at = one.at, time.timeIntervalSince(at) > Self.late {
                LinkJournal.note("app \(one.app): a notice was over an hour late, and was not shown")
            } else if new.shown.count >= Self.anHour {
                LinkJournal.note("app \(one.app): a notice was not shown, there were \(Self.anHour) in the last hour")
            } else {
                new.shown.append(time)
                due.append(one)
            }
        }
        // Written down before it is shown: a Lens that ends in between does not show it twice.
        save(new)
        for one in due {
            LinkJournal.note("app \(one.app): a notice was shown")
            show(one)
        }
        arm()
    }

    /// One sleep until the next is due. Nothing runs while none is waiting, or while the glasses are away.
    private func arm() {
        alarm?.cancel()
        alarm = nil
        guard connectedNow, let next = kept.waiting.values.compactMap(\.at).min() else { return }
        let wait = max(0.05, next.timeIntervalSince(now()))
        alarm = Task { [weak self] in
            try? await Task.sleep(for: .seconds(wait))
            if !Task.isCancelled { self?.turn() }
        }
    }
}
