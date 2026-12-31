import Foundation

/// Where a hosted app may reach. The answer is nowhere, unless the app's manifest names the host,
/// the owner has approved that host for that app in Lens, and the host is not on the list that
/// is always refused. The three are checked for the address asked for and again for every
/// redirect. On the internet that is https on its usual port and nothing else; http and other
/// ports are for devices on the home network (`HostedHome`), each approved by its whole address.
enum HostedNet {
    enum Refusal: Error, Equatable {
        case notAnAddress, notSecure, never(String), notInManifest(String), notApproved(String)
        /// An address at home that neither the manifest nor the owner has named.
        case notNamed(String)
        /// Said to be at home, and its name leads elsewhere; or said to be on the internet, and leads home.
        case leadsAway(String), leadsHome(String)
        /// Named as an address on Tailscale, and it leads elsewhere; or the other way round.
        case notTailscale(String), leadsToTailscale(String)
        case crossing
        /// Between the home network and Tailscale.
        case changing

        var words: String {
            switch self {
            case .notAnAddress: "not an address an app may use"
            case .notSecure: "only https on its usual port is allowed"
            case .never(let host): "\(host) is on the list that is always refused"
            case .notInManifest(let host): "\(host) is not in the app's manifest"
            case .notApproved(let host): "\(host) has not been approved in Lens"
            case .notNamed(let place): "\(place) is a home address that nobody typed in the app's settings"
            case .leadsAway(let host): "\(host) is not on your home network"
            case .notTailscale(let host): "\(host) does not lead to your Tailscale network"
            case .leadsToTailscale(let host): "\(host) leads to a Tailscale address. Type that address, or its name that ends in .ts.net"
            case .changing: "a redirect may not lead between your home network and Tailscale"
            case .leadsHome(let host): "\(host) leads into a home network, and is not approved as an address there"
            case .crossing: "a redirect may not lead from the internet into your home network"
            }
        }

        /// The same without a name the app may have made up: an app could write a secret into it.
        var plainWords: String {
            switch self {
            case .never: "a host on the list that is always refused"
            case .notInManifest: "a host that is not in the app's manifest"
            case .notNamed: "an address that is neither in the app's manifest nor among its settings"
            default: words
            }
        }
    }

    /// Whole top-level domains that are refused: China's, in Latin letters and in Chinese as they
    /// go over the wire, Hong Kong's and Macau's, and others run from China.
    static let deniedEndings: Set<String> = [
        "cn", "hk", "mo", "xn--j6w193g", "xn--mix891f", "xn--fiqs8s", "xn--fiqz9s", "xn--55qx5d", "xn--io0a7i", "xn--1qqw23a", "xn--xhq521b", "xn--zfr164b",
        "xn--45q11c", "xn--3ds443g", "xn--6qq986b3xl", "ren", "wang", "top",
    ]

    /// RayNeo, its owner TCL and that group's other names.
    static let deniedMakers: Set<String> = [
        "rayneo.com", "rayneo.cn", "rayneo.net", "rayneoglobal.com", "leiniao.com", "leiniaotech.com", "leiniaoxr.com",
        "ffalcon.com", "ffalcon.cn", "falcontech.com", "tcl.com", "tcl.net", "tclking.com", "tcloudfamily.com", "tclusa.com", "thundersoft.com",
    ]

