import CryptoKit
import Foundation
import Network
import Security

/// An address of a machine, as numbers.
struct HostedIP: Sendable, Hashable {
    var bytes: [UInt8]
    /// Which of the phone's networks a link-local address is on.
    var zone = ""

    init(bytes: [UInt8], zone: String = "") { (self.bytes, self.zone) = (bytes, zone) }

    /// Four numbers between dots with nothing left out, or IPv6; no other way of writing one.
    init?(_ text: String) {
        let parts = text.split(separator: ".", omittingEmptySubsequences: false)
        if parts.count == 4, !text.contains(":") {
            let numbers = parts.compactMap { part in part.utf8.allSatisfy { (48...57).contains($0) } && (part.count == 1 || part.first != "0") ? UInt8(part) : nil }
            guard numbers.count == 4 else { return nil }
            bytes = numbers
        } else {
            guard text.contains(":"), text.utf8.count <= 45 else { return nil }
            var six = in6_addr()
            guard inet_pton(AF_INET6, text, &six) == 1 else { return nil }
            bytes = withUnsafeBytes(of: &six) { Array($0) }
        }
    }

    var text: String {
        if bytes.count == 4 { return bytes.map(String.init).joined(separator: ".") }
        var six = in6_addr(), out = [CChar](repeating: 0, count: Int(INET6_ADDRSTRLEN))
        withUnsafeMutableBytes(of: &six) { $0.copyBytes(from: bytes) }
        inet_ntop(AF_INET6, &six, &out, socklen_t(out.count))
        return String(decoding: out.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }, as: UTF8.self)
    }

    /// A home network's: 10/8, 172.16/12 and 192.168/16 (RFC 1918); fc00::/7 and fe80::/10.
    /// Not the phone itself, not 169.254/16, and not an IPv4 address dressed up as IPv6.
    var isPrivate: Bool {
        if bytes.count == 4 { return bytes[0] == 10 || (bytes[0] == 172 && bytes[1] & 0xF0 == 16) || (bytes[0] == 192 && bytes[1] == 168) }
        return bytes.count == 16 && (bytes[0] & 0xFE == 0xFC || (bytes[0] == 0xFE && bytes[1] & 0xC0 == 0x80))
    }

    /// Tailscale's own: 100.64/10, which mobile carriers use as well, and fd7a:115c:a1e0::/48.
    var isTailscale: Bool {
        if bytes.count == 4 { return bytes[0] == 100 && bytes[1] & 0xC0 == 64 }
        return bytes.count == 16 && bytes.starts(with: [0xFD, 0x7A, 0x11, 0x5C, 0xA1, 0xE0])
    }

    /// Whether Tailscale is on: a tunnel of this phone then has an address of Tailscale's. One the
    /// carrier gave out is on the mobile interface, and does not count.
    static func tailscaleIsOn() -> Bool {
        var list: UnsafeMutablePointer<ifaddrs>?
        guard getifaddrs(&list) == 0 else { return false }
        defer { freeifaddrs(list) }
        for entry in sequence(first: list, next: { $0?.pointee.ifa_next }) {
            guard let entry = entry?.pointee, entry.ifa_flags & UInt32(IFF_UP) != 0, String(cString: entry.ifa_name).hasPrefix("utun"), let raw = entry.ifa_addr else { continue }
            if raw.pointee.sa_family == sa_family_t(AF_INET) {
                var four = UnsafeRawPointer(raw).loadUnaligned(as: sockaddr_in.self).sin_addr
                if HostedIP(bytes: withUnsafeBytes(of: &four) { Array($0) }).isTailscale { return true }
            } else if raw.pointee.sa_family == sa_family_t(AF_INET6) {
                var six = UnsafeRawPointer(raw).loadUnaligned(as: sockaddr_in6.self).sin6_addr
                if HostedIP(bytes: withUnsafeBytes(of: &six) { Array($0) }).isTailscale { return true }
            }
        }
        return false
    }

    /// Private, or the phone itself, or nothing at all: no public name should lead here.
    var isInside: Bool {
        if isPrivate || isTailscale { return true }
        if bytes.count == 4 { return bytes[0] == 127 || bytes[0] == 0 || (bytes[0] == 169 && bytes[1] == 254) }
        if bytes[0..<10].allSatisfy({ $0 == 0 }), bytes[10] == 0xFF, bytes[11] == 0xFF { return HostedIP(bytes: Array(bytes[12...])).isInside }
        return bytes[0..<15].allSatisfy { $0 == 0 } && bytes[15] <= 1
    }

    private static let line = DispatchQueue(label: "hosted app names", qos: .utility, attributes: .concurrent)

    /// Ask the phone's own resolver, which knows `.local` names too. Nothing found: empty.
    static func resolve(_ host: String) async -> [HostedIP] {
        await withCheckedContinuation { waiting in
            let done = Once(waiting)
            // The resolver cannot be called off, only not waited for.
            line.asyncAfter(deadline: .now() + 8) { done.resume(returning: []) }
            line.async {
                var hints = addrinfo(), list: UnsafeMutablePointer<addrinfo>?
                hints.ai_socktype = SOCK_STREAM
                guard getaddrinfo(host, nil, &hints, &list) == 0 else { return done.resume(returning: []) }
                defer { freeaddrinfo(list) }
                var found: [HostedIP] = []
                for entry in sequence(first: list, next: { $0?.pointee.ai_next }) {
                    guard let entry, let raw = entry.pointee.ai_addr else { continue }
                    var ip: HostedIP
                    if entry.pointee.ai_family == AF_INET {
                        var four = UnsafeRawPointer(raw).loadUnaligned(as: sockaddr_in.self).sin_addr
                        ip = HostedIP(bytes: withUnsafeBytes(of: &four) { Array($0) })
                    } else if entry.pointee.ai_family == AF_INET6 {
                        let whole = UnsafeRawPointer(raw).loadUnaligned(as: sockaddr_in6.self)
                        var six = whole.sin6_addr, name = [CChar](repeating: 0, count: Int(IF_NAMESIZE))
                        ip = HostedIP(bytes: withUnsafeBytes(of: &six) { Array($0) })
                        if whole.sin6_scope_id != 0, if_indextoname(whole.sin6_scope_id, &name) != nil {
                            ip.zone = String(decoding: name.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }, as: UTF8.self)
                        }
                    } else { continue }
                    if !found.contains(ip) { found.append(ip) }
                }
                done.resume(returning: found)
            }
        }
    }
}

