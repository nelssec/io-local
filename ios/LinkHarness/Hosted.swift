import CryptoKit
import Foundation
import WebKit

/// Hosted apps: what keeps an app in, reading an app's file, and the sample apps run here with
/// the firmware's own code drawing them on the other end of the pipe.

/// What sandboxes said, as it came.
final class Said: @unchecked Sendable {
    private let lock = NSLock()
    private var events: [HostedSandbox.Event] = []
    /// Kept as long as what it said is: a sandbox nobody holds is gone.
    nonisolated(unsafe) var sandbox: HostedSandbox?
    func note(_ event: HostedSandbox.Event) { lock.withLock { events.append(event) } }
    var all: [HostedSandbox.Event] { lock.withLock { events } }
    var logs: [String] { all.compactMap { if case .log(let words) = $0 { words } else { nil } } }
    var frames: Int { all.count { if case .frame = $0 { true } else { false } } }
    /// Why it ended: `.some(nil)` is a plain close.
    var ended: String?? { all.compactMap { event -> String?? in if case .ended(let why) = event { .some(why) } else { nil } }.first }
}

final class Lines: @unchecked Sendable {
    private let lock = NSLock()
    private var lines: [String] = []
    func note(_ line: String) { lock.withLock { lines.append(line) } }
    var all: [String] { lock.withLock { lines } }
    func clear() { lock.withLock { lines = [] } }
}

/// Stands in for the whole internet: answers from a table and writes down every host asked.
final class FakeInternet: URLProtocol, @unchecked Sendable {
    static let asked = Lines()
    /// The whole addresses, as they went out.
    static let addresses = Lines()
    static let apiKeys = Lines()
    /// What is said for a path, in place of the usual greeting.
    nonisolated(unsafe) static var answers: [String: (status: Int, body: String)] = [:]
    /// Path to where it redirects.
    nonisolated(unsafe) static var redirects: [String: String] = [:]

    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func stopLoading() {}
    override func startLoading() {
        let url = request.url!
        Self.asked.note(url.host() ?? "?")
        Self.addresses.note(url.absoluteString)
        if let key = request.value(forHTTPHeaderField: "X-Api-Key") { Self.apiKeys.note(key) }
        if let to = Self.redirects[url.path()].flatMap(URL.init(string:)) {
            let response = HTTPURLResponse(url: url, statusCode: 302, httpVersion: nil, headerFields: ["Location": to.absoluteString])!
            var next = request
            next.url = to
            client?.urlProtocol(self, wasRedirectedTo: next, redirectResponse: response)
            client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        } else if let answer = Self.answers[url.path()] {
            client?.urlProtocol(self, didReceive: HTTPURLResponse(url: url, statusCode: answer.status, httpVersion: nil, headerFields: nil)!, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: Data(answer.body.utf8))
        } else {
            let response = HTTPURLResponse(url: url, statusCode: 200, httpVersion: nil, headerFields: ["X-Test": "yes", "Set-Cookie": "a=b"])!
            client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
            client?.urlProtocol(self, didLoad: url.path() == "/large" ? Data(count: 1_100_000) : Data("{\"hello\":\"\(url.host()!)\"}".utf8))
        }
        client?.urlProtocolDidFinishLoading(self)
    }
}

extension HostedWires {
    /// Nothing real is asked: names are out on the internet, and `FakeInternet` answers for them.
    static let fake = HostedWires(classes: [FakeInternet.self], resolve: { _ in [HostedIP("203.0.113.7")!] }, dial: { _, _ in .hostPort(host: "127.0.0.1", port: 9) })
}

/// Builds ZIP files by hand, good ones and bad.
struct ZipMaker {
    struct File {
        var name: String
        var data: Data
        var method = 0
        /// What it claims to unpack to, and its checksum, when that is not the truth.
        var size: Int?
        var crc: UInt32?
        var flags = 0
        var mode = 0
        var localName: String?
    }

    static func make(_ files: [File]) -> Data {
        func le(_ value: Int, _ bytes: Int) -> [UInt8] { (0..<bytes).map { UInt8(value >> (8 * $0) & 0xFF) } }
        var out: [UInt8] = [], list: [UInt8] = []
        for file in files {
            let at = out.count, name = Array(file.name.utf8), local = Array((file.localName ?? file.name).utf8)
            let common = le(20, 2) + le(file.flags, 2) + le(file.method, 2) + le(0, 4) + le(Int(file.crc ?? HostedZip.crc32([UInt8](file.data))), 4)
                + le(file.data.count, 4) + le(file.size ?? file.data.count, 4)
            out += [0x50, 0x4B, 3, 4] + common + le(local.count, 2) + le(0, 2) + local + [UInt8](file.data)
            list += [0x50, 0x4B, 1, 2] + le(0x314, 2) + common + le(name.count, 2) + le(0, 2) + le(0, 2) + le(0, 2) + le(0, 2) + le(file.mode << 16, 4) + le(at, 4) + name
        }
        return Data(out + list + [0x50, 0x4B, 5, 6] + le(0, 4) + le(files.count, 2) + le(files.count, 2) + le(list.count, 4) + le(out.count, 4) + le(0, 2))
    }

    static func manifest(_ more: String = "", id: String = "local.test.app") -> File {
        File(name: "manifest.json", data: Data("{\"package\":\"\(id)\",\"version\":\"1\",\"name\":\"Test\"\(more)}".utf8))
    }

    static func app(_ script: String, _ more: String = "", id: String = "local.test.app") throws -> HostedPackage {
        try HostedPackage(make([manifest(more, id: id), File(name: "main.js", data: Data(script.utf8))]))
    }
}

/// Wait for `done`, ten seconds at most.
@MainActor func until(_ what: String, seconds: Double = 10, _ done: () -> Bool) async throws {
    let end = Date().addingTimeInterval(seconds)
    while !done() {
        guard Date() < end else { throw Failed(message: "\(what): it did not happen") }
        try await Task.sleep(for: .milliseconds(5))
    }
}

/// Start an app made of this script.
@MainActor func app(_ script: String, _ more: String = "", grants: HostedSandbox.Grants = .init(), wires: HostedWires = .fake) throws -> (HostedSandbox, Said) {
    let said = Said()
    let sandbox = HostedSandbox(try ZipMaker.app(script, more), grants: grants, wires: wires) { said.note($0) }
    said.sandbox = sandbox
    sandbox.start()
    return (sandbox, said)
}