    /// Chinese companies' clouds and services outside .cn.
    static let deniedClouds: Set<String> = [
        "aliyun.com", "aliyuncs.com", "alicdn.com", "alibaba.com", "alibabacloud.com", "alibabausercontent.com", "alipay.com", "taobao.com", "tmall.com",
        "tencent.com", "tencentcloud.com", "tencentcloudapi.com", "tencentcs.com", "myqcloud.com", "qcloud.com", "qq.com", "gtimg.com", "wechat.com", "weixin.com",
        "baidu.com", "baidubce.com", "bcebos.com", "bdstatic.com", "huawei.com", "huaweicloud.com", "myhuaweicloud.com", "hicloud.com", "hc-cdn.com",
        "bytedance.com", "bytedance.net", "volces.com", "volcengine.com", "byteplus.com", "bytepluses.com", "feishu.com", "larksuite.com", "douyin.com",
        "deepseek.com", "moonshot.ai", "minimax.io", "minimaxi.com", "bigmodel.com", "z.ai", "iflytek.com", "xfyun.com", "163.com", "126.net", "netease.com",
        "jd.com", "jdcloud.com", "xiaomi.com", "miui.com", "mi.com", "oppomobile.com", "vivo.com", "heytapmobi.com", "qiniu.com", "qiniucdn.com", "qbox.me",
        "upyun.com", "upaiyun.com", "ksyun.com", "ksyuncs.com", "ucloud.com", "wangsu.com", "chinanetcenter.com", "chinacache.com", "cdn20.com",
        "bilibili.com", "weibo.com", "sina.com", "sohu.com", "amap.com", "autonavi.com", "umeng.com", "jpush.io", "getui.com", "gitee.com", "leancloud.com",
        "agora.io", "tuya.com", "tuyacn.com", "tuyaus.com", "tuyaeu.com",
    ]

    /// Names refused wherever they stand between two dots, so that a new address of the maker's
    /// (`api.rayneo.example`) does not slip through.
    static let deniedLabels = ["rayneo", "leiniao", "ffalcon"]

    /// The host as it is compared: lower case, without the dot that may end it. `nil` for anything
    /// but a plain name in ASCII: no numbers standing for a machine, no user name, no odd letters.
    static func plainHost(_ raw: String) -> String? { plainName(raw).flatMap { $0.contains(".") ? $0 : nil } }

    /// The same, and a single word too, which is a name only on a home network.
    static func plainName(_ raw: String) -> String? {
        var host = raw.lowercased()
        if host.hasSuffix(".") { host.removeLast() }
        let labels = host.split(separator: ".", omittingEmptySubsequences: false)
        guard host.utf8.count <= 253, labels.allSatisfy({ label in
            (1...63).contains(label.utf8.count) && label.first != "-" && label.last != "-"
                && label.utf8.allSatisfy { (97...122).contains($0) || (48...57).contains($0) || $0 == 45 }
        }), let last = labels.last, last.utf8.contains(where: { (97...122).contains($0) }), !last.hasPrefix("0x") else { return nil }
        return host
    }

    /// Whether a host is refused whatever the manifest says and whoever approved it.
    static func isDenied(_ host: String) -> Bool {
        plainHost(host).map(isListed) ?? true
    }

    /// Whether a plain name is on the list.
    static func isListed(_ host: String) -> Bool {
        let labels = host.split(separator: ".").map(String.init)
        if deniedEndings.contains(labels.last ?? "") { return true }
        if labels.contains(where: { label in deniedLabels.contains { label.contains($0) } || label == "tcl" }) { return true }
        // `a.b.c` is refused if `a.b.c`, `b.c` or `c` is listed. And a Chinese name used as an
        // ending in the middle, as in `example.com.cn`, ends in .cn already.
        for start in labels.indices {
            let ending = labels[start...].joined(separator: ".")
            if deniedMakers.contains(ending) || deniedClouds.contains(ending) { return true }
        }
        return false
    }

    enum Way: Equatable { case open(String), home(HostedHome) }

    /// The way to an address an app may reach, or why it may not. `named` are the addresses at home
    /// that the manifest or the owner has named, `homes` those the owner has approved.
    static func check(_ url: URL, manifest: Set<String>, approved: Set<String>, named: Set<HostedHome> = [], homes: Set<HostedHome> = []) -> Result<Way, Refusal> {
        let bare = CharacterSet(charactersIn: "[]")
        // Read twice over: what URLSession will use must be what is judged here.
        guard let parts = URLComponents(url: url, resolvingAgainstBaseURL: true), let raw = parts.host,
              raw.trimmingCharacters(in: bare) == url.host(percentEncoded: true)?.trimmingCharacters(in: bare) else { return .failure(.notAnAddress) }
        guard parts.user == nil, parts.password == nil else { return .failure(.notAnAddress) }
        if case .success(let home) = HostedHome.door(parts) {
            if named.contains(home) { return homes.contains(home) ? .success(.home(home)) : .failure(.notApproved(home.origin)) }
            if home.ip != nil || HostedHome.isHomeName(home.host) { return .failure(.notNamed(home.origin)) }
        }
        guard let host = plainHost(raw) else { return .failure(.notAnAddress) }
        if isDenied(host) { return .failure(.never(host)) }
        guard parts.scheme?.lowercased() == "https", parts.port == nil || parts.port == 443 else { return .failure(.notSecure) }
        guard manifest.contains(host) else { return .failure(.notInManifest(host)) }
        guard approved.contains(host) else { return .failure(.notApproved(host)) }
        return .success(.open(host))
    }
}