private final class Once: @unchecked Sendable {
    private let lock = NSLock()
    private var waiting: CheckedContinuation<[HostedIP], Never>?
    init(_ waiting: CheckedContinuation<[HostedIP], Never>) { self.waiting = waiting }
    func resume(returning found: [HostedIP]) {
        lock.withLock { defer { waiting = nil }; return waiting }?.resume(returning: found)
    }
}

/// One door of one device on the home network: http or https, the host and the port. Leave is
/// given for exactly this.
struct HostedHome: Sendable, Hashable {
    let secure: Bool
    /// Lower case, without the brackets of an IPv6 address.
    let host: String
    let port: UInt16

    var ip: HostedIP? { HostedIP(host) }
    /// It is reached over the owner's own Tailscale, and in no other way.
    var overTailscale: Bool { ip?.isTailscale ?? host.hasSuffix(".ts.net") }
    /// The host as it stands in an address and in a request.
    var place: String { (host.contains(":") ? "[\(host)]" : host) + (port == (secure ? 443 : 80) ? "" : ":\(port)") }
    var origin: String { (secure ? "https://" : "http://") + place }

    /// The door an address leads to, or why no app may ever be let through it. A name that looks
    /// public is let past here: whether it leads home shows only when it is looked up.
    static func door(_ parts: URLComponents) -> Result<HostedHome, HostedNet.Refusal> {
        guard let scheme = parts.scheme?.lowercased(), scheme == "http" || scheme == "https", parts.user == nil, parts.password == nil,
              var host = parts.host?.lowercased() else { return .failure(.notAnAddress) }
        if host.hasPrefix("["), host.hasSuffix("]") { host = String(host.dropFirst().dropLast()) }
        if let ip = HostedIP(host) {
            guard ip.isPrivate || ip.isTailscale else { return .failure(.notAnAddress) }
            host = ip.text
        } else {
            guard let name = HostedNet.plainName(host), name != "localhost", !name.hasSuffix(".localhost") else { return .failure(.notAnAddress) }
            if HostedNet.isListed(name) { return .failure(.never(name)) }
            host = name
        }
        let secure = scheme == "https"
        guard let port = UInt16(exactly: parts.port ?? (secure ? 443 : 80)), port > 0 else { return .failure(.notAnAddress) }
        return .success(HostedHome(secure: secure, host: host, port: port))
    }

