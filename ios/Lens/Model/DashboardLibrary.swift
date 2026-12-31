import Foundation
import Observation
import UniformTypeIdentifiers

/// The owner's own dashboards: what the creator page asks for, answered. Everything stays on this
/// phone; a file leaves it only through the share sheet.
@MainActor @Observable
final class DashboardLibrary {
    static let shared = DashboardLibrary()
    nonisolated static let fileType = UTType(filenameExtension: "iodash") ?? .json

    /// A file was opened from outside Lens: show the page.
    var showPage = false
    /// What that file holds, until the page has taken it.
    var waiting: String?
    var problem: String?
    /// A file ready for the share sheet.
    var sharing: URL?
    /// The data card being set up, counted from 0.
    var card: Int?
    /// The page asked for a file to be chosen.
    var choosing = false

    @ObservationIgnored private let glasses = GlassesDashboards.shared
    @ObservationIgnored private var chosen: CheckedContinuation<String?, any Error>?
    @ObservationIgnored private let files = Result { try DashboardFiles(folder: URL.applicationSupportDirectory.appending(path: "Dashboards", directoryHint: .isDirectory)) }

    var line: String {
        let names = ((try? files.get())?.list() ?? []).map(\.name)
        return names.isEmpty ? "Design your own home page" : names.joined(separator: ", ")
    }

    /// Take in a file opened from Files or the share sheet.
    func open(_ url: URL) {
        do { waiting = try DashboardFiles.take(url) } catch { problem = error.localizedDescription }
        // iOS copies a shared file into Lens's Inbox, and it is Lens that has to clear it away.
        if url.deletingLastPathComponent().lastPathComponent == "Inbox" { try? FileManager.default.removeItem(at: url) }
        showPage = true
    }

    /// The person chose a file, or none.
    func choose(_ result: Result<URL, any Error>?) {
        choosing = false
        guard let chosen else { return }
        self.chosen = nil
        chosen.resume(with: Result { try result.map { try DashboardFiles.take($0.get()) } })
    }

    func shared() {
        if let sharing { try? FileManager.default.removeItem(at: sharing.deletingLastPathComponent()) }
        sharing = nil
    }