/// The process an app runs in. WebKit has no public name for it: this is for the tests alone, and
/// nothing in Lens asks.
@MainActor func process(of sandbox: HostedSandbox) -> pid_t? {
    (sandbox.web?.value(forKey: "_webProcessIdentifier") as? NSNumber)?.int32Value
}

func runs(_ process: pid_t) -> Bool { kill(process, 0) == 0 }

@MainActor func hostedTests() async {
    await test("hosted apps: no host in China or of RayNeo or TCL is ever allowed, whatever was approved") {
        let refused = [
            "example.cn", "example.com.cn", "EXAMPLE.CN", "example.cn.", "a.b.c.gov.cn", "xn--fsq.xn--fiqs8s", "shop.xn--55qx5d", "example.hk",
            "rayneo.com", "api.rayneo.com", "rayneo.cn", "RayNeo.com.", "cdn.rayneo-xr.com", "api.rayneo.example", "my-rayneo.net", "leiniao.com", "open.leiniao.com",
            "tcl.com", "account.tcl.com", "tcl.eu", "ffalcon.com", "ota.ffalcon.com", "x.ffalcontech.com", "falcontech.com",
            "bucket.oss-us-west-1.aliyuncs.com", "x.myqcloud.com", "qq.com", "api.deepseek.com", "openapi.baidu.com", "s3.us-east-1.myhuaweicloud.com",
            // Not plain names: numbers standing for a machine, letters from elsewhere, odd shapes.
            "127.0.0.1", "8.8.8.8", "[::1]", "2130706433", "0x7f000001", "0x7f.1", "localhost", "", ".", "a..com", "ex ample.com", "r\u{430}yneo.com", "a.com/b", "-a.com", "a_b.com",
        ]
        for host in refused { try expect(HostedNet.isDenied(host), "\(host) must be refused") }
        for host in ["api.weather.gov", "example.com", "tclcommunity.org", "cnn.com", "relay.example.ts.net", "xn--mnchen-3ya.de", "cn.example.com", "stcl.org"] {
            try expect(!HostedNet.isDenied(host), "\(host) may be approved")
        }
        func check(_ url: String, _ hosts: Set<String> = ["example.com", "example.cn", "rayneo.com"], _ approved: Set<String>? = nil) -> HostedNet.Refusal? {
            guard let url = URL(string: url) else { return .notAnAddress }
            if case .failure(let refusal) = HostedNet.check(url, manifest: hosts, approved: approved ?? hosts) { return refusal }
            return nil
        }
        try expect(check("https://example.com/a?b#c") == nil && check("https://EXAMPLE.com:443/") == nil && check("https://example.com./") == nil, "allowed")
        // In the manifest and approved, and refused all the same.
        try expect(check("https://example.cn/") == .never("example.cn") && check("https://rayneo.com/") == .never("rayneo.com"), "always refused")
        try expect(check("http://example.com/") == .notSecure && check("https://example.com:8443/") == .notSecure, "not https, or another port")
        try expect(check("ftp://example.com/") == .notSecure && check("file:///etc/passwd") == .notAnAddress && check("data:text/plain,hi") == .notAnAddress, "other schemes")
        try expect(check("https://example.com@example.org/") == .notAnAddress && check("https://a:b@example.com/") == .notAnAddress, "a user name in it")
        try expect(check("https://sub.example.com/") == .notInManifest("sub.example.com"), "a host under an approved one is another host")
        try expect(check("https://example.com/", ["example.com"], []) == .notApproved("example.com"), "not approved")
        for url in ["https://example.com%2ecn/", "https://example.com\\@rayneo.com/", "https://rayneo%2ecom/", "https://\u{FF52}ayneo.com/", "https://example.com\u{3002}cn/", "https://8.8.8.8/", "https://1.1/", "https:///x"] {
            try expect(check(url) != nil, "\(url) must be refused")
        }
    }

    await test("hosted apps: every step of a redirect is judged, and the log names hosts only") {
        let log = Lines()
        let hosts: Set<String> = ["one.example", "two.example", "three.example"]
        let net = HostedFetch(app: "t", leave: .init(manifest: hosts, approved: ["one.example", "two.example"]), wires: .fake) { log.note($0) }
        FakeInternet.redirects = [
            "/two": "https://two.example/end", "/china": "https://files.example.com.cn/x", "/maker": "https://api.rayneo.com/x", "/unapproved": "https://three.example/",
            "/plain": "http://two.example/", "/far": "https://two.example/china", "/number": "https://8.8.8.8/",
        ]
        FakeInternet.asked.clear()
        let good = try await net.fetch(.init(url: "https://one.example/two?secret=1"))
        try expect(good.status == 200 && String(decoding: good.body, as: UTF8.self) == "{\"hello\":\"two.example\"}", "\(good)")
        try expect(good.headers["x-test"] == "yes" && good.headers["set-cookie"] == nil, "\(good.headers)")
        for (path, wanted) in [
            ("china", HostedNet.Refusal.never("files.example.com.cn")), ("maker", .never("api.rayneo.com")), ("unapproved", .notApproved("three.example")),
            ("plain", .notSecure), ("far", .never("files.example.com.cn")), ("number", .notAnAddress),
        ] {
            do {
                _ = try await net.fetch(.init(url: "https://one.example/" + path))
                throw Failed(message: "/\(path) was let through")
            } catch let refusal as HostedNet.Refusal { try expect(refusal == wanted, "/\(path): \(refusal)") }
        }
        // Asked for outright.
        for url in ["https://rayneo.cn/", "https://three.example/"] {
            do {
                _ = try await net.fetch(.init(url: url))
                throw Failed(message: "\(url) was let through")
            } catch is HostedNet.Refusal {}
        }
        try expect(Set(FakeInternet.asked.all) == ["one.example", "two.example"], "nothing else was ever asked: \(FakeInternet.asked.all)")
        try expect(log.all.contains("app t: request to one.example") && log.all.contains("app t: redirected to two.example"), "\(log.all)")
        try expect(log.all.contains { $0.contains("redirect refused, files.example.com.cn") } && log.all.contains { $0.contains("request refused, rayneo.cn") }, "\(log.all)")
        try expect(!log.all.contains { $0.contains("secret") || $0.contains("/two") }, "\(log.all)")
        do {
            _ = try await net.fetch(.init(url: "https://one.example/large"))
            throw Failed(message: "an answer over 1 MB was taken")
        } catch is HostedCanvas.Problem {}
        net.close()
    }

    await test("hosted apps: an app has no network, no page, no files and no way to make code from text") {
        let names = """
        ['fetch', 'XMLHttpRequest', 'WebSocket', 'EventSource', 'Worker', 'navigator', 'document', 'window', 'location', 'indexedDB', 'localStorage',
         'require', 'process', 'importScripts', 'load', 'readFile', 'eval', 'Function', 'WebAssembly', 'SharedArrayBuffer', 'Atomics', 'ShadowRealm', '$vm', 'native', 'call',
         'self', 'postMessage', 'addEventListener', 'onmessage', 'close', 'caches', 'crypto', 'performance', 'BroadcastChannel', 'MessageChannel', 'EventTarget', 'Blob', 'Request', 'Response', 'Headers', 'AbortController', 'FormData', 'ReadableStream', 'structuredClone',
         'WebTransport', 'RTCPeerConnection', 'OffscreenCanvas', 'FileReader', 'Notification', 'queueMicrotask', 'requestAnimationFrame', 'FinalizationRegistry', 'WorkerGlobalScope']
        """
        // The manifest names a host; nobody has approved it, so it is as if it had none.
        let (_, said) = try app("""
        const there = \(names).filter((name) => typeof globalThis[name] !== 'undefined');
        const made = [];
        const ways = {
          a: () => (function () {}).constructor('return 1')(), b: () => (async () => {}).constructor('return 1')(), c: () => Object.getPrototypeOf(function* () {}).constructor('yield 1'),
          d: () => setTimeout('made.push(1)', 1), e: () => Reflect.construct((function () {}).constructor, ['return 1']), f: () => [].map.constructor('return 1')(),
          g: () => { class X extends (function () {}).constructor {} ; return new X('return 1')(); }, h: () => (0, eval)('1'), i: () => new Function('return 1')(),
        };
        for (const way of Object.keys(ways)) { try { ways[way](); made.push(way); } catch (_) {} }
        console.log('there', there, 'made', made, 'iolocal', Object.keys(iolocal), 'rapp', typeof rapp.fetch, typeof iolocal.calendar);
        let later = 'refused';
        import('https://one.example/x.js').then(() => { later = 'imported'; }, () => {});
        setTimeout(() => console.log('import', later), 100);
        """, ",\"networkHosts\":[\"one.example\"],\"permissions\":[\"microphone\",\"iolocal.calendar\"]")
        try await until("the app's two lines") { said.logs.count == 2 || said.ended != nil }
        try expect(said.ended == nil, "\(said.all)")
        try expect(said.logs[0].contains("there [] made [] iolocal"), said.logs[0])
        try expect(!said.logs[0].contains("fetch") && said.logs[0].hasSuffix("rapp undefined undefined"), said.logs[0])
        try expect(said.logs[1].hasSuffix("import refused"), said.logs[1])

        // Approved, it is there, reaches that host, and is told in words why not another.
        FakeInternet.asked.clear()
        FakeInternet.redirects = ["/china": "https://files.example.cn/"]
        let (_, fetched) = try app("""
        (async () => {
          const answer = await iolocal.fetch('https://one.example/x');
          console.log(answer.ok, answer.status, (await answer.json()).hello);
          for (const url of ['https://two.example/', 'https://rayneo.com/', 'https://one.example/china']) {
            try { await rapp.fetch(url); console.log('through', url); } catch (error) { console.log(error.message); }
          }
          console.log(typeof fetch, 'done');
        })();
        """, ",\"networkHosts\":[\"one.example\",\"rayneo.com\"]", grants: .init(hosts: ["one.example", "rayneo.com", "two.example"]))
        try await until("the app's requests") { fetched.logs.contains { $0.hasSuffix("undefined done") } }
        let text = fetched.logs.joined(separator: "\n")
        try expect(text.contains("true 200 one.example") && text.contains("two.example is not in the app's manifest"), text)
        try expect(text.contains("Refused: rayneo.com is on the list") && text.contains("Refused: files.example.cn is on the list") && !text.contains("through"), text)
        try expect(Set(FakeInternet.asked.all) == ["one.example"], "\(FakeInternet.asked.all)")
    }

    await test("hosted apps: addresses, text and Base64 can be worked out, by things that reach nothing") {
        let (sandbox, said) = try app("""
        const checks = {
          url: () => new URL('../b?x=1#y', 'https://one.example:443/a/c').href === 'https://one.example/b?x=1#y',
          parts: () => { const u = new URL('https://one.example/a?b=1'); u.searchParams.set('q', 'caf\\u00e9 & tea'); return u.search === '?b=1&q=caf%C3%A9+%26+tea' && u.host === 'one.example'; },
          bad: () => { try { new URL('no address'); return false; } catch (error) { return error instanceof TypeError; } },
          can: () => URL.canParse('https://one.example') && !URL.canParse('no'),
          search: () => { const p = new URLSearchParams({ a: 1, b: 'x y' }); p.append('a', 2); return String(p) === 'a=1&b=x+y&a=2' && p.getAll('a').join() === '1,2'; },
          btoa: () => btoa('user:pass') === 'dXNlcjpwYXNz', atob: () => atob('dXNlcjpwYXNz') === 'user:pass',
          wide: () => { try { btoa('\\u20ac'); return false; } catch (_) { return true; } },
          encoder: () => new TextEncoder().encode('\\u20ac').join() === '226,130,172', decoder: () => new TextDecoder().decode(new Uint8Array([226, 130, 172])) === '\\u20ac',
          component: () => decodeURIComponent(encodeURIComponent('a/b \\u20ac')) === 'a/b \\u20ac' && encodeURI('a b') === 'a%20b',
          // None of them leads back to what was taken out.
          objects: () => URL.createObjectURL === undefined && URL.revokeObjectURL === undefined && Reflect.ownKeys(URL).every((name) => ['length', 'name', 'prototype', 'canParse', 'parse'].includes(name)),
          code: () => [URL, URLSearchParams, TextEncoder, TextDecoder, atob, btoa].every((one) => { try { one.constructor('return 1')(); return false; } catch (_) { return true; } }),
        };
        console.log('wrong:', Object.keys(checks).filter((name) => { try { return !checks[name](); } catch (error) { return true; } }).join() || 'none');
        """)
        try await until("the answer") { said.logs.count == 1 || said.ended != nil }
        try expect(said.logs.first?.hasSuffix("wrong: none") == true, "\(said.all)")
        sandbox.stop()
    }

    await test("hosted apps: an address made with URL is held to the same hosts as one that is typed") {
        FakeInternet.asked.clear()
        FakeInternet.addresses.clear()
        FakeInternet.redirects = [:]
        let (_, said) = try app("""
        (async () => {
          const good = new URL('/find', 'https://one.example');
          good.search = new URLSearchParams({ q: 'caf\\u00e9 & tea', n: 3 });
          console.log('good', (await iolocal.fetch(good)).status, (await iolocal.fetch(good.href)).status);
          const moved = new URL('https://one.example/x');
          moved.host = 'two.example';
          class Sly extends URL { get href() { return 'https://one.example/'; } }
          const bad = [new URL('https://two.example/'), moved, new URL('//rayneo.com/x', 'https://one.example'), new URL('https://one.example@two.example/'), new URL('https://me@one.example/'),
            new URL('http://one.example/'), new URL('https://one.example:8443/'), new URL('https://files.example\\u3002cn/'), new URL('https://127.0.0.1/'), new URL('http://192.168.1.20/'), new URL('data:text/plain,hi'),
            new URL('https://api.approved.example/'), new Sly('https://two.example/')];
          let same = 0;
          for (const url of bad) {
            const words = [];
            for (const form of [url, URL.prototype.toString.call(url)]) try { await iolocal.fetch(form); words.push('through ' + form); } catch (error) { words.push(error.message); }
            if (words.every((text) => text.startsWith('Refused: ')) && words[0] === words[1]) same += 1; else console.log('odd', words);
          }
          console.log('refused', same, 'of', bad.length);
          // It is asked for its text once, and that text is what is judged and used.
          let turn = 0;
          const shifty = { toString: () => (turn++ ? 'https://two.example/' : 'https://one.example/once') };
          console.log('shifty', (await iolocal.fetch(shifty)).status, turn);
        })();
        """, ",\"networkHosts\":[\"one.example\",\"rayneo.com\",\"api.approved.example\"]", grants: .init(hosts: ["one.example", "rayneo.com", "two.example"]))
        try await until("the requests") { said.logs.contains { $0.contains("shifty") } || said.ended != nil }
        let text = said.logs.joined(separator: "\n")
        try expect(text.contains("good 200 200") && text.contains("refused 13 of 13") && text.contains("shifty 200 1") && !text.contains("odd"), text)
        try expect(Set(FakeInternet.asked.all) == ["one.example"], "\(FakeInternet.asked.all)")
        try expect(FakeInternet.addresses.all == ["https://one.example/find?q=caf%C3%A9+%26+tea&n=3", "https://one.example/find?q=caf%C3%A9+%26+tea&n=3", "https://one.example/once"], "\(FakeInternet.addresses.all)")
    }

    await test("hosted apps: an error nobody catches ends the app, a drawing over a limit too, and one in a promise does not") {
        for (what, script, words) in [
            ("at the start", "throw new Error('one')", "one"), ("in a timer", "setTimeout(() => { throw new Error('two'); }, 100)", "two"),
            ("a drawing", "iolocal.draw((c) => { for (let i = 0; i < 97; i++) c.dot(1, 1, 1); })", "Not drawn"), ("a name that is not there", "structuredClone({})", "structuredClone"),
        ] {
            let (_, said) = try app(script)
            try await until(what) { said.ended != nil }
            let why = (said.ended ?? nil) ?? ""
            try expect(why.hasPrefix("The app failed: ") && why.contains(words), "\(what): \(why)")
        }
        let (sandbox, said) = try app("Promise.reject(new Error('lost')); (async () => { await null; iolocal.draw((c) => c.icon('nose', 1, 1)); })(); setTimeout(() => console.log('goes on'), 300);")
        try await until("it goes on") { said.logs.count == 1 || said.ended != nil }
        try expect(said.ended == nil && said.logs.first?.hasSuffix("goes on") == true && said.frames == 0, "\(said.all)")
        sandbox.stop()
    }

    await test("hosted apps: an app that never comes to an end is stopped, however it goes about it") {
        let scripts = [
            "a loop": "for (;;) {}",
            "a loop that catches": "for (;;) { try { for (;;) {} } catch (_) {} }",
            "a loop in finally": "try { for (;;) {} } finally { for (;;) {} }",
            "promises without end": "const again = () => Promise.resolve().then(again); again();",
            "await without end": "(async () => { for (;;) await null; })();",
            "calls without end": "const f = () => f(); for (;;) { try { f(); } catch (_) {} }",
            "a slow pattern": "for (;;) /(a+)+$/.test('a'.repeat(40) + 'b');",
            "a slow sort": "for (;;) Array.from({ length: 200000 }, Math.random).sort();",
            "drawing without end": "for (;;) iolocal.draw((c) => c.text('x', 1, 1));",
            "memory": "const kept = []; for (;;) kept.push(new Uint8Array(1 << 22).fill(1));",
            // One step of the engine's own that has no end, and one that all but has none.
            "a search without end": "Array.prototype.indexOf.call({ length: 2 ** 53 - 1 }, 1);",
            "a search without end that catches": "for (;;) { try { Array.prototype.indexOf.call({ length: 2 ** 53 - 1 }, 1); } catch (_) {} }",
            "strings": "let s = 'abc'; const kept = []; for (;;) { kept.push(Array.from({ length: 1000 }, (_, i) => s + i)); }",
        ]
        for (name, script) in scripts.sorted(by: { $0.key < $1.key }) {
            let start = Date()
            let (sandbox, said) = try app(script)
            var its: pid_t?
            try await until(name, seconds: 15) { its = process(of: sandbox) ?? its; return said.ended != nil }
            try expect((said.ended ?? nil)?.hasPrefix("The app was stopped") == true, "\(name): \(String(describing: said.ended))")
            let stopped = Date()
            guard let its, its > 0 else { throw Failed(message: "\(name): it never had a process") }
            try await until("\(name): its process \(its) is gone") { !runs(its) }
            log("     \(name): stopped after \(Int(stopped.timeIntervalSince(start) * 1000)) ms, its process gone \(Int(Date().timeIntervalSince(stopped) * 1000)) ms later")
        }
        // In the middle of its life, and then nothing more of it runs.
        let (sandbox, said) = try app("let n = 0; setInterval(() => console.log('tick'), 100); iolocal.on('press', () => { for (;;) n++; });")
        try await until("a tick") { said.logs.count >= 1 }
        sandbox.press()
        try await until("stopped") { said.ended != nil }
        let lines = said.logs.count
        sandbox.press()
        sandbox.turn(1)
        try await Task.sleep(for: .milliseconds(300))
        try expect(said.logs.count == lines && said.all.count { if case .ended = $0 { true } else { false } } == 1, "\(said.all)")
        // Busy, though never for long at a time: too large a share of the processor.
        let (_, busy) = try app("setInterval(() => { const end = Date.now() + 180; while (Date.now() < end) {} }, 100);")
        try await until("stopped for its share", seconds: 12) { busy.ended != nil }
        try expect((busy.ended ?? nil)?.contains("too busy") == true, "\(String(describing: busy.ended))")
    }

    await test("hosted apps: each app has a process of its own, which is gone when the app is closed, let go, or ended by iOS") {
        let (one, first) = try app("let n = 0; iolocal.on('press', () => console.log('one', ++n)); iolocal.on('stop', () => console.log('bye'));")
        let (two, second) = try app("setInterval(() => console.log('two'), 200);")
        try await until("both run") { process(of: one) ?? 0 > 0 && !second.logs.isEmpty }
        guard let its = process(of: one), let other = process(of: two) else { throw Failed(message: "no process") }
        try expect(its != other && its != getpid() && runs(its) && runs(other), "\(its), \(other)")
        one.press()
        one.press()
        one.stop()
        try await until("closed") { first.ended != nil }
        try expect(first.logs.map { $0.suffix(5) } == ["one 1", "one 2", ": bye"] && first.ended == .some(nil), "in order, and a word at the end: \(first.all)")
        try await until("its process is gone") { !runs(its) }
        try expect(runs(other), "the other goes on")
        // Killed from outside, as iOS does for memory: the app is over, in words.
        kill(other, SIGKILL)
        try await until("told") { second.ended != nil }
        try expect((second.ended ?? nil)?.hasPrefix("The app was stopped: iOS ended it") == true, "\(second.all)")
        // Let go without a word.
        var held: HostedSandbox? = HostedSandbox(try ZipMaker.app("setInterval(() => {}, 100);"), report: { _ in })
        held?.start()
        var third: pid_t = 0
        try await until("a third runs") { third = held.flatMap { process(of: $0) } ?? 0; return third > 0 }
        held = nil
        try await until("the third is gone") { !runs(third) }
    }

    await test("hosted apps: the place an app runs in reaches nothing by itself, even with everything a worker has") {
        let door = try Doorbell()
        defer { door.stop() }
        try await until("the doorbell is up") { door.port != 0 }
        let at = "127.0.0.1:\(door.port)"
        // Not an app: the worker as it is, with nothing taken out.
        let tries = """
        onmessage = async (event) => {
          if (event.data === 0) return;
          const got = [], keep = async (name, work) => { try { await work(); got.push(name); } catch (_) {} };
          const wait = (thing, good) => new Promise((yes, no) => { thing['on' + good] = yes; thing.onerror = no; thing.onclose = no; setTimeout(no, 700); });
          await keep('fetch', () => fetch('http://\(at)/fetch', { mode: 'no-cors' }));
          await keep('xhr', () => { const x = new XMLHttpRequest(); x.open('GET', 'http://\(at)/xhr', false); x.send(); });
          await keep('socket', () => wait(new WebSocket('ws://\(at)/socket'), 'open'));
          await keep('events', () => wait(new EventSource('http://\(at)/events'), 'open'));
          await keep('script', () => importScripts('http://\(at)/script'));
          await keep('import', () => import('http://\(at)/import'));
          await keep('worker', () => wait(new Worker('http://\(at)/worker'), 'message'));
          await keep('blob', () => wait(new Worker(URL.createObjectURL(new Blob(['postMessage(1)']))), 'message'));
          await keep('eval', () => (0, eval)('1'));
          await keep('function', () => new Function('return 1')());
          await keep('other file', async () => { if (!(await fetch('secret')).ok) throw 0; });
          await keep('own', async () => { if (!(await fetch('main.js')).ok) throw 0; });
          postMessage([0, 0, got.join()]);
        };
        """
        var there = false, got: String?
        let room = HostedRoom(files: ["/worker.js": tries, "/main.js": "1"], rules: try await HostedRoom.rules(), opened: { there = true }, gone: {}) { _, _, _, reply in reply("") }
        try await until("the page") { there }
        room.work("try", 0, "") { got = $0?.trouble ?? "nothing came back" }
        try await until("its tries", seconds: 20) { got != nil }
        try await Task.sleep(for: .milliseconds(500))
        try expect(got == "own" && door.rung.all.isEmpty, "through: \(got ?? ""); heard: \(door.rung.all)")
        room.close()
    }

    await test("hosted apps: import is out of use however it is written, and nothing of an app's runs unasked") {
        let ways = ["import('x')", "import ('x')", "import/* a */('x')", "import/*(*/ // b\n ('x')", "import\u{A0}\u{2028}('x')", "import<!-- c\n('x')", "import.meta", "[...import('x')]", "import\n--> d\n('x')"]
        for way in ways { try expect(!HostedPrelude.withoutImports("a; " + way).contains("import(") && HostedPrelude.withoutImports("a; " + way).contains(HostedPrelude.noImport), way) }
        for fine in ["important(1)", "reimport(1)", "$import(1)", "const s = 'import this'", "imports.x", "export default 1"] {
            try expect(HostedPrelude.withoutImports(fine) == fine, "\(fine) became \(HostedPrelude.withoutImports(fine))")
        }
        let (sandbox, said) = try app("""
        const names = new Set();
        for (let o = globalThis; o && o !== Object.prototype; o = Object.getPrototypeOf(o)) for (const name of Reflect.ownKeys(o)) if (globalThis[name] !== undefined) names.add(String(name));
        const language = ['Object','Array','Number','String','Symbol','Date','Promise','Error','JSON','Math','Map','Set','Proxy','Reflect','Intl','RegExp','BigInt','Boolean','WeakMap','WeakSet','WeakRef','DataView','Iterator','Temporal'];
        console.log([...names].filter((n) => !language.includes(n) && !/Error$|Array$|ArrayBuffer$|^(is|parse|encode|decode)[A-Z]|scape$/.test(n)).sort().join());
        """)
        try await until("the names") { said.logs.count == 1 || said.ended != nil }
        try expect(said.logs.first?.hasSuffix(": Infinity,NaN,TextDecoder,TextEncoder,URL,URLSearchParams,__appRuntimeMeta,atob,btoa,clearInterval,clearTimeout,console,globalThis,importIsNotAllowed,iolocal,rapp,setInterval,setTimeout") == true, "\(said.all)")
        sandbox.stop()
        // One that would go on from one import to the next, unasked, is one that has no end.
        let (_, chain) = try app("const again = () => import('main.js').then(again, again); again();")
        try await until("stopped") { chain.ended != nil }
        try expect((chain.ended ?? nil)?.hasPrefix("The app was stopped") == true, "\(chain.all)")
    }

    await test("hosted apps: timers have a floor and a limit, and stand still off the display") {
        let (sandbox, said) = try app("""
        let n = 0, many = 0;
        setInterval(() => { n += 1; }, 0);
        try { for (;;) { setInterval(() => {}, 1000); many += 1; } } catch (_) {}
        setTimeout(() => console.log('in a second', n, 'more', many), 1000);
        iolocal.on('pause', () => console.log('paused'));
        iolocal.on('resume', () => { n = 0; console.log('resumed'); });
        iolocal.on('press', () => console.log('now', n));
        """)
        try expect(said.ended == nil, "\(said.all)")
        try await until("a second", seconds: 3) { said.logs.count == 1 || said.ended != nil }
        let words = said.logs.first?.split(separator: " ").compactMap { Int($0) } ?? []
        // With fifteen more timers there is no room for the one after them.
        try expect(said.ended != nil || (words.count == 2 && (6...10).contains(words[0])), "\(said.all)")
        sandbox.stop()

        let (still, heard) = try app("""
        let n = 0; setInterval(() => { n += 1; }, 100);
        iolocal.on('resume', () => { console.log('at', n); });
        """)
        try await Task.sleep(for: .milliseconds(350))
        still.pause()
        try await Task.sleep(for: .milliseconds(1000))
        still.resume()
        try await until("resumed") { heard.logs.count == 1 }
        let at = Int(heard.logs[0].split(separator: " ").last ?? "") ?? 99
        try expect((1...4).contains(at), "while paused it counted on to \(at)")
        still.stop()
    }

    await test("hosted apps: a file made to do harm is refused") {
        let script = ZipMaker.File(name: "main.js", data: Data("1".utf8)), manifest = ZipMaker.manifest()
        func refused(_ what: String, _ files: [ZipMaker.File]) throws {
            do {
                _ = try HostedPackage(ZipMaker.make(files))
                throw Failed(message: "\(what) was taken")
            } catch let problem as HostedPackage.Problem { log("     \(what): \(problem.words)") }
        }
        let good = try HostedPackage(ZipMaker.make([manifest, script]))
        try expect(good.id == "local.test.app" && good.name == "Test" && good.signer == .none && good.hosts.isEmpty, "\(good)")
        for name in ["../main.js", "res/../../x", "/etc/passwd", "a\\..\\b", "C:x", "a//b", "./a", "a\u{0}b", ".."] {
            try refused("the name \(name.debugDescription)", [manifest, script, .init(name: name, data: Data())])
        }
        try refused("a second main.js", [manifest, script, script])
        try refused("a second main.js in capitals", [manifest, script, .init(name: "MAIN.js", data: Data())])
        try refused("a link", [manifest, script, .init(name: "res/a", data: Data("/etc".utf8), mode: 0xA1FF)])
        try refused("an encrypted file", [manifest, script, .init(name: "res/a", data: Data([1]), flags: 1)])
        try refused("another name inside than in the list", [manifest, .init(name: "main.js", data: Data([49]), localName: "evil.js")])
        try refused("a wrong checksum", [manifest, .init(name: "main.js", data: Data([49]), crc: 7)])
        try refused("no manifest", [script])
        try refused("no script", [manifest])
        try refused("a manifest too long", [.init(name: "manifest.json", data: Data("{\"package\":\"a.b\"}".utf8) + Data(repeating: 32, count: 20000)), script])
        try refused("a script too long", [manifest, .init(name: "main.js", data: Data(repeating: 32, count: HostedPackage.maxScriptBytes + 1))])
        try refused("a script that is not text", [manifest, .init(name: "main.js", data: Data([0xFF, 0xFE, 0x00]))])
        try refused("too many files", [manifest, script] + (0..<255).map { .init(name: "res/\($0)", data: Data()) })
        try refused("more than it may unpack to", [manifest, script, .init(name: "res/a", data: Data([3, 0]), method: 8, size: 9 << 20)])
        // Bombs: ten million zeros that say they are ten, and that say what they are.
        let zeros = try (Data(count: 10_000_000) as NSData).compressed(using: .zlib) as Data
        try refused("a bomb that lies", [manifest, .init(name: "main.js", data: zeros, method: 8, size: 10)])
        try refused("a bomb that does not", [manifest, .init(name: "main.js", data: zeros, method: 8, size: 10_000_000)])
        try refused("a package name that is a path", [ZipMaker.manifest(id: "../../x.y"), script])
        // Cut short anywhere, or with any byte changed, it never brings Lens down.
        let whole = ZipMaker.make([manifest, script])
        for cut in 0..<whole.count { try expect((try? HostedPackage(whole.prefix(cut))) == nil, "cut at \(cut)") }
        for at in whole.indices { for bit in [0x01, 0x80, 0xFF] as [UInt8] { var bad = whole; bad[at] ^= bit; _ = try? HostedPackage(bad) } }
        do {
            _ = try HostedPackage(Data(count: HostedPackage.maxFileBytes + 1))
            throw Failed(message: "a file over 4 MB was taken")
        } catch is HostedPackage.Problem {}

        let asks = try ZipMaker.app("1", ",\"networkHosts\":[\"Example.com\",\"api.rayneo.com\",\"x.cn\",\"10.0.0.1\"],\"permissions\":[\"microphone\"]")
        try expect(asks.hosts == ["example.com"] && asks.refusedHosts == ["api.rayneo.com", "x.cn", "10.0.0.1"] && asks.notOffered == ["microphone"], "\(asks)")
    }

    await test("hosted apps: the signature is read and shown, not required, and must fit the files if it is there") {
        let key = Curve25519.Signing.PrivateKey(), other = Curve25519.Signing.PrivateKey()
        let files = [ZipMaker.manifest(), .init(name: "main.js", data: Data("1".utf8))]
        func hex(_ data: Data) -> String { SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined() }
        func signed(_ files: [ZipMaker.File], by signer: Curve25519.Signing.PrivateKey, over list: [ZipMaker.File]) throws -> Data {
            let rows = list.map { "{\"path\":\"\($0.name)\",\"size\":\($0.data.count),\"sha256\":\"\(hex($0.data))\"}" }.joined(separator: ",")
            let payload = Data("{\"schemaVersion\":2,\"package\":\"local.test.app\",\"files\":[\(rows)]}".utf8), type = "application/vnd.rayneo.rpk.manifest.v2+json"
            let sig = try signer.signature(for: Data("DSSEv1 \(type.utf8.count) \(type) \(payload.count) ".utf8) + payload)
            let json = """
            {"payloadType":"\(type)","payload":"\(payload.base64EncodedString())","signer":{"algorithm":"Ed25519","publicKey":"\(key.publicKey.rawRepresentation.base64EncodedString())"},
            "signatures":[{"sig":"\(sig.base64EncodedString())"}]}
            """
            return ZipMaker.make(files + [.init(name: "META-INF/rpk-signature.json", data: Data(json.utf8))])
        }
        let whose = hex(key.publicKey.rawRepresentation)
        try expect(try HostedPackage(signed(files, by: key, over: files)).signer == .key(whose), "signed")
        let changed = [files[0], ZipMaker.File(name: "main.js", data: Data("2".utf8))]
        for (what, data) in try [
            ("a changed file", signed(changed, by: key, over: files)), ("another's key", signed(files, by: other, over: files)),
            ("a file it does not name", signed(files + [.init(name: "extra.js", data: Data())], by: key, over: files)),
        ] {
            do {
                _ = try HostedPackage(data)
                throw Failed(message: "\(what) was taken")
            } catch is HostedPackage.Problem {}
        }
    }

    await test("hosted apps: a drawing over a limit is refused in words, and the app may go on") {
        let (_, said) = try app("""
        const tries = {
          many: (c) => { for (let i = 0; i < 97; i++) c.dot(1, 1, 1); }, far: (c) => c.line(0, 0, 5000, 0), thin: (c) => c.line(0, 0, 5, 0, { width: 1 }),
          icon: (c) => c.icon('nose', 1, 1), icons: (c) => { for (let i = 0; i < 10; i++) c.icon('apps', 50, 50); }, nan: (c) => c.dot(NaN, 1, 1),
          big: (c) => c.bitmap(new Uint8Array(65), 0, 0, 65, 1), short: (c) => c.bitmap([1, 1], 0, 0, 2, 2), tone: (c) => c.dot(1, 1, 1, { tone: 'loud' }), digits: (c) => c.number('12a', 0, 0),
        };
        for (const name of Object.keys(tries)) { try { iolocal.draw(tries[name]); console.log(name, 'DRAWN'); } catch (error) { console.log(name, error.message); } }
        iolocal.draw((c) => c.text('fine \\u0928', 270, 100).clip(0, 0, 9, 9).bitmap([0, 1, 2, 3], 1, 1, 4, 1, { bits: 2 }).unclip());
        """)
        try await until("a frame") { said.frames == 1 }
        try expect(said.logs.count == 10 && !said.logs.contains { $0.contains("DRAWN") }, said.logs.joined(separator: "\n"))
        guard case .frame(let data) = said.all.last else { throw Failed(message: "\(said.all)") }
        // The very bytes the glasses' side reads: text, clip, a two-bit picture, unclip.
        let wanted: [UInt8] = [1, 1, 14, 1, 100, 0, 0b0000_0110, 5] + Array("fine ".utf8) + [9, 0, 0, 0, 0, 9, 0, 9, 0, 8, 1, 0, 1, 0, 4, 1, 2, 3, 0b00_01_10_11, 10]
        try expect([UInt8](data) == wanted, "\([UInt8](data))")
    }

    await hostedSettingsTests()
    await hostedHomeTests()
    await hostedStorageTests()
    await hostedOnTheGlasses()
    await hostedHomeControl()
    await hostedAsteroids()
}