    /// One word, or a name ending in `.local`: such a name can only be meant for the home network.
    static func isHomeName(_ host: String) -> Bool { !host.contains(".") || host.hasSuffix(".local") }

    /// An address as somebody types it, or as a manifest names it. Without http:// or https:// it
    /// is taken as http.
    static func read(_ typed: String) throws -> HostedHome {
        func bad(_ words: String) -> HostedPackage.Problem { .init(words: words) }
        let none = "That is not an address: type one like http://192.168.1.20:8123, http://homeassistant.local:8123 or your device's Tailscale address."
        // Copied text can bring letters nobody sees: the address looks right, and could not be put right.
        let unseen: Set<Unicode.GeneralCategory> = [.format, .control]
        var typed = String(String.UnicodeScalarView(typed.unicodeScalars.filter { !unseen.contains($0.properties.generalCategory) && $0 != "\u{FFFC}" })).trimmingCharacters(in: .whitespacesAndNewlines)
        // An IPv6 address by itself, without the brackets that belong round it.
        if HostedIP(typed)?.bytes.count == 16 { typed = "[\(typed)]" }
        guard typed.utf8.count <= 300, typed.utf8.allSatisfy({ (33...126).contains($0) }),
              let parts = URLComponents(string: typed.contains("://") ? typed : "http://" + typed) else { throw bad(none) }
        guard ["", "/"].contains(parts.percentEncodedPath), parts.query == nil, parts.fragment == nil else { throw bad("Type only the address, with nothing after it, like http://192.168.1.20:8123.") }
        switch door(parts) {
        case .success(let home): return home
        case .failure(.never(let host)): throw bad("Lens always refuses \(host), because it is on the list of hosts that no app may reach.")
        case .failure:
            if let host = parts.host, let ip = HostedIP(host.trimmingCharacters(in: ["[", "]"])), !ip.isPrivate, !ip.isTailscale { throw bad("\(ip.text) is not on your home network or your Tailscale, and this field takes no other address.") }
            throw bad(none)
        }
    }

    /// Whether a manifest's `networkHosts` names something at home, or on somebody's Tailscale.
    static func isHome(_ raw: String) -> Bool { (try? read(raw)).map { $0.ip != nil || isHomeName($0.host) || $0.overTailscale } ?? false }
}

/// How apps' requests leave the phone. Only the tests put anything else in here.
struct HostedWires: @unchecked Sendable {
    /// Stands in for the internet.
    var classes: [AnyClass]?
    var resolve: @Sendable (String) async -> [HostedIP] = HostedIP.resolve
    /// Whether Tailscale is on, and the kind of interface a way over it has to take: a tunnel's.
    var tailscaleIsOn: @Sendable () -> Bool = HostedIP.tailscaleIsOn
    var tunnel = NWInterface.InterfaceType.other
    var dial: @Sendable (HostedIP, UInt16) -> NWEndpoint = { ip, port in
        .hostPort(host: NWEndpoint.Host(ip.text + (ip.zone.isEmpty ? "" : "%" + ip.zone)), port: NWEndpoint.Port(rawValue: port)!)
    }
}

enum HostedHomeTrouble: LocalizedError, Equatable {
    case away(String), unknown(String), iOSRefuses, late, unreadable, tooLarge, tailscaleOff
    /// The certificate is not one this phone trusts for that name; its fingerprint.
    case untrusted(String)

    var errorDescription: String? {
        switch self {
        case .away(let place): "\(place) does not answer"
        case .unknown(let host): "this iPhone finds no device named \(host) on the network it is on"
        case .iOSRefuses: "iOS does not let Lens onto your home network. Allow it in Settings, Privacy & Security, Local Network"
        case .tailscaleOff: "Tailscale is off on this iPhone"
        case .late: "the device took too long"
        case .unreadable: "the device's answer cannot be read"
        case .tooLarge: "the answer is over 1 MB"
        case .untrusted: "this phone does not know the device's certificate. Switch the address off and on in Lens to look at it"
        }
    }
}

