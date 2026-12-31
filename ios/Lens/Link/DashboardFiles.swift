import Foundation

/// The dashboards the owner made, one file each. The format is in creator/FORMAT.md; the page
/// checks it in full on every change. Here is only what keeps the folder and the link sound.
struct DashboardFiles: Sendable {
    struct Problem: LocalizedError, Equatable {
        var words: String
        var errorDescription: String? { words }
    }
    struct Saved: Equatable, Sendable { var id: String, name: String, text: String }

    /// The same limits as `LIMITS` in creator/layout.mjs.
    static let maxFileBytes = 32_768, maxLayoutBytes = 1984, maxName = 20, version = 3
    static let maxFiles = 200

    let folder: URL

    init(folder: URL) throws {
        self.folder = folder
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    /// Where a dashboard lies. An id is one Lens gave, so nothing in it can lead anywhere else.
    private func file(_ id: String) throws -> URL {
        guard let id = UUID(uuidString: id) else { throw Problem(words: "There is no such dashboard.") }
        return folder.appending(path: id.uuidString + ".iodash", directoryHint: .notDirectory)
    }

    /// By name. A file that is not a dashboard is passed over, not removed.
    func list() -> [Saved] {
        let files = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
        return files.filter { $0.pathExtension == "iodash" }.compactMap { url -> Saved? in
            let id = url.deletingPathExtension().lastPathComponent
            guard UUID(uuidString: id) != nil, let text = try? Self.read(url), let name = try? Self.name(of: text) else { return nil }
            return Saved(id: id, name: name, text: text)
        }.sorted { ($0.name.lowercased(), $0.id) < ($1.name.lowercased(), $1.id) }
    }

    func load(_ id: String) throws -> String { try Self.read(file(id)) }

    /// Keep a dashboard, as a new one when it has no id yet. Returns its id.
    func save(_ id: String?, text: String) throws -> String {
        _ = try Self.name(of: text)
        let id = try id ?? { () throws -> String in
            guard list().count < Self.maxFiles else { throw Problem(words: "Lens keeps \(Self.maxFiles) dashboards. Delete one first.") }
            return UUID().uuidString
        }()
        try Data(text.utf8).write(to: file(id), options: .atomic)
        return id
    }

    func delete(_ id: String) throws {
        let url = try file(id)
        if FileManager.default.fileExists(atPath: url.path) { try FileManager.default.removeItem(at: url) }
    }

    func rename(_ id: String, to name: String) throws {
        guard Self.isName(name) else { throw Problem(words: "A name has 1 to \(Self.maxName) plain letters.") }
        guard var layout = try JSONSerialization.jsonObject(with: Data(load(id).utf8)) as? [String: Any] else { throw Self.noDashboard }
        layout["name"] = name
        let data = try JSONSerialization.data(withJSONObject: layout, options: [.sortedKeys, .withoutEscapingSlashes])
        _ = try save(id, text: String(decoding: data, as: UTF8.self))
    }

    /// What was on the table when the page was last open, saved or not.
    private var draftFile: URL { folder.appending(path: "draft.json", directoryHint: .notDirectory) }
    var draft: String? { try? Self.read(draftFile, most: Self.maxFileBytes * 3) }
    func keep(draft: String) throws {
        guard draft.utf8.count <= Self.maxFileBytes * 3 else { throw Self.tooLarge }
        try Data(draft.utf8).write(to: draftFile, options: .atomic)
    }

    // MARK: What comes from outside

    private static let tooLarge = Problem(words: "The file is too large for a dashboard.")
    private static let noDashboard = Problem(words: "This is not a dashboard file.")

    /// A file's text. Its size is looked at before it is read.
    static func read(_ url: URL, most: Int = maxFileBytes) throws -> String {
        let facts = try url.resourceValues(forKeys: [.fileSizeKey, .isRegularFileKey])
        guard facts.isRegularFile == true else { throw noDashboard }
        guard (facts.fileSize ?? .max) <= most else { throw tooLarge }
        let data = try Data(contentsOf: url)
        guard data.count <= most else { throw tooLarge }
        guard let text = String(data: data, encoding: .utf8) else { throw noDashboard }
        return text
    }

    /// Take a file in from Files, a mail or a message: read, looked over and given back as text.
    static func take(_ url: URL) throws -> String {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let text = try read(url)
        _ = try look(text)
        return text
    }

    /// The outline of a dashboard file; the page reads the rest, and holds every value to its limits.
    private static func look(_ text: String) throws -> [String: Any] {
        guard text.utf8.count <= maxFileBytes else { throw tooLarge }
        guard let layout = try? JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any],
              let format = layout["format"] as? Int, format >= 1, layout["pages"] is [String: Any] else { throw noDashboard }
        guard format <= version else { throw Problem(words: "This file is from a newer version. Update Lens to open it.") }
        return layout
    }

    private static func name(of text: String) throws -> String {
        guard let name = try look(text)["name"] as? String, isName(name) else { throw noDashboard }
        return name
    }

    static func isName(_ name: String) -> Bool {
        (1...maxName).contains(name.utf8.count) && name.utf8.allSatisfy { (0x20...0x7e).contains($0) } && name.contains { $0 != " " }
    }

    /// A name for a shared file: letters, digits, spaces and dashes only, so it is never a path.
    static func fileName(_ name: String) -> String {
        let plain = name.unicodeScalars.filter { ("a"..."z").contains($0) || ("A"..."Z").contains($0) || ("0"..."9").contains($0) || $0 == " " || $0 == "-" }
        let words = String(String.UnicodeScalarView(plain)).trimmingCharacters(in: .whitespaces).prefix(40)
        return (words.isEmpty ? "dashboard" : String(words)) + ".iodash"
    }

    /// The bytes for the glasses, looked over once more before they go: the header, and that the
    /// length is what the header says. The glasses check all of it again.
    static func layout(_ base64: String) throws -> Data {
        guard base64.utf8.count <= maxLayoutBytes * 2, let data = Data(base64Encoded: base64) else { throw noDashboard }
        let b = [UInt8](data)
        guard (32...maxLayoutBytes).contains(b.count), b[0] == 0x44, b[1] == 0x4C, (1...version).contains(Int(b[2])), b[3] == 0,
              b.count == 32 + 4 * Int(b[4]) + 16 * Int(b[5]) + 8 * Int(b[6]) + (Int(b[8]) | Int(b[9]) << 8) else { throw noDashboard }
        return data
    }
}

/// What can put a dashboard on the glasses: `DashboardDesk` over a connection. Without one, or
/// with firmware that has no such dashboards, `NoCustomDashboards`.
protocol DashboardGlasses: Sendable {
    /// Whether what is drawn on the phone can be shown at once, without being kept.
    func canPreview() async -> Bool
    /// Show it now, and keep nothing. The page sends one at a time, a few a second at most.
    func preview(_ layout: Data) async throws
    /// Keep it on the glasses and use it as their home page.
    func use(_ layout: Data, name: String) async throws
}

struct NoCustomDashboards: DashboardGlasses {
    static let words = "The glasses cannot show custom dashboards yet. This needs a firmware update."
    func canPreview() async -> Bool { false }
    func preview(_ layout: Data) async throws { throw DashboardFiles.Problem(words: Self.words) }
    func use(_ layout: Data, name: String) async throws { throw DashboardFiles.Problem(words: Self.words) }
}