/// The sample apps, run here and drawn by the firmware's code on the other end of the pipe.
@MainActor func hostedOnTheGlasses() async {
    guard let folder = ProcessInfo.processInfo.environment["LENS_HOSTED_APPS"] else { return log("skip the sample apps: LENS_HOSTED_APPS is not set") }
    func package(_ name: String) throws -> HostedPackage {
        try HostedPackage(Data(contentsOf: URL(filePath: folder).appending(path: name + ".rpk")))
    }
    func picture(_ name: String) async {
        // The change from one screen to the next is over by then.
        await responder.command("T 700")
        await responder.command("V " + name)
    }
    func pass(_ ms: Int) async { await responder.command("T \(ms)") }
    let journal = Lines()
    let states = Lines()
    let runner = Stage.shared.play(journal: journal, states: states)
    // Time passes on the glasses only when it is told to; and what they send comes with it.
    let clock = Task { while !Task.isCancelled { await pass(50); try? await Task.sleep(for: .milliseconds(50)) } }
    defer { clock.cancel() }

    let day = 86400.0, noon = Date().timeIntervalSince1970
    let entries = [
        HostedSandbox.Entry(title: "Roadmap review with the whole firmware team", start: (noon + 25 * 60 - 20) * 1000, end: (noon + 85 * 60) * 1000),
        HostedSandbox.Entry(title: "Pick up from school", start: (noon + 200 * 60 - 20) * 1000, end: (noon + 230 * 60) * 1000),
        HostedSandbox.Entry(title: "Dentist", start: (noon + 2 * day) * 1000, end: (noon + 2 * day + 3600) * 1000),
    ]
    func offer(_ names: [(String, HostedSandbox.Grants)]) async throws {
        await runner.offer(try names.enumerated().map { at, app in
            let package = try package(app.0)
            return .init(offer: .init(id: UInt16(at + 1), icon: HostedCanvas.iconID(package.icon) ?? 0, name: package.name), package: package, grants: app.1)
        })
    }

    await test("hosted apps on the glasses: the list, the stopwatch run by the crown, and each screen drawn by the firmware") {
        await wearer("apps")
        try await shows("an empty list") { $0[0] == "Hosted list" && $0[1] == "" }
        await picture("list_empty")
        try await offer([("stopwatch", .init()), ("next-events", .init(calendar: { Array(entries.prefix($0)) })), ("rapp-counter", .init())])
        try await shows("three apps") { $0.count > 3 && Array($0[1...3]) == ["> Stopwatch", "  Next events", "  Rapp counter"] }
        await picture("list_three")
        await wearer("press")
        try await shows("the watch at zero") { $0.contains("0:00") && $0.contains("Press: start") }
        await picture("stopwatch_ready")
        await wearer("press")
        try await shows("running") { $0.contains("Running") }
        try await shows("two seconds") { $0.contains("0:02") }
        await wearer("down")
        try await shows("a lap") { $0.contains { $0.hasPrefix("Lap 1: 0:0") } }
        await picture("stopwatch_running")
        await wearer("press")
        let stopped = try await shows("stopped") { $0.contains("Stopped") }
        try expect(stopped.contains { $0.wholeMatch(of: /0:0\d\.\d/) != nil }, "\(stopped)")
        await picture("stopwatch_stopped")
        try expect(journal.all.contains("app local.example.stopwatch 1.0.0: opened"), "\(journal.all)")
    }

    await test("hosted apps on the glasses: of two quick presses the app has the first and nothing opens over it, and a long press goes home") {
        // Two would have started the watch and stopped it again.
        await wearer("double")
        try await shows("the watch goes on") { $0.contains("Running") }
        await wearer("press")
        let before = try await shows("stopped again") { $0.contains("Stopped") }
        await wearer("long")
        try await shows("home") { $0[0].hasPrefix("Dashboard") }
        try await until("the app stands still") { states.all.last == "waiting(\"local.example.stopwatch\")" }
        // Opened again soon, it is the same app, with the same time on it.
        await wearer("apps", "press")
        let again = try await shows("the watch as it was left") { $0.contains("Stopped") }
        try expect(Array(again.dropFirst()) == Array(before.dropFirst()), "\(again) and before \(before)")
        await wearer("long")
        try await until("let go after a while", seconds: 5) { states.all.last == "none" }
    }

    await test("hosted apps on the glasses: the next three events come from Lens, and only with leave") {
        await wearer("apps", "down", "press")
        let screen = try await shows("three events") { $0.contains("Pick up from school") && $0.contains("Dentist") }
        try expect(screen.contains("in 25 min") && screen.contains { $0.hasPrefix("Roadmap review") }, "\(screen)")
        await picture("next_events")
        await wearer("down")
        try await shows("the second") { $0.contains("in 3 h 20 min") }
        await picture("next_events_second")
        // Leave taken back while it is open: the app is stopped.
        try await offer([("stopwatch", .init()), ("next-events", .init())])
        try await shows("closed, and home") { $0[0].hasPrefix("Dashboard") }
        await wearer("apps", "down", "press")
        try await shows("told so") { $0.contains("Allow the calendar for this app in Lens") }
        await picture("next_events_no_leave")
        await wearer("long")
    }

    await test("hosted apps on the glasses: a file in RayNeo's form, using only the parts of rapp there are, runs as it is") {
        try await offer([("rapp-counter", .init())])
        await wearer("apps", "press")
        try await shows("nought") { $0.contains("0") && $0.contains("Turn to count, press for zero.") }
        await wearer("down", "down", "down", "up")
        try await shows("two") { $0.contains("2") }
        try await shows("a timer that draws") { $0.contains { $0.wholeMatch(of: /COUNTER \d+ s/) != nil || $0.wholeMatch(of: /COUNTER  \d+ s/) != nil } }
        await picture("rapp_counter")
        await wearer("press")
        try await shows("nought again") { $0.contains("0") }
        await wearer("long")
        // One built with RayNeo's own tools, that needs more: it is read, its signature fits, and
        // it stops with the name of what is missing.
        if let built = try? package("built") {
            guard case .key = built.signer else { throw Failed(message: "\(built.signer)") }
            await runner.offer([.init(offer: .init(id: 9, icon: 0, name: built.name), package: built, grants: .init())])
            await wearer("apps", "press")
            let screen = try await shows("why it stopped") { $0.contains { $0.contains("The app failed") } && $0.joined(separator: " ").contains("Lens does not have") }
            log("     an app built with RayNeo's tools: \(screen.dropFirst().joined(separator: " "))")
            await picture("missing_part")
            await wearer("long")
        }
    }

    await test("hosted apps on the glasses: one that hangs or draws like mad does no harm") {
        let hangs = try ZipMaker.app("iolocal.draw((c) => c.text('up', 270, 100)); iolocal.on('press', () => { for (;;) {} });", id: "local.test.hangs")
        let mad = try ZipMaker.app("""
        let n = 0; const paint = () => { n += 1; iolocal.draw((c) => { for (let y = 0; y < 5; y++) c.text(n + ' ' + 'word '.repeat(24), 0, 20 + 30 * y); }); };
        for (let i = 0; i < 10; i++) setInterval(paint, 100);
        """, id: "local.test.mad")
        await runner.offer([
            .init(offer: .init(id: 1, icon: 0, name: "Hangs"), package: hangs, grants: .init()), .init(offer: .init(id: 2, icon: 0, name: "Mad"), package: mad, grants: .init()),
        ])
        await wearer("apps", "press")
        try await shows("up") { $0.contains("up") }
        await wearer("press")
        try await shows("stopped, in words") { $0.contains { $0.hasPrefix("The app was stopped") } }
        await picture("stopped")
        // Nothing answers for it any more, so the glasses close it by themselves.
        await pass(11_000)
        try await shows("closed by the glasses") { $0[0].hasPrefix("Dashboard") }

        await wearer("apps", "down", "press")
        let first = try await shows("drawing") { $0.count > 5 }
        try await Task.sleep(for: .seconds(3))
        let last = await responder.screen()
        func rev(_ screen: [String]) -> Int { Int(screen[0].split(separator: "=").last ?? "") ?? 0 }
        let shown = rev(last) - rev(first)
        try expect((5...32).contains(shown), "a hundred screens a second drawn, \(shown) in 3 s shown")
        await wearer("long")
    }

    await test("hosted apps on the glasses: the app stops with the link") {
        let other = Responder(), alone = GlassesSession(transport: other, phone: phone)
        let quiet = HostedRunner(session: alone, note: { journal.note($0) })
        let run = Task { await quiet.run() }
        await alone.close()
        await run.value
        await wearer("home")
    }

    await test("hosted apps: one kept waiting without end by Lens itself is ended too, and another starts beside it") {
        let gate = DispatchSemaphore(value: 0)
        let (_, said) = try app("iolocal.calendar.next(1); console.log('went on');", ",\"permissions\":[\"iolocal.calendar\"]", grants: .init(calendar: { _ in gate.wait(); return [] }))
        try await until("ended", seconds: 12) { said.ended != nil }
        try expect((said.ended ?? nil)?.hasPrefix("The app was stopped") == true, "\(said.all)")
        let (next, last) = try app("console.log('here');")
        try await until("another runs") { last.logs.count == 1 }
        gate.signal()
        try await Task.sleep(for: .milliseconds(200))
        try expect(said.logs.isEmpty && said.all.count { if case .ended = $0 { true } else { false } } == 1, "\(said.all)")
        next.stop()
    }
}