/// One app's way to the network. Nothing is kept between requests: no cookies, no cache, no
/// saved passwords. Every request and every refusal is written to the phone's log by host only.
final class HostedFetch: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
    struct Request: Sendable {
        var url: String
        var method = "GET"
        var headers: [String: String] = [:]
        var body: Data?
    }

    struct Answer: Sendable {
        var status: Int
        var headers: [String: String]
        var body: Data
    }

    /// Where one app may go.
    struct Leave: Sendable {
        /// Hosts on the internet: in the manifest, and approved.
        var manifest: Set<String> = [], approved: Set<String> = []
        /// Addresses at home: named, and approved with the fingerprint of a certificate or none.
        var named: Set<HostedHome> = [], homes: [HostedHome: String] = [:]
        var isEmpty: Bool { approved.isEmpty && homes.isEmpty }
    }

    static let maxRequestBytes = 256 * 1024
    static let maxAnswerBytes = 1024 * 1024
    static let atOnce = 4
    static let maxRedirects = 5
    /// The address is what decides where a request goes; these could say otherwise, or change how
    /// the request is read.
    private static let ownHeaders: Set<String> = [
        "host", "connection", "proxy-authorization", "proxy-connection", "transfer-encoding", "content-length", "accept-encoding", "expect", "te", "trailer", "upgrade", "keep-alive",
    ]

    private let app: String
    private let leave: Leave
    private let wires: HostedWires
    private let note: @Sendable (String) -> Void
    private let session: URLSession
    private let lock = NSLock()
    private var underWay = 0
    private var refused: [Int: HostedNet.Refusal] = [:]
    private var calls: [ObjectIdentifier: HostedHomeCall] = [:]
    private var closed = false
    private var quiet = false

    init(app: String, leave: Leave, wires: HostedWires = .init(), note: @escaping @Sendable (String) -> Void) {
        (self.app, self.leave, self.wires, self.note) = (app, leave, wires, note)
        let setup = URLSessionConfiguration.ephemeral
        setup.httpCookieStorage = nil
        setup.httpShouldSetCookies = false
        setup.urlCache = nil
        setup.urlCredentialStorage = nil
        setup.timeoutIntervalForRequest = 20
        setup.timeoutIntervalForResource = 30
        setup.waitsForConnectivity = false
        if let classes = wires.classes { setup.protocolClasses = classes }
        session = URLSession(configuration: setup)
        super.init()
    }

    func close() {
        session.invalidateAndCancel()
        for call in lock.withLock({ closed = true; return Array(calls.values) }) { call.cancel() }
    }

    /// From now on no name the app made up is written to the log: it has been handed a secret.
    func keepNamesOut() { lock.withLock { quiet = true } }

    private func words(_ refusal: HostedNet.Refusal) -> String { lock.withLock { quiet } ? refusal.plainWords : refusal.words }

    private func check(_ url: URL) -> Result<HostedNet.Way, HostedNet.Refusal> {
        HostedNet.check(url, manifest: leave.manifest, approved: leave.approved, named: leave.named, homes: Set(leave.homes.keys))
    }

    func fetch(_ ask: Request) async throws -> Answer {
        guard ask.url.utf8.count <= 4096, var url = URL(string: ask.url) else { throw HostedNet.Refusal.notAnAddress }
        var way = try judged(url, "request")
        guard (ask.body?.count ?? 0) <= Self.maxRequestBytes else { throw HostedCanvas.Problem(words: "the request is too large") }
        guard ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD"].contains(ask.method) else { throw HostedCanvas.Problem(words: "that method is not allowed") }
        guard lock.withLock({ underWay < Self.atOnce ? { underWay += 1; return true }() : false }) else {
            throw HostedCanvas.Problem(words: "too many requests at once")
        }
        defer { lock.withLock { underWay -= 1 } }
        var ask = ask
        ask.headers = Dictionary(uniqueKeysWithValues: ask.headers.filter { !Self.ownHeaders.contains($0.key.lowercased()) }.prefix(32).map { ($0.key, $0.value) })
        note("app \(app): request to \(Self.name(way))")
        for _ in 0...Self.maxRedirects {
            guard case .home(let home) = way else { return try await open(url, ask) }
            let answer = try await visit(home, url, ask)
            guard [301, 302, 303, 307, 308].contains(answer.status), let to = answer.headers["location"], let next = URL(string: to, relativeTo: url)?.absoluteURL else { return answer }
            let from = way
            way = try judged(next, "redirect")
            // What answers at home does not decide what is asked over Tailscale, nor the other way round.
            if case .home(let to) = way, to.overTailscale != home.overTailscale {
                note("app \(app): redirect refused, \(HostedNet.Refusal.changing.words)")
                throw HostedNet.Refusal.changing
            }
            url = next
            if answer.status == 303 || (answer.status < 303 && ask.method == "POST") {
                if ask.method != "HEAD" { ask.method = "GET" }
                ask.body = nil
                ask.headers = ask.headers.filter { $0.key.lowercased() != "content-type" }
            }
            if way != from {
                // What was meant for one device, a token above all, is not handed to the next.
                guard ask.method == "GET" || ask.method == "HEAD" else { throw HostedCanvas.Problem(words: "the device sends the request on to another address") }
                ask.headers = ask.headers.filter { $0.key.lowercased() == "accept" }
                ask.body = nil
            }
            note("app \(app): redirected to \(Self.name(way))")
        }
        throw HostedCanvas.Problem(words: "too many redirects")
    }

    private static func name(_ way: HostedNet.Way) -> String {
        switch way {
        case .open(let host): host
        case .home(let home): home.place
        }
    }

    private func judged(_ url: URL, _ what: String) throws -> HostedNet.Way {
        switch check(url) {
        case .success(let way): return way
        case .failure(let refusal):
            note("app \(app): \(what) refused, \(words(refusal))")
            throw refusal
        }
    }

    // MARK: At home

    private func visit(_ home: HostedHome, _ url: URL, _ ask: Request) async throws -> Answer {
        guard let parts = URLComponents(url: url, resolvingAgainstBaseURL: true) else { throw HostedNet.Refusal.notAnAddress }
        let request = try HostedHomeText.request(ask.method, parts, home, headers: ask.headers.sorted { $0.key < $1.key }, body: ask.body)
        do {
            let answer = try await Self.call(home, pin: leave.homes[home] ?? "", request: request, head: ask.method == "HEAD", wires: wires) { [weak self] call, on in
                guard let self else { return call.cancel() }
                let late = lock.withLock { calls[ObjectIdentifier(call)] = on ? call : nil; return closed }
                if late { call.cancel() }
            }
            guard let answer else { throw HostedHomeTrouble.unreadable }
            return answer
        } catch let refusal as HostedNet.Refusal {
            note("app \(app): request refused, \(words(refusal))")
            throw refusal
        }
    }

    /// Look the name up, leave out every address that is not a home network's, and connect to one
    /// that is left. The name is not looked up again after that.
    private static func call(_ home: HostedHome, pin: String, request: Data?, head: Bool = false, connect: Double = HostedHomeCall.connectSeconds,
                             wires: HostedWires, hold: @Sendable (HostedHomeCall, Bool) -> Void = { _, _ in }) async throws -> Answer? {
        // With Tailscale off not even the name is looked up.
        if home.overTailscale, !wires.tailscaleIsOn() { throw HostedHomeTrouble.tailscaleOff }
        let found = if let ip = home.ip { [ip] } else { await wires.resolve(home.host) }
        // Tailscale's own numbers only for what is named as being there, and nothing else for that.
        let near = found.filter { home.overTailscale ? $0.isTailscale : $0.isPrivate && !$0.isTailscale }.prefix(4)
        guard !near.isEmpty else {
            if found.isEmpty { throw HostedHomeTrouble.unknown(home.host) }
            if home.overTailscale { throw HostedNet.Refusal.notTailscale(home.host) }
            throw found.contains(where: \.isTailscale) ? HostedNet.Refusal.leadsToTailscale(home.host) : .leadsAway(home.host)
        }
        var trouble: any Error = HostedHomeTrouble.away(home.place)
        for ip in near {
            let call = HostedHomeCall(home, at: wires.dial(ip, home.port), pin: pin, request: request, head: head, tunnel: wires.tunnel)
            hold(call, true)
            defer { hold(call, false) }
            do { return try await call.run(connect: connect) } catch {
                // Another address of the same device is tried only if this one never answered.
                if call.sent || error is CancellationError { throw error }
                trouble = error
            }
        }
        throw trouble
    }

    /// See whether a device answers, without asking it for anything. iOS puts its question about the
    /// home network the first time, and may refuse until it is answered, so this is patient.
    static func knock(_ home: HostedHome, pin: String, wires: HostedWires = .init(), patience: Double = 20) async throws {
        let end = Date().addingTimeInterval(patience)
        while true {
            do {
                _ = try await call(home, pin: pin, request: nil, connect: patience, wires: wires)
                return
            } catch let trouble as HostedHomeTrouble {
                switch trouble {
                case .away, .unknown: guard home.host.hasSuffix(".local"), Date() < end else { throw trouble }
                default: throw trouble
                }
                try await Task.sleep(for: .seconds(1))
            }
        }
    }

    // MARK: On the internet

    /// A public name that leads into a home network is not what the owner approved.
    private func staysOut(_ host: String) async -> Bool { !(await wires.resolve(host)).contains(where: \.isInside) }

    private func open(_ url: URL, _ ask: Request) async throws -> Answer {
        guard let host = url.host() else { throw HostedNet.Refusal.notAnAddress }
        guard await staysOut(host) else {
            let refusal = HostedNet.Refusal.leadsHome(host)
            note("app \(app): request refused, \(words(refusal))")
            throw refusal
        }
        var request = URLRequest(url: url)
        request.httpMethod = ask.method
        request.httpBody = ask.body
        for (name, value) in ask.headers { request.setValue(value, forHTTPHeaderField: name) }
        let (bytes, response) = try await session.bytes(for: request, delegate: self)
        if let refusal = lock.withLock({ refused.removeValue(forKey: bytes.task.taskIdentifier) }) {
            bytes.task.cancel()
            throw refusal
        }
        guard let http = response as? HTTPURLResponse else { throw HostedNet.Refusal.notAnAddress }
        var body = Data()
        for try await byte in bytes {
            body.append(byte)
            guard body.count <= Self.maxAnswerBytes else {
                bytes.task.cancel()
                throw HostedCanvas.Problem(words: "the answer is over 1 MB")
            }
        }
        var headers: [String: String] = [:]
        for (name, value) in http.allHeaderFields { headers["\(name)".lowercased()] = "\(value)" }
        headers["set-cookie"] = nil
        return Answer(status: http.statusCode, headers: headers, body: body)
    }

    /// Every step of a redirect is judged as if the app had asked for it.
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest) async -> URLRequest? {
        guard let url = request.url else { return nil }
        let refusal: HostedNet.Refusal
        switch check(url) {
        case .success(.open(let host)):
            if await staysOut(host) {
                note("app \(app): redirected to \(host)")
                return request
            }
            refusal = .leadsHome(host)
        case .success(.home): refusal = .crossing
        case .failure(let no): refusal = no
        }
        note("app \(app): redirect refused, \(words(refusal))")
        lock.withLock { refused[task.taskIdentifier] = refusal }
        return nil
    }
}
