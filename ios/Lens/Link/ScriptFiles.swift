import Foundation

/// What the owner wrote for the teleprompter, one file each, on this iPhone and in no backup of it.
struct ScriptFiles: Sendable {
    struct Script: Codable, Sendable, Equatable, Identifiable {
        var id = UUID()
        var name: String
        var text: String
        var changed = Date()
        /// Where it went on the glasses, and the checksum it had there: sent again, it goes to the
        /// same place if that still holds it.
        var slot: Int?
        var sent: UInt32?
        /// The glasses go along with the wearer's voice; and the language it is read in ("en-US"), nil for the one Lens takes it for.
        var follow: Bool?
        var language: String?
        /// Followed one line at a time, and not on the scrolling page.
        var lines: Bool?
    }

    static let maxFiles = 200, maxLetters = SharedScript.mostLetters
    let folder: URL

    init(folder: URL) throws {
        self.folder = folder
        try KeptFolder.make(folder)
    }

    private func file(_ id: UUID) -> URL { folder.appending(path: id.uuidString + ".script", directoryHint: .notDirectory) }

    /// The last changed first. A file that is not a script is passed over, not removed.
    func list() -> [Script] {
        let files = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
        return files.filter { $0.pathExtension == "script" }
            .compactMap { try? JSONDecoder().decode(Script.self, from: Data(contentsOf: $0)) }
            .sorted { $0.changed > $1.changed }
    }

    func save(_ script: Script) throws {
        guard script.text.count <= Self.maxLetters else { throw DashboardFiles.Problem(words: "It is too long for a script.") }
        if !FileManager.default.fileExists(atPath: file(script.id).path), list().count >= Self.maxFiles {
            throw DashboardFiles.Problem(words: "Lens keeps \(Self.maxFiles) scripts. Delete one first.")
        }
        try JSONEncoder().encode(script).write(to: file(script.id), options: KeptFolder.writing)
    }

    func delete(_ id: UUID) throws {
        if FileManager.default.fileExists(atPath: file(id).path) { try FileManager.default.removeItem(at: file(id)) }
    }

    /// A name for words that came without one: how they begin.
    static func name(for text: String) -> String {
        let line = text.split(whereSeparator: \.isNewline).first { !$0.allSatisfy(\.isWhitespace) } ?? ""
        var name = ""
        for word in line.split(separator: " ") {
            let next = name.isEmpty ? String(word) : name + " " + word
            if next.utf8.count > 30 { break }
            name = next
        }
        return name.isEmpty ? "Script" : name
    }
}
