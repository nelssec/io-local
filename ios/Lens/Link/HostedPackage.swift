import Compression
import CryptoKit
import Foundation

/// An app in a file: a ZIP laid out as RayNeo's `.rpk` is (`manifest.json`, `main.js`, `res/`).
/// It is read in memory and only ever by name; nothing in it is written out as a file, so a name
/// that points somewhere else has nowhere to point to, and is refused all the same.
struct HostedPackage: Sendable, Equatable {
    struct Problem: LocalizedError, Equatable {
        let words: String
        var errorDescription: String? { words }
    }

    enum Signer: Sendable, Equatable {
        case none
        /// The files are the ones this key signed. Whose key it is, nothing here can say.
        case key(String)

        var words: String {
            switch self {
            case .none: "Not signed"
            case .key(let id): "Signed by key \(id.prefix(12))"
            }
        }
    }

    static let maxFileBytes = 4 * 1024 * 1024
    static let maxUnpackedBytes = 8 * 1024 * 1024
    static let maxEntries = 256
    static let maxScriptBytes = 2 * 1024 * 1024
    static let maxManifestBytes = 16 * 1024

    /// `dev.example.thing`: also what the app is kept and approved under.
    let id: String
    let name: String
    let version: String
    /// Hosts the manifest names, as they are compared. Ones always refused are not among them.
    let hosts: [String]
    /// Hosts it names that are always refused, to show.
    let refusedHosts: [String]
    /// Those of them that are only addresses at home, or on a Tailscale, in the wrong place: the owner is to type such a one.
    let homeRefused: [String]
    static let homeWords = "An app cannot name a home address. Add a field of kind address, and the person types it."
    /// Addresses on the home network the manifest names. Others come from its settings.
    let homes: [HostedHome]
    /// What the owner fills in for it on the phone.
    let fields: [HostedField]
    /// The cards of that form, and a line under its title.
    let sections: [HostedSection]
    let subtitle: String
    let permissions: [String]
    /// The icon on the glasses, by the glasses' own name for it.
    let icon: String
    let script: String
    let signer: Signer

    /// Two of the permissions there are to give: the next calendar entries, and a notice shown when it is closed. The others are `HostedSense`.
    static let calendar = "iolocal.calendar", notice = "iolocal.notice"
    var wantsCalendar: Bool { permissions.contains(Self.calendar) }
    var wantsNotice: Bool { permissions.contains(Self.notice) }
    /// Every address at home the owner may let it reach: the manifest's, and those filled in.
    func named(_ settings: HostedSettings) -> Set<HostedHome> { settings.homes.union(homes) }
    /// Permissions asked for that Lens does not offer: the app runs without them.
    var notOffered: [String] { permissions.filter { $0 != Self.calendar && $0 != Self.notice && !HostedSense.permissions.contains($0) } }

    init(_ file: Data) throws {
        let zip = try HostedZip(file)
        guard let raw = try zip.read("manifest.json", most: Self.maxManifestBytes) else { throw Problem(words: "There is no manifest.json in this file.") }
        guard let manifest = try? JSONSerialization.jsonObject(with: raw) as? [String: Any] else { throw Problem(words: "The app's manifest cannot be read.") }

        guard let id = manifest["package"] as? String, (3...100).contains(id.utf8.count), id.contains("."),
              id.split(separator: ".", omittingEmptySubsequences: false).allSatisfy({ part in
                  !part.isEmpty && part.utf8.allSatisfy { (48...57).contains($0) || (65...90).contains($0) || (97...122).contains($0) || $0 == 95 || $0 == 45 }
              }) else { throw Problem(words: "The app's manifest has no proper package name.") }
        self.id = id
        version = String((manifest["version"] as? String ?? "").prefix(32))

        var name = manifest["name"] as? String ?? ""
        if name.hasPrefix("@string/") {
            let key = String(name.dropFirst(8))
            name = ""
            for language in ["en-US", "en"] where name.isEmpty {
                guard let raw = try zip.read("res/strings/\(language).json", most: 64 * 1024) else { continue }
                name = (try? JSONSerialization.jsonObject(with: raw) as? [String: Any])?[key] as? String ?? ""
            }
        }
        name = GlassesWire.text(name, bytes: HostedWire.maxNameBytes)
        self.name = name.isEmpty ? String(id.split(separator: ".").last ?? "App").prefix(HostedWire.maxNameBytes).description : name

        var hosts: [String] = [], refused: [String] = [], atHome: [String] = [], homes: [HostedHome] = []
        for raw in ((manifest["networkHosts"] as? [Any]) ?? []).prefix(16) {
            guard let raw = raw as? String else { continue }
            if HostedHome.isHome(raw) {
                refused.append(String(raw.prefix(80)))
                atHome.append(String(raw.prefix(80)))
            } else if let host = HostedNet.plainHost(raw), !HostedNet.isDenied(host) {
                if !hosts.contains(host) { hosts.append(host) }
            } else {
                refused.append(String(raw.prefix(80)))
            }
        }
        for raw in ((manifest["homeHosts"] as? [Any]) ?? []).prefix(16) {
            guard let raw = raw as? String else { continue }
            // Where the owner's Tailscale leads is for the owner to type, not for a manifest to name.
            if let home = try? HostedHome.read(raw), !home.overTailscale {
                if !homes.contains(home) { homes.append(home) }
            } else {
                refused.append(String(raw.prefix(80)))
                if HostedHome.isHome(raw) { atHome.append(String(raw.prefix(80))) }
            }
        }
        (self.hosts, self.homes, refusedHosts, homeRefused) = (hosts, homes, refused, atHome)
        fields = try HostedField.list(manifest["settings"])
        sections = try HostedSection.list(manifest["sections"], fields)
        subtitle = HostedItem.line(manifest["subtitle"] as? String ?? "", HostedField.maxLabel)
        permissions = ((manifest["permissions"] as? [Any]) ?? []).compactMap { ($0 as? String).map { String($0.prefix(64)) } }.prefix(32).map { $0 }
        // Our own word in the manifest; RayNeo's `icon` names a picture, which is not drawn.
        let icon = manifest["iolocalIcon"] as? String ?? "apps"
        self.icon = HostedCanvas.iconID(icon) == nil ? "apps" : icon

        guard let code = try zip.read("main.js", most: Self.maxScriptBytes) else { throw Problem(words: "There is no main.js in this file.") }
        guard let script = String(data: code, encoding: .utf8) else { throw Problem(words: "The app's main.js is not text.") }
        self.script = script
        signer = try Self.signer(zip, id: id)
    }