/// One request to a device on the home network, over a connection that is opened to the very
/// address that was checked. `URLSession` would look the name up again by itself, and could then
/// be led elsewhere with a token already in the request.
final class HostedHomeCall: @unchecked Sendable {
    static let connectSeconds = 8.0
    static let quietSeconds = 20.0
    static let wholeSeconds = 30.0

    private let queue = DispatchQueue(label: "hosted app home", qos: .utility)
    private let home: HostedHome
    private let endpoint: NWEndpoint
    private let pin: String
    private let request: Data?
    private let tunnel: NWInterface.InterfaceType
    private var reader: HostedAnswerReader
    private var connection: NWConnection?
    private var done: CheckedContinuation<HostedFetch.Answer?, any Error>?
    private var over = false
    private var connected = false
    private var untrusted: String?
    private var watch: DispatchWorkItem?
    private var last: DispatchWorkItem?

    /// Without a `request`, it only sees whether the device answers, and hangs up.
    init(_ home: HostedHome, at endpoint: NWEndpoint, pin: String, request: Data?, head: Bool = false, tunnel: NWInterface.InterfaceType = .other) {
        (self.home, self.endpoint, self.pin, self.request, self.tunnel) = (home, endpoint, pin, request, tunnel)
        reader = HostedAnswerReader(head: head)
    }

    /// Whether the request may have reached the device.
    var sent: Bool { queue.sync { connected } }