    /// One message from the page. creator/FORMAT.md lists them.
    func answer(_ ask: [String: Any]) async throws -> Any? {
        let files = try files.get()
        func text(_ key: String) throws -> String {
            guard let value = ask[key] as? String else { throw DashboardFiles.Problem(words: "The page sent something Lens does not know.") }
            return value
        }
        switch try text("do") {
        case "ready": return ["preview": glasses.canPreview]
        case "list": return files.list().map { ["id": $0.id, "name": $0.name, "text": $0.text] }
        case "load": return try files.load(text("id"))
        case "save": return try files.save(ask["id"] as? String, text: text("text"))
        case "delete": try files.delete(text("id"))
        case "rename": try files.rename(text("id"), to: text("name"))
        case "draft": try files.keep(draft: text("text"))
        case "getDraft": return files.draft
        case "data":
            guard let number = ask["card"] as? Int, (1...DataCards.count).contains(number) else { throw DashboardFiles.Problem(words: "The page asked for something Lens does not know.") }
            card = number - 1
        case "import":
            choose(nil)
            let picked: String? = try await withCheckedThrowingContinuation { chosen = $0; choosing = true }
            return picked
        case "share":
            let words = try text("text")
            guard words.utf8.count <= DashboardFiles.maxFileBytes else { throw DashboardFiles.Problem(words: "It is too large to share.") }
            shared()
            let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString, directoryHint: .isDirectory)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let name = try text("name")
            let file = folder.appending(path: DashboardFiles.fileName(name.hasSuffix(".iodash") ? String(name.dropLast(7)) : name), directoryHint: .notDirectory)
            try Data(words.utf8).write(to: file, options: .atomic)
            sharing = file
        case "send":
            let layout = try DashboardFiles.layout(text("bytes"))
            // A place is chosen in a sheet, which also says how it went; without a word it was closed.
            do { return ["shown": try await glasses.send(layout, name: text("name")), "message": ""] } catch { return ["shown": false, "message": error.localizedDescription] }
        case "preview":
            let layout = try DashboardFiles.layout(text("bytes"))
            do { try await glasses.preview(layout, page: ask["page"] as? Int ?? 0) } catch { return ["shown": false, "message": error.localizedDescription] }
            return ["shown": true, "message": ""]
        default: throw DashboardFiles.Problem(words: "The page asked for something Lens does not know.")
        }
        return nil
    }

    // MARK: Today

    /// Today as Lens knows it, for trying a dashboard on: from this phone, and from the owner's own
    /// desktop as the glasses get it. It goes into the page in this app and nowhere else.
    func today() async -> [String: Any] {
        var day: [String: Any] = [:]
        let now = Date(), calendar = Calendar.current
        func minute(_ date: Date) -> Int { calendar.component(.hour, from: date) * 60 + calendar.component(.minute, from: date) }
        func date(_ iso: String) -> Date? { ISO8601DateFormatter().date(from: iso) ?? ISO8601DateFormatter.relay.date(from: iso) }
        day["now"] = minute(now)
        day["date"] = now.formatted(Date.FormatStyle(locale: Locale(identifier: "en_GB")).weekday(.abbreviated).day().month(.abbreviated)).replacingOccurrences(of: ",", with: "")
        if let battery = GlassesLink.shared.battery { day["bat"] = battery }

        day["data"] = DataCards.shared.shown.map { $0 ?? NSNull() as Any }

        let feed = DashboardFeed.shared.shown
        if let battery = feed?.phoneBattery { day["phoneBat"] = battery }
        if let weather = feed?.weather {
            day["wx"] = [Self.icon(weather.symbol), weather.temperature, weather.condition.lowercased()] as [Any]
            if let bars = weather.rainBars { day["rain"] = bars }
            if let place = weather.place { day["place"] = place }
            if let sunset = weather.sunset.flatMap({ GlassesWire.minute($0) }) { day["sunset"] = sunset }
        }
        day["events"] = (feed?.events ?? []).compactMap { event -> [String: Any]? in
            guard !event.allDay, let start = date(event.start), calendar.isDate(start, inSameDayAs: now),
                  let end = date(event.end) else { return nil }
            return ["t": minute(start), "end": calendar.isDate(end, inSameDayAs: now) ? minute(end) : 1439, "title": event.title]
        }

        guard let brain = Brain.current else { return day }
        async let glance = try? brain.glance()
        async let agents = try? brain.agents()
        let lists = await DayKeeper.shared.today()
        if let glance = await glance.map({ lists?.over($0) ?? $0 }) {
            day["todos"] = (glance.todos ?? []).map { ["title": $0.title, "due": ($0.dueShort ?? "").replacingOccurrences(of: "overdue", with: "late"), "late": $0.dueShort?.hasPrefix("overdue") == true] as [String: Any] }
            if let title = glance.nextReminder, !title.isEmpty { day["rem"] = ["title": title] }
            if let card = glance.lastAnswer { day["card"] = card }
        }
        day["agents"] = (await agents ?? []).map { ["title": $0.name, "state": ["blocked": "needs you", "working": "working", "done": "done"][$0.status ?? ""] ?? "idle"] }
        return day
    }

    /// Apple's picture of the weather as one of the glasses' own.
    private static func icon(_ symbol: String) -> String {
        for (part, icon) in [("rain", "rain"), ("drizzle", "rain"), ("bolt", "rain"), ("snow", "snow"), ("sleet", "snow"), ("hail", "snow"),
                             ("cloud.sun", "partly"), ("cloud.moon", "partly"), ("cloud", "cloud"), ("fog", "cloud"), ("moon", "moon"), ("sun", "sun")] where symbol.contains(part) { return icon }
        return "cloud"
    }
}