    /// Read `META-INF/rpk-signature.json` if there is one. It is not needed, and RayNeo's key is
    /// not looked for. One that is there but does not fit the files means that the file was
    /// changed after it was signed, and that is refused.
    private static func signer(_ zip: HostedZip, id: String) throws -> Signer {
        guard let raw = try zip.read("META-INF/rpk-signature.json", most: 256 * 1024) else { return .none }
        let bad = Problem(words: "The app's signature does not fit its files: it was changed after it was signed, or damaged.")
        guard let outer = try? JSONSerialization.jsonObject(with: raw) as? [String: Any],
              let type = outer["payloadType"] as? String,
              let payload = (outer["payload"] as? String).flatMap({ Data(base64Encoded: $0) }),
              let signer = outer["signer"] as? [String: Any], signer["algorithm"] as? String == "Ed25519",
              let key = (signer["publicKey"] as? String).flatMap({ Data(base64Encoded: $0) }),
              let publicKey = try? Curve25519.Signing.PublicKey(rawRepresentation: key),
              let signatures = outer["signatures"] as? [[String: Any]],
              let inner = try? JSONSerialization.jsonObject(with: payload) as? [String: Any],
              inner["package"] as? String == id, let files = inner["files"] as? [[String: Any]] else { throw bad }
        // What is signed is the "pre-authentication encoding" of DSSE, not the payload alone.
        let signed = Data("DSSEv1 \(type.utf8.count) \(type) \(payload.count) ".utf8) + payload
        guard signatures.contains(where: { entry in
            (entry["sig"] as? String).flatMap { Data(base64Encoded: $0) }.map { publicKey.isValidSignature($0, for: signed) } ?? false
        }) else { throw bad }
        var named = Set<String>()
        for file in files {
            guard let path = file["path"] as? String, let hash = file["sha256"] as? String,
                  let data = try zip.read(path, most: maxUnpackedBytes), hex(SHA256.hash(data: data)) == hash.lowercased() else { throw bad }
            named.insert(path)
        }
        // Nothing may be in the file that the signature does not speak for.
        guard zip.names.allSatisfy({ named.contains($0) || $0.hasPrefix("META-INF/") || $0.hasSuffix("/") }) else { throw bad }
        return .key(hex(SHA256.hash(data: key)))
    }

    private static func hex(_ bytes: some Sequence<UInt8>) -> String { bytes.map { String(format: "%02x", $0) }.joined() }
}

/// Just enough of ZIP to read an app: stored and deflated entries, checked before anything is
/// unpacked. Zip64, encryption and links are refused, not guessed at.
struct HostedZip {
    private struct Entry { let method: Int, crc: UInt32, packed: Int, size: Int, data: Range<Int> }

    private let bytes: [UInt8]
    private var entries: [String: Entry] = [:]
    var names: [String] { Array(entries.keys) }