    func run(connect: Double = connectSeconds) async throws -> HostedFetch.Answer? {
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { done in
                queue.async {
                    guard !self.over else { return done.resume(throwing: CancellationError()) }
                    self.done = done
                    self.begin(connect)
                }
            }
        } onCancel: { cancel() }
    }

    func cancel() { queue.async { self.end(.failure(CancellationError())) } }

    private func begin(_ seconds: Double) {
        let setup: NWParameters = home.secure ? NWParameters(tls: tls()) : .tcp
        setup.preferNoProxies = true
        if home.overTailscale {
            // Elsewhere the same numbers are the carrier's, and a stranger's machine could answer.
            setup.requiredInterfaceType = tunnel
        } else {
            // Over the mobile network such an address is the carrier's, not one at home.
            setup.prohibitedInterfaceTypes = [.cellular]
        }
        let connection = NWConnection(to: endpoint, using: setup)
        self.connection = connection
        connection.stateUpdateHandler = { [weak self] in self?.changed($0) }
        arm(seconds)
        let last = DispatchWorkItem { [weak self] in self?.end(.failure(HostedHomeTrouble.late)) }
        self.last = last
        queue.asyncAfter(deadline: .now() + max(seconds, Self.wholeSeconds), execute: last)
        connection.start(queue: queue)
    }

    private func arm(_ seconds: Double) {
        watch?.cancel()
        let work = DispatchWorkItem { [weak self] in
            guard let self else { return }
            end(.failure(connected ? HostedHomeTrouble.late : trouble))
        }
        watch = work
        queue.asyncAfter(deadline: .now() + seconds, execute: work)
    }

    /// Why there is no connection.
    private var trouble: HostedHomeTrouble {
        if let untrusted { return .untrusted(untrusted) }
        if home.overTailscale, noTunnel { return .tailscaleOff }
        return connection?.currentPath?.unsatisfiedReason == .localNetworkDenied ? .iOSRefuses : .away(home.place)
    }

    private var noTunnel: Bool { connection?.currentPath.map { $0.status != .satisfied || !$0.usesInterfaceType(tunnel) } ?? true }

    private func changed(_ state: NWConnection.State) {
        switch state {
        case .ready:
            // Looked at once more before a byte of the request goes out.
            if home.overTailscale, noTunnel { return end(.failure(HostedHomeTrouble.tailscaleOff)) }
            connected = true
            guard let request else { return end(.success(nil)) }
            arm(Self.quietSeconds)
            connection?.send(content: request, completion: .contentProcessed { [weak self] error in
                if error != nil { self?.end(.failure(HostedHomeTrouble.away(self?.home.place ?? ""))) }
            })
            read()
        case .waiting(let error):
            // While iOS asks its question, or has yet to find a way, waiting is right; a door that
            // is shut stays shut.
            if home.overTailscale, noTunnel { return end(.failure(HostedHomeTrouble.tailscaleOff)) }
            if untrusted != nil || error == .posix(.ECONNREFUSED) { end(.failure(trouble)) }
            if case .tls = error { end(.failure(trouble)) }
        case .failed: end(.failure(connected ? HostedHomeTrouble.unreadable : trouble))
        default: break
        }
    }

    private func read() {
        connection?.receive(minimumIncompleteLength: 1, maximumLength: 65536) { [weak self] data, _, closed, error in
            guard let self, !self.over else { return }
            do {
                if let data, !data.isEmpty {
                    arm(Self.quietSeconds)
                    if let answer = try reader.take(data) { return end(.success(answer)) }
                }
                if closed || error != nil { return end(.success(try reader.closed())) }
                read()
            } catch { end(.failure(error)) }
        }
    }

    private func end(_ result: Result<HostedFetch.Answer?, any Error>) {
        guard !over else { return }
        over = true
        watch?.cancel()
        last?.cancel()
        connection?.stateUpdateHandler = nil
        connection?.cancel()
        connection = nil
        done?.resume(with: result)
        done = nil
    }

    /// The certificate has to be good for the host as the owner approved it, by the phone's own
    /// rules; or be the very one whose fingerprint the owner agreed to.
    private func tls() -> NWProtocolTLS.Options {
        let options = NWProtocolTLS.Options(), host = home.host, pin = pin
        if home.ip == nil { sec_protocol_options_set_tls_server_name(options.securityProtocolOptions, host) }
        sec_protocol_options_set_verify_block(options.securityProtocolOptions, { [weak self] _, trust, reply in
            let trust = sec_trust_copy_ref(trust).takeRetainedValue()
            SecTrustSetPolicies(trust, SecPolicyCreateSSL(true, host as CFString))
            if SecTrustEvaluateWithError(trust, nil) { return reply(true) }
            guard let leaf = (SecTrustCopyCertificateChain(trust) as? [SecCertificate])?.first else { return reply(false) }
            let print = SHA256.hash(data: SecCertificateCopyData(leaf) as Data).map { String(format: "%02x", $0) }.joined()
            if !pin.isEmpty, print == pin { return reply(true) }
            self?.untrusted = print
            reply(false)
        }, queue)
        return options
    }
}

/// The request, and the reading of the answer: as much of HTTP/1.1 as one request needs.
enum HostedHomeText {
    static func request(_ method: String, _ url: URLComponents, _ home: HostedHome, headers: [(String, String)], body: Data?) throws -> Data {
        var target = url.percentEncodedPath.isEmpty ? "/" : url.percentEncodedPath
        if let query = url.percentEncodedQuery { target += "?" + query }
        // One stray line end and the rest would be read as something Lens never judged.
        guard target.hasPrefix("/"), target.utf8.allSatisfy({ (33...126).contains($0) }) else { throw HostedNet.Refusal.notAnAddress }
        var text = "\(method) \(target) HTTP/1.1\r\nHost: \(home.place)\r\nConnection: close\r\nAccept-Encoding: identity\r\nUser-Agent: Lens\r\n"
        for (name, value) in headers {
            guard !name.isEmpty, name.utf8.allSatisfy({ (48...57).contains($0) || (65...90).contains($0) || (97...122).contains($0) || "!#$%&'*+-.^_`|~".utf8.contains($0) }),
                  value.utf8.count <= 8192, value.utf8.allSatisfy({ (32...126).contains($0) || $0 == 9 }) else { throw HostedCanvas.Problem(words: "a header has a letter it may not have") }
            text += "\(name): \(value)\r\n"
        }
        if body != nil || ["POST", "PUT", "PATCH"].contains(method) { text += "Content-Length: \(body?.count ?? 0)\r\n" }
        return Data((text + "\r\n").utf8) + (body ?? Data())
    }
}

struct HostedAnswerReader {
    private enum Rest { case length(Int), chunks, close }
    private static let mostHead = 64 * 1024

    let head: Bool
    private var left: [UInt8] = []
    private var status = 0
    private var headers: [String: String] = [:]
    private var rest: Rest?
    private var body = Data()

    init(head: Bool = false) { self.head = head }

    /// More has come in. The answer, once all of it is there.
    mutating func take(_ data: Data) throws -> HostedFetch.Answer? {
        left += data
        while rest == nil {
            guard let end = Self.find([13, 10, 13, 10], in: left) else {
                guard left.count <= Self.mostHead else { throw HostedHomeTrouble.unreadable }
                return nil
            }
            try readHead(String(decoding: left[..<end], as: UTF8.self))
            left.removeFirst(end + 4)
        }
        switch rest! {
        case .length(let length):
            guard length <= HostedFetch.maxAnswerBytes else { throw HostedHomeTrouble.tooLarge }
            guard left.count >= length else { return nil }
            body = Data(left[..<length])
            return answer
        case .close:
            body.append(contentsOf: left)
            left = []
            guard body.count <= HostedFetch.maxAnswerBytes else { throw HostedHomeTrouble.tooLarge }
            return nil
        case .chunks:
            while let end = Self.find([13, 10], in: left) {
                let size = String(decoding: left[..<end].prefix { $0 != 59 }, as: UTF8.self).trimmingCharacters(in: .whitespaces)
                guard (1...8).contains(size.count), size.utf8.allSatisfy({ Character(UnicodeScalar($0)).isHexDigit }), let count = Int(size, radix: 16) else { throw HostedHomeTrouble.unreadable }
                if count == 0 { return answer }
                guard body.count + count <= HostedFetch.maxAnswerBytes else { throw HostedHomeTrouble.tooLarge }
                guard left.count >= end + 2 + count + 2 else { return nil }
                guard left[end + 2 + count] == 13, left[end + 3 + count] == 10 else { throw HostedHomeTrouble.unreadable }
                body.append(contentsOf: left[(end + 2)..<(end + 2 + count)])
                left.removeFirst(end + 4 + count)
            }
            guard left.count <= 1024 else { throw HostedHomeTrouble.unreadable }
            return nil
        }
    }

    /// The device has hung up: that is the end of an answer that did not say how long it is, and
    /// a fault in any other.
    func closed() throws -> HostedFetch.Answer {
        guard case .close = rest else { throw HostedHomeTrouble.unreadable }
        return answer
    }

    private var answer: HostedFetch.Answer { .init(status: status, headers: headers, body: body) }

    private mutating func readHead(_ text: String) throws {
        let lines = text.components(separatedBy: "\r\n"), first = lines[0].split(separator: " ", maxSplits: 2)
        guard first.count >= 2, first[0] == "HTTP/1.1" || first[0] == "HTTP/1.0", first[1].count == 3, let status = Int(first[1]), status >= 100 else { throw HostedHomeTrouble.unreadable }
        // "Go on" and the like: the answer itself is still to come.
        if status < 200 { return }
        self.status = status
        for line in lines.dropFirst() {
            guard let colon = line.firstIndex(of: ":"), colon != line.startIndex, line.first != " ", line.first != "\t" else { throw HostedHomeTrouble.unreadable }
            let name = line[..<colon].lowercased(), value = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
            headers[name] = headers[name].map { $0 + ", " + value } ?? value
        }
        headers["set-cookie"] = nil
        if head || status == 204 || status == 304 {
            rest = .length(0)
        } else if let coding = headers["transfer-encoding"] {
            guard coding.lowercased() == "chunked" else { throw HostedHomeTrouble.unreadable }
            rest = .chunks
        } else if let length = headers["content-length"] {
            guard let length = Int(length), length >= 0 else { throw HostedHomeTrouble.unreadable }
            rest = .length(length)
        } else { rest = .close }
    }

    private static func find(_ mark: [UInt8], in bytes: [UInt8]) -> Int? {
        guard bytes.count >= mark.count else { return nil }
        return (0...(bytes.count - mark.count)).first { bytes[$0] == mark[0] && bytes[$0..<($0 + mark.count)].elementsEqual(mark) }
    }
}