    init(_ file: Data) throws {
        guard file.count <= HostedPackage.maxFileBytes else { throw HostedPackage.Problem(words: "The file is over 4 MB, more than an app may be.") }
        bytes = [UInt8](file)
        let broken = HostedPackage.Problem(words: "This is not an app file, or it is damaged.")
        guard let end = Self.end(bytes) else { throw broken }
        let count = Self.u16(bytes, end + 10)
        let length = Self.u32(bytes, end + 12), start = Self.u32(bytes, end + 16)
        guard Self.u16(bytes, end + 4) == 0, Self.u16(bytes, end + 8) == count, start + length <= end else { throw broken }
        guard count <= HostedPackage.maxEntries else { throw HostedPackage.Problem(words: "There are too many files in this app.") }
        var at = start, total = 0
        var seen = Set<String>()
        for _ in 0..<count {
            guard at + 46 <= start + length, Self.u32(bytes, at) == 0x0201_4B50 else { throw broken }
            let flags = Self.u16(bytes, at + 8), method = Self.u16(bytes, at + 10)
            let packed = Self.u32(bytes, at + 20), size = Self.u32(bytes, at + 24)
            let nameLength = Self.u16(bytes, at + 28), extra = Self.u16(bytes, at + 30), comment = Self.u16(bytes, at + 32)
            let mode = Self.u32(bytes, at + 38) >> 16, local = Self.u32(bytes, at + 42)
            guard at + 46 + nameLength <= start + length,
                  let name = String(bytes: bytes[(at + 46)..<(at + 46 + nameLength)], encoding: .utf8) else { throw broken }
            guard Self.isPlain(name) else { throw HostedPackage.Problem(words: "A file in this app has a name that points outside it.") }
            guard flags & 0x41 == 0, mode & 0xF000 != 0xA000, method == 0 || method == 8, method == 8 || packed == size else { throw broken }
            guard seen.insert(name.lowercased()).inserted else { throw HostedPackage.Problem(words: "A file is in this app twice.") }
            total += size
            guard total <= HostedPackage.maxUnpackedBytes else { throw HostedPackage.Problem(words: "This app unpacks to more than 8 MB.") }
            // Where the data starts is only in the entry's own heading, which must agree.
            guard local + 30 <= start, Self.u32(bytes, local) == 0x0403_4B50, Self.u16(bytes, local + 8) == method,
                  Self.u16(bytes, local + 26) == nameLength,
                  local + 30 + nameLength <= start, Array(bytes[(local + 30)..<(local + 30 + nameLength)]) == Array(name.utf8) else { throw broken }
            let from = local + 30 + nameLength + Self.u16(bytes, local + 28)
            guard from + packed <= start else { throw broken }
            entries[name] = Entry(method: method, crc: UInt32(Self.u32(bytes, at + 16)), packed: packed, size: size, data: from..<(from + packed))
            at += 46 + nameLength + extra + comment
        }
    }

    /// A file's contents; `nil` if there is none of that name.
    func read(_ name: String, most: Int) throws -> Data? {
        guard let entry = entries[name] else { return nil }
        guard entry.size <= most else { throw HostedPackage.Problem(words: "\(name) is larger than an app's may be.") }
        let out = entry.method == 0 ? Array(bytes[entry.data]) : Self.inflate(bytes[entry.data], size: entry.size)
        guard let out, Self.crc32(out) == entry.crc else { throw HostedPackage.Problem(words: "\(name) in this app is damaged.") }
        return Data(out)
    }

    /// Unpack into room for what the entry says it holds and one byte more: one that holds more
    /// than it says is refused, and never unpacked past that.
    private static func inflate(_ packed: ArraySlice<UInt8>, size: Int) -> [UInt8]? {
        if size == 0 { return [] }
        var out = [UInt8](repeating: 0, count: size + 1)
        let got = out.withUnsafeMutableBufferPointer { to in
            packed.withUnsafeBufferPointer { from in
                from.isEmpty ? 0 : compression_decode_buffer(to.baseAddress!, size + 1, from.baseAddress!, from.count, nil, COMPRESSION_ZLIB)
            }
        }
        guard got == size else { return nil }
        out.removeLast()
        return out
    }

    private static func isPlain(_ name: String) -> Bool {
        guard !name.isEmpty, name.utf8.count <= 200, !name.contains("\\"), !name.contains(":"),
              !name.unicodeScalars.contains(where: { $0.value < 32 || $0.value == 127 }) else { return false }
        var parts = name.split(separator: "/", omittingEmptySubsequences: false)
        if parts.count > 1, parts.last == "" { parts.removeLast() }
        return parts.allSatisfy { !$0.isEmpty && $0 != "." && $0 != ".." }
    }

    /// Where the closing record is: the last one whose comment runs to the end of the file.
    private static func end(_ b: [UInt8]) -> Int? {
        guard b.count >= 22 else { return nil }
        for at in stride(from: b.count - 22, through: max(0, b.count - 22 - 65535), by: -1)
            where u32(b, at) == 0x0605_4B50 && at + 22 + u16(b, at + 20) == b.count { return at }
        return nil
    }

    private static func u16(_ b: [UInt8], _ at: Int) -> Int { Int(b[at]) | Int(b[at + 1]) << 8 }
    private static func u32(_ b: [UInt8], _ at: Int) -> Int { u16(b, at) | u16(b, at + 2) << 16 }

    private static let table: [UInt32] = (0..<256).map { n in
        (0..<8).reduce(UInt32(n)) { c, _ in c & 1 != 0 ? 0xEDB8_8320 ^ (c >> 1) : c >> 1 }
    }

    static func crc32(_ data: [UInt8]) -> UInt32 {
        ~data.reduce(0xFFFF_FFFF as UInt32) { table[Int(($0 ^ UInt32($1)) & 0xFF)] ^ ($0 >> 8) }
    }
}
