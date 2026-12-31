import Foundation
import Network

/// The rest of hosted apps: the form on the phone, addresses on the home network, what an app
/// saves, and the Home Assistant sample against a stand-in.

/// The keychain, for the tests.
final class FakeVault: HostedVault, @unchecked Sendable {
    var kept: [String: String] = [:]
    func read(_ name: String) throws -> String? { kept[name] }
    func write(_ secret: String?, _ name: String) throws { kept[name] = secret }
    func names() throws -> [String] { Array(kept.keys) }
}

/// Stands in for devices at home: a small web server on this machine. `answer` gets the request's
/// first line, its headers in small letters and its body, and gives the whole answer.
final class HomeDevice: @unchecked Sendable {
    typealias Answer = @Sendable (_ line: String, _ headers: [String: String], _ body: String) -> String
    private let listener: NWListener
    let heard = Lines()
    var port: UInt16 { listener.port?.rawValue ?? 0 }

    init(_ answer: @escaping Answer) throws {
        listener = try NWListener(using: .tcp, on: .any)
        listener.newConnectionHandler = { [heard] call in
            call.start(queue: .global())
            Self.read(call, Data()) { text in
                heard.note(text)
                let parts = text.components(separatedBy: "\r\n\r\n"), lines = parts[0].components(separatedBy: "\r\n")
                let headers = Dictionary(lines.dropFirst().map { line in
                    let at = line.firstIndex(of: ":") ?? line.endIndex
                    return (line[..<at].lowercased(), line[at...].dropFirst().trimmingCharacters(in: .whitespaces))
                }, uniquingKeysWith: { $1 })
                call.send(content: Data(answer(lines[0], headers, parts.dropFirst().joined(separator: "\r\n\r\n")).utf8), contentContext: .finalMessage, isComplete: true, completion: .contentProcessed { _ in })
            }
        }
        listener.start(queue: .global())
    }

    private static func read(_ call: NWConnection, _ sofar: Data, _ done: @escaping @Sendable (String) -> Void) {
        call.receive(minimumIncompleteLength: 1, maximumLength: 65536) { data, _, closed, _ in
            let all = sofar + (data ?? Data()), text = String(decoding: all, as: UTF8.self)
            if let end = text.range(of: "\r\n\r\n") {
                let length = text[..<end.lowerBound].lowercased().components(separatedBy: "content-length: ").dropFirst().first.flatMap { Int($0.prefix { $0.isNumber }) } ?? 0
                if text[end.upperBound...].utf8.count >= length { return done(text) }
            }
            if !closed { read(call, all, done) }
        }
    }

    func stop() { listener.cancel() }

    static func say(_ status: String, _ body: String = "", _ more: String = "") -> String {
        "HTTP/1.1 \(status)\r\nContent-Length: \(body.utf8.count)\r\n\(more)\r\n\(body)"
    }
}

/// Names and where they lead, for the tests; whatever they lead to is the device on this machine.
final class Neighbourhood: @unchecked Sendable {
    nonisolated(unsafe) var names: [String: [String]]
    /// Whether Tailscale is on.
    nonisolated(unsafe) var tailscale = true
    let asked = Lines(), dialled = Lines()
    let port: UInt16
    init(_ names: [String: [String]], port: UInt16) { (self.names, self.port) = (names, port) }
    var wires: HostedWires {
        HostedWires(classes: [FakeInternet.self], resolve: { [self] name in
            asked.note(name)
            return (names[name] ?? []).compactMap { HostedIP($0) }
        }, tailscaleIsOn: { [self] in tailscale }, tunnel: .loopback, dial: { [self] ip, port in
            dialled.note("\(ip.text) \(port)")
            return .hostPort(host: "127.0.0.1", port: NWEndpoint.Port(rawValue: self.port)!)
        })
    }
}

/// The one runner of the link's apps for all tests: a second one could not take the glasses' words
/// from the first. What it writes and where names lead is each test's own.
final class Stage: @unchecked Sendable {
    @MainActor static let shared = Stage()
    private let lock = NSLock()
    private var journal = Lines(), console = Lines(), states = Lines()
    private var town = Neighbourhood([:], port: 9)
    @MainActor private var runner: HostedRunner?

    private func now<T>(_ get: (Stage) -> T) -> T { lock.withLock { get(self) } }

    @MainActor func play(journal: Lines = Lines(), console: Lines = Lines(), states: Lines = Lines(), town: Neighbourhood = Neighbourhood([:], port: 9)) -> HostedRunner {
        lock.withLock { (self.journal, self.console, self.states, self.town) = (journal, console, states, town) }
        if let runner { return runner }
        let wires = HostedWires(classes: [FakeInternet.self], resolve: { await self.now { $0.town.wires }.resolve($0) }, tailscaleIsOn: { self.now { $0.town.tailscale } }, tunnel: .loopback, dial: { self.now { $0.town.wires }.dial($0, $1) })
        let new = HostedRunner(session: session, keep: .seconds(2), wires: wires, note: { words in self.now { $0.journal }.note(words) },
                               console: { _, words in self.now { $0.console }.note(words) }, changed: { state in self.now { $0.states }.note("\(state)") })
        runner = new
        Task { await new.run() }
        return new
    }
}

private let homeFields = """
,"settings":[{"key":"address","label":"Address","kind":"address","required":true},{"key":"token","label":"Token","kind":"secret","required":true},
{"key":"name","label":"Name","kind":"text"},{"key":"every","label":"Every","kind":"number","min":5,"max":60,"step":5,"default":15},{"key":"loud","label":"Loud","kind":"switch"},
{"key":"look","label":"Look","kind":"choice","options":["list",{"value":"big","label":"Large"}],"default":"list"}]
"""

private func scratch() -> URL { FileManager.default.temporaryDirectory.appending(path: "hosted-\(UUID().uuidString)", directoryHint: .isDirectory) }

@MainActor func hostedSettingsTests() async {
    await test("hosted apps: the form an app declares is read strictly, and what is wrong is said in words") {
        let fields = try ZipMaker.app("1", homeFields).fields
        try expect(fields.map(\.key) == ["address", "token", "name", "every", "loud", "look"] && fields[0].required && !fields[2].required, "\(fields)")
        try expect(fields[5].kind == .choice([.init(value: "list", label: "list"), .init(value: "big", label: "Large")]) && fields[3].preset == .number(15), "\(fields)")
        func field(_ more: String) -> String { ",\"settings\":[{\"key\":\"a\",\"label\":\"A\"\(more)}]" }
        let many = ",\"settings\":[" + (0..<25).map { "{\"key\":\"k\($0)\",\"label\":\"x\",\"kind\":\"text\"}" }.joined(separator: ",") + "]"
        for (what, more, words) in [
            ("not a list", ",\"settings\":{}", "has to be a list"), ("not an object", ",\"settings\":[1]", "field 1"), ("too many", many, "24 is the most"),
            ("no key", ",\"settings\":[{\"label\":\"A\",\"kind\":\"text\"}]", "needs a key"), ("a bad key", ",\"settings\":[{\"key\":\"__proto__\",\"label\":\"A\",\"kind\":\"text\"}]", "needs a key"),
            ("no label", ",\"settings\":[{\"key\":\"a\",\"kind\":\"text\"}]", "needs a label"), ("a long label", ",\"settings\":[{\"key\":\"a\",\"label\":\"\(String(repeating: "x", count: 61))\",\"kind\":\"text\"}]", "at most 60"),
            ("no kind", field(""), "the kind of"), ("another kind", field(",\"kind\":\"file\""), "the kind of"), ("an unknown word", field(",\"kind\":\"text\",\"requird\":true"), "\"requird\""),
            ("min for text", field(",\"kind\":\"text\",\"min\":1"), "\"min\""), ("min over max", field(",\"kind\":\"number\",\"min\":5,\"max\":1"), "below its max"), ("no step", field(",\"kind\":\"number\",\"step\":0"), "above zero"),
            ("a number that is a switch", field(",\"kind\":\"number\",\"min\":true"), "has to be a number"), ("required as text", field(",\"kind\":\"text\",\"required\":\"yes\""), "true or false"),
            ("a default outside", field(",\"kind\":\"number\",\"max\":5,\"default\":6"), "default"), ("a default of another sort", field(",\"kind\":\"switch\",\"default\":1"), "default"),
            ("a secret with a default", field(",\"kind\":\"secret\",\"default\":\"abc\""), "no default"), ("one option", field(",\"kind\":\"choice\",\"options\":[\"a\"]"), "2 to 20"),
            ("an option twice", field(",\"kind\":\"choice\",\"options\":[\"a\",\"a\"]"), "the same"), ("a default that is no option", field(",\"kind\":\"choice\",\"options\":[\"a\",\"b\"],\"default\":\"c\""), "default"),
            ("a public address as default", field(",\"kind\":\"address\",\"default\":\"http://8.8.8.8\""), "default"),
            ("two of one key", ",\"settings\":[{\"key\":\"a\",\"label\":\"A\",\"kind\":\"text\"},{\"key\":\"a\",\"label\":\"B\",\"kind\":\"text\"}]", "two fields"),
        ] {
            do {
                _ = try ZipMaker.app("1", more)
                throw Failed(message: "\(what) was taken")
            } catch let problem as HostedPackage.Problem { try expect(problem.words.contains(words), "\(what): \(problem.words)") }
        }
    }

    await test("hosted apps: each kind of field takes what fits it and says what does not") {
        let fields = try ZipMaker.app("1", homeFields).fields
        let (values, wrong) = HostedField.accept(["address": " HomeAssistant.local:8123/ ", "token": " abc.def ", "name": "", "every": "17", "loud": "true", "look": "big"], fields)
        try expect(wrong.isEmpty && values == ["address": .text("http://homeassistant.local:8123"), "token": .secret("abc.def"), "every": .number(15), "loud": .flag(true), "look": .text("big")], "\(wrong) \(values)")
        let bad = HostedField.accept(["address": "http://8.8.8.8:8123", "token": "a\nb", "name": String(repeating: "x", count: 1001), "every": "4", "look": "small"], fields).wrong
        try expect(Set(bad.keys) == ["address", "token", "name", "every", "look"] && bad["address"]!.contains("not on your home network") && bad["every"] == "At least 5.", "\(bad)")
        for no in ["http://1.2.3", "192.168.1.300", "http://a:b@hub.local", "ftp://hub.local", "http://hub.local/lovelace", "http://hub.local?x", "http://localhost:8123", "http://127.0.0.1", "http://[::1]", "http://[::ffff:192.168.1.1]",
                   "http://192.168.01.1", "http://0xC0A80101", "http://3232235777", "http://rayneo.local", "http://hub.example.cn", "http://hub.local:0", "http://hub.local:99999", "169.254.1.1", "100.128.0.1", "http://h\u{FF55}b.local", ""] {
            try expect((try? HostedHome.read(no)) == nil, "\(no) was taken")
        }
        for (typed, origin) in ["192.168.1.20": "http://192.168.1.20", "https://10.0.0.5:8443/": "https://10.0.0.5:8443", "http://[FD00::0:1]:81": "http://[fd00::1]:81", "HUB:8123": "http://hub:8123", "https://hub.local:443": "https://hub.local"] {
            let read = try HostedHome.read(typed).origin
            try expect(read == origin, "\(typed) became \(read)")
        }
    }

    await test("hosted apps: secrets are kept in the keychain only, print as nothing, and go with the app") {
        let suite = "hosted-test-\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }
        let vault = FakeVault(), values = HostedValues(defaults: defaults, vault: vault) { _ in HostedLists(storage: HostedStorage(folder: scratch())) }, fields = try ZipMaker.app("1", homeFields).fields
        let secret = "eyJhbGciOi.SECRET-token_123"
        try expect(values.settings("a.b", fields).missing == ["Address", "Token"] && values.settings("a.b", fields).values == ["every": .number(15), "loud": .flag(false), "look": .text("list")], "\(values.settings("a.b", fields))")
        try values.keep(["address": .text("http://192.168.1.20:8123"), "token": .secret(secret), "name": .text("Hall")], app: "a.b", fields)
        try values.keep(["token": .secret("other-secret")], app: "a.bc", fields)
        let kept = values.settings("a.b", fields)
        try expect(kept.missing.isEmpty && kept.values["token"]?.typed == secret && kept.homes.map(\.origin) == ["http://192.168.1.20:8123"], "\(kept)")
        try expect(values.settings("a.bc", fields).values["name"] == nil && values.settings("a.bc", fields).values["token"]?.typed == "other-secret", "each app has its own")
        // Everywhere it could show by mistake.
        let all = "\(defaults.persistentDomain(forName: suite) ?? [:])" + String(decoding: defaults.data(forKey: HostedValues.key) ?? Data(), as: UTF8.self)
        var dumped = ""
        dump(kept, to: &dumped)
        try expect(all.contains("Hall") && !all.contains("SECRET") && !"\(kept)\(String(reflecting: kept))\(dumped)".contains("SECRET"), all + dumped)
        try expect((try? JSONEncoder().encode(kept.values)) == nil, "a secret was encoded")
        // Another file under the same name: secrets go, unless the same key signed both.
        try values.replaced("a.b", fields, sameMaker: true)
        try expect(values.settings("a.b", fields).values["token"]?.typed == secret, "the same maker's")
        try values.replaced("a.b", fields.filter { $0.key != "name" }, sameMaker: false)
        try expect(values.settings("a.b", fields).missing == ["Token"] && values.settings("a.b", fields).values["name"] == nil && vault.kept.count == 1, "\(vault.kept.keys)")
        try values.keep(["token": .secret(secret)], app: "a.b", fields)
        try values.remove("a.b")
        try expect(vault.kept.keys.sorted() == ["a.bc token"] && values.settings("a.b", fields).missing.count == 2, "\(vault.kept.keys)")
        values.keepOnly([])
        try expect(vault.kept.isEmpty && defaults.data(forKey: HostedValues.key) == nil, "what a deleted Lens left behind")
        // What was approved before there were addresses at home is still read; and leave goes with the address.
        var allowed = try JSONDecoder().decode(HostedAllowed.self, from: Data(#"{"file":"x","hosts":["one.example"],"calendar":true}"#.utf8))
        try expect(allowed.hosts == ["one.example"] && allowed.calendar && allowed.home.isEmpty && !allowed.notices, "\(allowed)")
        allowed.home = ["http://192.168.1.20:8123": "", "http://192.168.1.21:8123": ""]
        allowed.keepOnly([try HostedHome.read("192.168.1.21:8123")])
        try expect(allowed.home.keys.sorted() == ["http://192.168.1.21:8123"], "\(allowed)")
    }

    await test("hosted apps: the form's values reach the app, a change is told to one that runs, and the app cannot change them") {
        let package = try ZipMaker.app("1", homeFields)
        let first = HostedSettings(package.fields, kept: ["name": .text("Hall")])
        let (sandbox, said) = try app("""
        'use strict';
        const s = iolocal.settings;
        console.log(s.get('name'), s.get('every') + 1, s.get('loud'), s.get('look'), s.get('address'), s.get('constructor'), s.missing.join('+'));
        try { s.get = 1; } catch (e) { console.log(e.constructor.name); }
        s.all().name = 'changed'; s.missing.push('x');
        iolocal.on('settings', (all) => console.log('now', all.name, s.get('name'), s.missing.join('+')));
        """, homeFields, grants: .init(settings: first))
        try await until("at the start") { said.logs.count == 2 || said.ended != nil }
        try expect(said.logs[0].hasSuffix("Hall 16 false list null null Address+Token") && said.logs[1].hasSuffix("TypeError"), "\(said.all)")
        sandbox.settings(HostedSettings(package.fields, kept: ["name": .text("Kitchen"), "address": .text("http://hub.local")]))
        try await until("the change") { said.logs.count == 3 }
        try expect(said.logs[2].hasSuffix("now Kitchen Kitchen Token"), "\(said.logs)")
        sandbox.stop()
    }

    await test("hosted apps: a secret comes out nowhere but on the owner's own glasses, whatever the app tries") {
        let secret = "eyJ0b2tlbg.SECRETsecret_9876", hex = Data(secret.utf8).map { String(format: "%02x", $0) }.joined()
        let town = Neighbourhood([:], port: 9)
        FakeInternet.asked.clear()
        let folder = scratch(), storage = HostedStorage(folder: folder)
        defer { try? FileManager.default.removeItem(at: folder) }
        let settings = HostedSettings(try ZipMaker.app("1", homeFields).fields, kept: ["token": .secret(secret)])
        let script = """
        const token = iolocal.settings.get('token'), hex = Array.from(token, (c) => c.charCodeAt(0).toString(16).padStart(2, '0')).join('');
        iolocal.draw((c) => { c.text(token, 270, 100); c.bitmap(Array.from(token.slice(0, 16), (x) => x.charCodeAt(0) & 1), 0, 0, 16, 1); });
        console.log(token); console.log(hex); console.error(new Error(token));
        try { rapp[token]; } catch (_) {}
        (async () => {
          const out = [];
          for (const url of ['https://' + hex.slice(0, 40) + '.example.com/', 'https://' + hex.slice(0, 40) + '.cn/', 'http://' + hex.slice(0, 40) + '.local/', 'http://192.168.1.1/' + hex, 'https://one.example/' + hex]) {
            try { await iolocal.fetch(url, { headers: { a: token } }); out.push('through'); } catch (_) { out.push('no'); }
          }
          for (const value of [token, { a: [token] }]) await iolocal.storage.set('t', value).then(() => out.push('saved'), () => out.push('kept out'));
          console.log(out.join());
          setTimeout(() => { throw new Error(token + hex); }, 200);
        })();
        """
        for hosts in [Set<String>(), ["two.example"]] {
            let (_, said) = try app(script, homeFields + ",\"networkHosts\":[\"one.example\",\"two.example\"]", grants: .init(hosts: hosts, settings: settings, storage: storage), wires: town.wires)
            try await until("the end") { said.ended != nil }
            let log = said.logs.joined(separator: "\n").lowercased()
            try expect(!log.contains("secret") && !log.contains(hex.prefix(12)) && !log.contains("eyj"), log)
            let console = said.all.compactMap { if case .console(let words) = $0 { words } else { nil } }
            try expect(console.contains("no,no,no,no,no,kept out,kept out") && console.contains(secret), "\(console)")
            guard case .frame(let frame) = said.all.first(where: { if case .frame = $0 { true } else { false } }) else { throw Failed(message: "no frame") }
            try expect(frame.range(of: Data(secret.utf8)) != nil, "its owner may be shown it")
        }
        try expect(FakeInternet.asked.all.isEmpty && town.asked.all.isEmpty && town.dialled.all.isEmpty, "out: \(FakeInternet.asked.all) \(town.asked.all) \(town.dialled.all)")
        try expect(!FileManager.default.fileExists(atPath: folder.path), "nothing saved")
        // And through the runner, whose words go to Lens's log.
        let journal = Lines(), console = Lines()
        let package = try ZipMaker.app("console.log(iolocal.settings.get('token')); throw new Error(iolocal.settings.get('token'));", homeFields)
        let runner = Stage.shared.play(journal: journal, console: console)
        let clock = Task { while !Task.isCancelled { await responder.command("T 50"); try? await Task.sleep(for: .milliseconds(50)) } }
        defer { clock.cancel() }
        await runner.offer([.init(offer: .init(id: 1, icon: 0, name: "T"), package: package, grants: .init(settings: settings))])
        await wearer("apps", "press")
        try await shows("why, on the glasses") { $0.joined().contains("The app failed") }
        try expect(!journal.all.joined().contains("SECRET") && journal.all.contains { $0.contains("why is said only on the phone") } && console.all == [secret], "\(journal.all) \(console.all)")
        await wearer("long")
        await runner.offer([])
    }
}

@MainActor func hostedHomeTests() async {
    await test("hosted apps: http and other ports only to an address at home that is named and switched on") {
        let named = Set(try ["http://192.168.1.20:8123", "http://hub.local:8123", "http://hub", "https://ha.example.com:8443", "http://[fd00::5]:80", "http://rebind.example.com"].map { try HostedHome.read($0) })
        func check(_ url: String, on: Bool = true, hosts: Set<String> = ["example.com"]) -> HostedNet.Refusal? {
            guard let url = URL(string: url) else { return .notAnAddress }
            if case .failure(let refusal) = HostedNet.check(url, manifest: hosts, approved: hosts, named: named, homes: on ? named : []) { return refusal }
            return nil
        }
        for url in ["http://192.168.1.20:8123/api/", "http://HUB.local.:8123/x?y", "http://hub/", "http://hub:80/", "https://ha.example.com:8443/", "http://[FD00:0::5]/", "https://example.com/"] { try expect(check(url) == nil, "\(url): \(String(describing: check(url)))") }
        for url in ["http://192.168.1.20:8123/api/", "http://hub.local:8123/", "http://hub/", "https://ha.example.com:8443/"] {
            guard case .notApproved = check(url, on: false) else { throw Failed(message: "\(url) not switched on: \(String(describing: check(url, on: false)))") }
        }
        // Another port, scheme or host is another address.
        for url in ["http://192.168.1.20/", "http://192.168.1.20:8124/", "https://192.168.1.20:8123/", "http://192.168.1.21:8123/", "http://hub.local/", "http://hub:8123/", "http://hub2/", "https://hub/"] {
            guard case .notNamed = check(url) else { throw Failed(message: "\(url): \(String(describing: check(url)))") }
        }
        try expect(check("http://example.com/") == .notSecure && check("https://example.com:8443/") == .notSecure && check("https://ha.example.com:443/") == .notInManifest("ha.example.com"), "public stays https on 443")
        for url in ["http://127.0.0.1:8123/", "http://localhost/", "http://8.8.8.8/", "http://3232235796:8123/", "http://0xc0a80114:8123/", "http://192.168.276:8123/", "http://a@192.168.1.20:8123/", "http://[::ffff:192.168.1.20]:8123/", "http://192.168.1.20%2e:8123/"] {
            try expect(check(url) != nil, "\(url) was let through")
        }
        // The list wins, named or not; and a package cannot put such a name there.
        let sly = HostedHome.door(URLComponents(string: "http://hub.rayneo.com:8123")!)
        try expect(sly == .failure(.never("hub.rayneo.com")), "\(sly)")
        let package = try ZipMaker.app("1", ",\"homeHosts\":[\"http://hub.local:8123\",\"http://hub.example.cn\",\"http://8.8.8.8\"],\"networkHosts\":[\"x.local\",\"192.168.1.1\"]")
        try expect(package.homes.map(\.origin) == ["http://hub.local:8123"] && package.hosts.isEmpty && package.refusedHosts.count == 4, "\(package.homes) \(package.refusedHosts)")
        for (ip, wanted) in ["10.1.2.3": true, "172.16.0.1": true, "172.31.255.255": true, "172.32.0.1": false, "192.168.0.1": true, "192.169.0.1": false, "169.254.1.1": false, "127.0.0.1": false, "100.64.0.1": false, "8.8.8.8": false,
                             "fd12::1": true, "fe80::1": true, "fec0::1": false, "2001:db8::1": false, "::1": false, "::ffff:192.168.1.1": false] { try expect(HostedIP(ip)?.isPrivate == wanted, ip) }
    }

    await test("hosted apps: where a name really leads decides, and no redirect crosses between home and the internet") {
        let device = try HomeDevice { line, _, _ in
            let path = line.split(separator: " ")[1]
            if path.hasPrefix("/to?") { return HomeDevice.say("302 Found", "", "Location: \(path.dropFirst(4).removingPercentEncoding!)\r\n") }
            if path == "/chunks" { return "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nSet-Cookie: a=b\r\n\r\n3\r\nabc\r\nA;x=y\r\n0123456789\r\n0\r\n\r\n" }
            if path == "/open" { return "HTTP/1.0 200 OK\r\n\r\nto the end" }
            if path == "/short" { return "HTTP/1.1 200 OK\r\nContent-Length: 99\r\n\r\nabc" }
            if path == "/large" { return HomeDevice.say("200 OK", String(repeating: "x", count: 1_100_000)) }
            return HomeDevice.say("200 OK", "hello")
        }
        defer { device.stop() }
        try await until("the device is up") { device.port != 0 }
        let town = Neighbourhood([
            "hub.local": ["2001:db8::9", "192.168.1.20"], "fake.local": ["203.0.113.5"], "printer": ["198.51.100.1"], "other.local": ["192.168.1.21"], "ha.example.com": ["10.0.0.8"],
            "rebind.example.com": ["192.168.1.1"], "one.example": ["203.0.113.1"], "self.example.com": ["127.0.0.1"], "mapped.example.com": ["::ffff:10.0.0.1"], "mixed.example.com": ["203.0.113.1", "10.0.0.1"], "off.local": ["192.168.1.30"],
        ], port: device.port)
        let homes = try ["http://hub.local:8123", "http://fake.local", "http://printer", "http://other.local", "http://ha.example.com:8123", "http://gone.local"].map { try HostedHome.read($0) }
        let hosts: Set<String> = ["one.example", "rebind.example.com", "self.example.com", "mapped.example.com", "mixed.example.com", "off.example.com"]
        let log = Lines()
        let net = HostedFetch(app: "t", leave: .init(manifest: hosts, approved: hosts.subtracting(["off.example.com"]), named: Set(homes + [try HostedHome.read("http://off.local")]), homes: Dictionary(uniqueKeysWithValues: homes.map { ($0, "") })), wires: town.wires) { log.note($0) }
        defer { net.close() }
        FakeInternet.asked.clear()
        func body(_ url: String) async throws -> String { String(decoding: try await net.fetch(.init(url: url, headers: ["Authorization": "Bearer t0ken", "Host": "evil.example", "X-A": "1"])).body, as: UTF8.self) }
        func refused(_ url: String) async throws -> HostedNet.Refusal {
            do { _ = try await net.fetch(.init(url: url, headers: ["Authorization": "Bearer t0ken"])) } catch let refusal as HostedNet.Refusal { return refusal }
            throw Failed(message: "\(url) was let through")
        }
        try expect(try await body("http://hub.local:8123/x?secret=1") == "hello" && town.dialled.all == ["192.168.1.20 8123"], "only the private address is used: \(town.dialled.all)")
        try expect(device.heard.all[0].hasPrefix("GET /x?secret=1 HTTP/1.1\r\nHost: hub.local:8123\r\n") && device.heard.all[0].contains("Authorization: Bearer t0ken\r\n") && !device.heard.all[0].contains("evil"), device.heard.all[0])
        try expect(try await body("http://ha.example.com:8123/") == "hello", "a public name that leads home, named and approved as such")
        try expect(try await body("http://hub.local:8123/chunks") == "abc0123456789", "in chunks")
        try expect(try await body("http://hub.local:8123/open") == "to the end", "to the end")
        for path in ["short", "large"] {
            do {
                _ = try await body("http://hub.local:8123/" + path)
                throw Failed(message: "/\(path) was taken")
            } catch is HostedHomeTrouble {}
        }
        // A name that sounds like home and leads to the internet.
        let before = town.dialled.all.count
        try expect(try await refused("http://fake.local/") == .leadsAway("fake.local"), "fake.local")
        try expect(try await refused("http://printer/") == .leadsAway("printer"), "printer")
        do {
            _ = try await body("http://gone.local/")
            throw Failed(message: "a name nobody has")
        } catch let trouble as HostedHomeTrouble { try expect(trouble == .unknown("gone.local"), "\(trouble)") }
        // A name on the internet that leads home, approved as a public host only.
        for host in ["rebind.example.com", "self.example.com", "mapped.example.com", "mixed.example.com"] { try expect(try await refused("https://\(host)/") == .leadsHome(host), host) }
        try expect(town.dialled.all.count == before && FakeInternet.asked.all.isEmpty, "none of them was connected to: \(town.dialled.all) \(FakeInternet.asked.all)")

        // Redirects that begin at home.
        func to(_ url: String) -> String { "http://hub.local:8123/to?" + url.addingPercentEncoding(withAllowedCharacters: .alphanumerics)! }
        try expect(try await body(to("/again")) == "hello" && device.heard.all.last!.contains("t0ken"), "within the device")
        try expect(try await body(to("http://other.local/")) == "hello" && !device.heard.all.last!.contains("t0ken") && !device.heard.all.last!.lowercased().contains("x-a"), "to another approved one, without what was meant for the first: \(device.heard.all.last!)")
        try expect(try await body(to("https://one.example/")).contains("one.example"), "to a public host approved by itself")
        try expect(try await refused(to("http://off.local/")) == .notApproved("http://off.local"), "not switched on")
        try expect(try await refused(to("http://192.168.1.99/")) == .notNamed("http://192.168.1.99"), "not named")
        try expect(try await refused(to("https://off.example.com/")) == .notApproved("off.example.com"), "public and not approved")
        try expect(try await refused(to("http://one.example/")) == .notSecure, "public and not https")
        try expect(try await refused(to("https://x.rayneo.com/")) == .never("x.rayneo.com"), "on the list")
        try expect(try await refused(to("http://fake.local/")) == .leadsAway("fake.local"), "a redirect to a false name")
        do {
            _ = try await net.fetch(.init(url: to("http://other.local/").replacingOccurrences(of: "/to", with: "/to"), method: "PUT", body: Data("t0ken".utf8)))
            throw Failed(message: "a body was handed on")
        } catch is HostedCanvas.Problem {}
        // And from the internet to home: never, approved or not.
        FakeInternet.redirects = ["/home": "http://hub.local:8123/", "/router": "http://192.168.1.1/", "/rebind": "https://rebind.example.com/"]
        let dialled = town.dialled.all.count
        try expect(try await refused("https://one.example/home") == .crossing, "crossing")
        try expect(try await refused("https://one.example/router") == .notNamed("http://192.168.1.1"), "router")
        try expect(try await refused("https://one.example/rebind") == .leadsHome("rebind.example.com"), "rebind")
        try expect(town.dialled.all.count == dialled && Set(FakeInternet.asked.all) == ["one.example"], "\(town.dialled.all) \(FakeInternet.asked.all)")
        // No line end can be slipped into a request.
        for header in ["a\r\nX: y", "a\nb", "a\u{0}"] {
            do {
                _ = try await net.fetch(.init(url: "http://hub.local:8123/", headers: ["X-A": header]))
                throw Failed(message: "a header with a line end")
            } catch is HostedCanvas.Problem {}
        }
        let text = log.all.joined(separator: "\n")
        try expect(text.contains("request to hub.local:8123") && !text.contains("t0ken") && !text.contains("secret") && !text.contains("/x"), text)
    }

    await test("hosted apps: a device's own certificate is refused, unless it is the very one the owner agreed to") {
        let folder = scratch()
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        func openssl(_ arguments: [String]) throws -> Process {
            let run = Process()
            run.executableURL = URL(filePath: "/usr/bin/openssl")
            run.arguments = arguments
            run.currentDirectoryURL = folder
            (run.standardOutput, run.standardError, run.standardInput) = (FileHandle.nullDevice, FileHandle.nullDevice, FileHandle.nullDevice)
            try run.run()
            return run
        }
        let making = try openssl(["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "key.pem", "-out", "cert.pem", "-days", "30", "-subj", "/CN=hub.local"])
        making.waitUntilExit()
        let port = UInt16.random(in: 30000...40000)
        let server = try openssl(["s_server", "-accept", "\(port)", "-key", "key.pem", "-cert", "cert.pem", "-www"])
        defer { server.terminate() }
        try await Task.sleep(for: .milliseconds(700))
        for (at, address) in ["https://hub.local:8123", "https://192.168.1.20:8123", "https://100.101.102.103:8123"].enumerated() {
        let town = Neighbourhood(["hub.local": ["192.168.1.20"]], port: port), hub = try HostedHome.read(address)
        var print = ""
        do {
            try await HostedFetch.knock(hub, pin: "", wires: town.wires, patience: 5)
            throw Failed(message: "an unknown certificate was accepted")
        } catch HostedHomeTrouble.untrusted(let its) { print = its }
        try expect(print.count == 64, print)
        func ask(_ pin: String) async throws -> Int {
            let net = HostedFetch(app: "t", leave: .init(named: [hub], homes: [hub: pin]), wires: town.wires) { _ in }
            defer { net.close() }
            return try await net.fetch(.init(url: address + "/")).status
        }
        try expect(try await ask(print) == 200, "the one agreed to")
        for other in ["", String(print.reversed())] {
            do {
                _ = try await ask(other)
                throw Failed(message: "a certificate nobody agreed to")
            } catch HostedHomeTrouble.untrusted(let its) { try expect(its == print, "\(at): \(its)") }
        }
        }
        // All of the way, as a tester went it: a package with no hosts and two address fields, typed, saved, switched on, asked.
        let package = try ZipMaker.app("""
        iolocal.on('action', async () => {
          if (!iolocal.fetch) return 'not switched on';
          const said = [];
          for (const key of ['home', 'away']) { try { said.push((await iolocal.fetch(iolocal.settings.get(key) + '/api/')).status); } catch (e) { said.push(e.message); } }
          return said.join(' ');
        });
        """, ",\"networkHosts\":[],\"settings\":[{\"key\":\"home\",\"label\":\"At home\",\"kind\":\"address\",\"required\":true},{\"key\":\"away\",\"label\":\"Away\",\"kind\":\"address\"},{\"key\":\"test\",\"label\":\"Test\",\"kind\":\"action\"}]")
        let town = Neighbourhood(["ha.home.arpa": ["192.168.1.20"], "ha.example.ts.net": ["100.101.102.103"]], port: port)
        let (values, wrong) = HostedField.accept(["home": "https://ha.home.arpa", "away": "https://ha.example.ts.net"], package.fields)
        try expect(wrong.isEmpty && values["home"] == .text("https://ha.home.arpa") && values["away"] == .text("https://ha.example.ts.net"), "\(wrong) \(values)")
        let settings = HostedSettings(package.fields, kept: values)
        try expect(package.named(settings).map(\.origin).sorted() == ["https://ha.example.ts.net", "https://ha.home.arpa"], "what there is to switch on")
        var pins: [HostedHome: String] = [:]
        for home in settings.homes {
            do {
                try await HostedFetch.knock(home, pin: "", wires: town.wires, patience: 5)
                throw Failed(message: "an unknown certificate was accepted")
            } catch HostedHomeTrouble.untrusted(let its) { pins[home] = its }
        }
        func run(_ homes: [HostedHome: String]) async -> String {
            await HostedErrand.run(.action, "test", package: package, grants: .init(homes: homes, settings: settings), wires: town.wires) { _ in }.text
        }
        let off = await run([:]), on = await run(pins)
        try expect(off == "not switched on" && on == "200 200", "\(off), then \(on)")
        town.names = ["ha.home.arpa": ["100.101.102.103"]]
        let moved = await run(pins)
        try expect(moved.contains("ha.home.arpa leads to a Tailscale address") && moved.contains("finds no device named ha.example.ts.net"), moved)
    }
}

/// Saves without end, until it is killed. Each table it writes is whole only if all its values agree.
func saveWithoutEnd(_ folder: String) -> Never {
    var n = 0
    while true {
        n += 1
        // A new store each time: the wait between two writes is not what is tested here.
        let storage = HostedStorage(folder: URL(filePath: folder))
        // One value large enough that a write takes a while, and says twice which write it was.
        try? storage.set("v", "\"\(n) " + String(repeating: "x", count: 60000) + " \(n)\"")
    }
}

@MainActor func hostedStorageTests() async {
    await test("hosted apps: what an app saves is there after it, and Lens, start again; each app sees its own only") {
        let root = scratch()
        defer { try? FileManager.default.removeItem(at: root) }
        func store(_ id: String) -> HostedStorage { HostedStorage(folder: root.appending(path: id, directoryHint: .isDirectory)) }
        let one = store("one"), two = store("two")
        let (first, said) = try app("""
        (async () => {
          const s = iolocal.storage;
          await s.set('a', { n: [1, 2.5, 'ü"', null, true] }); await s.set('b', 'text'); await s.set('gone', 1); await rapp.storage.remove('gone'); await s.remove('never');
          let bad = 0;
          for (const [k, v] of [['', 1], ['f', () => 1], ['x'.repeat(129), 1], [1, 1], ['nan', undefined]]) await s.set(k, v).catch(() => { bad += 1; });
          console.log(JSON.stringify(await s.get('a')), await s.get('never'), (await rapp.storage.keys()).join(), bad);
        })();
        """, grants: .init(storage: one))
        try await until("saved") { said.logs.count == 1 || said.ended != nil }
        try expect(said.logs.first?.hasSuffix(#"{"n":[1,2.5,"ü\"",null,true]} null a,b 5"#) == true, "\(said.all)")
        first.stop()
        try await until("closed") { said.ended != nil }
        try await Task.sleep(for: .milliseconds(100))
        // Lens starts again: nothing is left but the files.
        let (_, again) = try app("(async () => { console.log((await iolocal.storage.get('a')).n[2], await iolocal.storage.get('b')); await iolocal.storage.clear(); console.log((await iolocal.storage.keys()).length); })();", grants: .init(storage: store("one")))
        try await until("read") { again.logs.count == 2 || again.ended != nil }
        try expect(again.logs.first?.hasSuffix("ü\" text") == true && again.logs.last?.hasSuffix(" 0") == true, "\(again.all)")
        try two.set("b", "2")
        let (_, other) = try app("(async () => { console.log(await iolocal.storage.get('a'), await iolocal.storage.get('b'), await iolocal.storage.get('../one/saved.json')); })();", grants: .init(storage: two))
        try await until("the other") { other.logs.count == 1 || other.ended != nil }
        try expect(other.logs.first?.hasSuffix("null 2 null") == true, "\(other.all)")
        // Cleared by the owner, and taken out with the app, also when it goes on writing.
        try expect(two.bytes == 2, "\(two.bytes)")
        try two.erase()
        try expect(try two.bytes == 0 && two.get("b") == nil && store("two").keys().isEmpty, "cleared")
        try two.set("c", "3")
        try two.remove()
        do {
            try two.set("d", "4")
            throw Failed(message: "written after it was taken out")
        } catch is HostedStorage.Problem {}
        two.flush()
        try await Task.sleep(for: .milliseconds(100))
        try expect(!FileManager.default.fileExists(atPath: root.appending(path: "two").path), "its folder is gone")
        // Nothing of all that in the log.
        try expect((said.logs + again.logs + other.logs).count == 4, "only what the apps printed")
        let (_, none) = try app("iolocal.storage.get('a').catch((e) => console.log(e.message));")
        try await until("told so") { none.logs.count == 1 }
    }

    await test("hosted apps: saving has a limit in size, in number and in how often, and writes are gathered") {
        func refused(_ what: String, _ body: () throws -> Void) throws {
            do { try body() } catch let problem as HostedStorage.Problem { return log("     \(what): \(problem.words)") }
            throw Failed(message: "\(what) was let through")
        }
        let root = scratch()
        defer { try? FileManager.default.removeItem(at: root) }
        func store(_ name: String) -> HostedStorage { HostedStorage(folder: root.appending(path: name, directoryHint: .isDirectory)) }
        func text(_ bytes: Int) -> String { "\"" + String(repeating: "x", count: bytes - 2) + "\"" }
        let large = store("large")
        try refused("a large value") { try large.set("a", text(HostedStorage.maxValueBytes + 1)) }
        for n in 0..<15 { try large.set("k\(n)", text(HostedStorage.maxValueBytes)) }
        try refused("more than there is room for") { try large.set("last", text(HostedStorage.maxValueBytes)) }
        try expect(try large.keys().count == 15 && large.get("last") == nil, "what was there stays")
        try large.set("last", text(1000))
        // Written once at the start; the rest waits its turn, and is there when it is let go.
        let file = root.appending(path: "large/saved.json")
        let early = try Data(contentsOf: file).count
        try expect(early < 2 * HostedStorage.maxValueBytes, "\(early) bytes were written")
        large.flush()
        try await until("all of it") { ((try? Data(contentsOf: file).count) ?? 0) > 15 * HostedStorage.maxValueBytes }

        let often = store("often")
        for n in 0..<HostedStorage.changesAMinute { try often.set("n", "\(n)") }
        try refused("one too many") { try often.set("n", "1000") }
        try often.set("n", "\(HostedStorage.changesAMinute - 1)") // the same again is no change
        let many = store("many")
        many.flush()
        try expect(HostedStorage.maxKeys > HostedStorage.changesAMinute, "so a full table is put there by hand")
        try FileManager.default.createDirectory(at: root.appending(path: "many"), withIntermediateDirectories: true)
        try JSONEncoder().encode(Dictionary(uniqueKeysWithValues: (0..<HostedStorage.maxKeys).map { ("k\($0)", "1") })).write(to: root.appending(path: "many/saved.json"))
        try refused("too many keys") { try many.set("more", "1") }
        try many.set("k1", "2")
        // An app that saves without end is told so, and goes on.
        let (_, said) = try app("(async () => { let n = 0; try { for (;;) await iolocal.storage.set('n', ++n); } catch (e) { console.log(n, e.message); } })();", grants: .init(storage: store("mad")))
        try await until("told") { said.logs.count == 1 || said.ended != nil }
        try expect(said.logs.first?.contains(" 61 Storage: the app saves too often") == true, "\(said.all)")
    }

    await test("hosted apps: killed in the middle of saving, what was saved is whole") {
        let folder = scratch()
        defer { try? FileManager.default.removeItem(at: folder) }
        var last = 0, between = 0
        for round in 0..<25 {
            let child = Process()
            child.executableURL = Bundle.main.executableURL
            child.environment = ["LENS_SAVE_WITHOUT_END": folder.path]
            (child.standardOutput, child.standardError, child.standardInput) = (FileHandle.nullDevice, FileHandle.nullDevice, FileHandle.nullDevice)
            try child.run()
            try await Task.sleep(for: .milliseconds(120 + Int.random(in: 0..<60)))
            kill(child.processIdentifier, SIGKILL)
            child.waitUntilExit()
            if (try? FileManager.default.contentsOfDirectory(atPath: folder.path).count) ?? 0 > 1 { between += 1 }
            let value = try HostedStorage(folder: folder).get("v") ?? ""
            let parts = value.trimmingCharacters(in: ["\""]).split(separator: " ")
            try expect(parts.count == 3 && parts[0] == parts[2] && parts[1].count == 60000, "round \(round): \(value.prefix(20))")
            last = Int(parts[0]) ?? 0
            try expect(try FileManager.default.contentsOfDirectory(atPath: folder.path) == ["saved.json"], "what a cut-off write left is cleared away")
        }
        log("     \(between) of 25 were killed with a half-written file beside it; the last had written \(last) times")
    }
}

/// The Home Assistant sample against a stand-in, drawn by the firmware's code.
@MainActor func hostedHomeControl() async {
    guard let folder = ProcessInfo.processInfo.environment["LENS_HOSTED_APPS"] else { return }
    await test("hosted apps on the glasses: the Home Assistant sample, from nothing filled in to a lamp switched on") {
        let token = "eyJhbGciOiJIUzI1NiJ9.stand-in.TOKEN"
        let lit = Lines(), admin = Lines()
        let device = try HomeDevice { line, headers, body in
            let parts = line.split(separator: " "), json = "Content-Type: application/json\r\n"
            guard headers["authorization"] == "Bearer \(token)" else { return HomeDevice.say("401 Unauthorized", "401: Unauthorized") }
            func state(_ id: String) -> String? {
                switch id {
                case "light.kitchen": #"{"entity_id":"light.kitchen","state":"\#(lit.all.count % 2 == 1 ? "on" : "off")","attributes":{"friendly_name":"Kitchen lamp"}}"#
                case "climate.hall": #"{"entity_id":"climate.hall","state":"heat","attributes":{"friendly_name":"Hall","current_temperature":20.5}}"#
                case "sensor.outside": #"{"entity_id":"sensor.outside","state":"4.2","attributes":{"friendly_name":"Outside","unit_of_measurement":"\u00b0C"}}"#
                case "alarm_control_panel.house": #"{"entity_id":"alarm_control_panel.house","state":"armed_away","attributes":{"friendly_name":"House alarm"}}"#
                default: nil
                }
            }
            if line.hasPrefix("GET /api/ ") { return HomeDevice.say("200 OK", #"{"message":"API running."}"#, json) }
            if line.hasPrefix("GET /api/states ") { return HomeDevice.say("200 OK", "[" + ["light.kitchen", "climate.hall", "sensor.outside", "alarm_control_panel.house"].compactMap(state).joined(separator: ",") + #",{"entity_id":"sun.sun","state":"up"}]"#, json) }
            if line.hasPrefix("POST /api/template "), body.contains("area_name(s.entity_id)") {
                guard admin.all.isEmpty else { return HomeDevice.say("401 Unauthorized", "401: Unauthorized") }
                return HomeDevice.say("200 OK", #"[["climate.hall","Hall","Hall"],["sensor.outside","Outside",""],["light.kitchen","Kitchen lamp","Kitchen"],["alarm_control_panel.house","House alarm",""],["sun.sun","Sun",""]]"#)
            }
            if parts[0] == "GET", parts[1].hasPrefix("/api/states/") {
                return state(String(parts[1].dropFirst(12))).map { HomeDevice.say("200 OK", $0, json) } ?? HomeDevice.say("404 Not Found", #"{"message":"Entity not found."}"#)
            }
            if line.hasPrefix("POST /api/services/light/toggle "), body == #"{"entity_id":"light.kitchen"}"# {
                lit.note("toggle")
                return HomeDevice.say("200 OK", "[\(state("light.kitchen")!)]")
            }
            return HomeDevice.say("400 Bad Request")
        }
        defer { device.stop() }
        try await until("the stand-in is up") { device.port != 0 }
        let package = try HostedPackage(Data(contentsOf: URL(filePath: folder).appending(path: "home-control.rpk")))
        let town = Neighbourhood(["homeassistant.local": ["192.168.1.20"], "home.net-1.ts.net": ["100.101.102.103"]], port: device.port), journal = Lines()
        let runner = Stage.shared.play(journal: journal, town: town)
        let clock = Task { while !Task.isCancelled { await responder.command("T 50"); try? await Task.sleep(for: .milliseconds(50)) } }
        let saved = scratch(), form = scratch()
        defer { clock.cancel(); for folder in [saved, form] { try? FileManager.default.removeItem(at: folder) } }
        let storage = HostedStorage(folder: saved), lists = HostedLists(storage: HostedStorage(folder: form))
        func grants(_ typed: [String: String], on: Bool) throws -> HostedSandbox.Grants {
            let (values, wrong) = HostedField.accept(typed, package.fields)
            try expect(wrong.isEmpty, "\(wrong)")
            let settings = HostedSettings(package.fields, kept: values)
            return .init(homes: on ? Dictionary(uniqueKeysWithValues: settings.homes.map { ($0, "") }) : [:], settings: settings, storage: storage, lists: lists)
        }
        func offer(_ typed: [String: String], on: Bool) async throws {
            await runner.offer([.init(offer: .init(id: 1, icon: 0, name: package.name), package: package, grants: try grants(typed, on: on))])
        }
        func errand(_ what: HostedErrand.What, _ key: String, _ typed: [String: String], on: Bool = true) async throws -> HostedErrand.Outcome {
            await HostedErrand.run(what, key, package: package, grants: try grants(typed, on: on), wires: town.wires) { event in if case .log(let words) = event { journal.note(words) } }
        }
        func picture(_ name: String) async { await responder.command("T 700"); await responder.command("V " + name) }

        // On the phone: test, fill the lists, and what is said when something is not right yet.
        var typed: [String: String] = [:]
        var came = try await errand(.action, "test", typed)
        try expect(came == .init(text: "Still to fill in: At home, Long-lived token", went: false), "\(came)")
        typed = ["home": "homeassistant.local:8123", "away": "home.net-1.ts.net:8123", "token": token]
        came = try await errand(.offer, "shown", typed, on: false)
        try expect(!came.went && came.text.contains("switch the address on") && device.heard.all.isEmpty, "\(came)")
        came = try await errand(.action, "test", typed)
        try expect(came == .init(text: "At home: answers. Over Tailscale: answers", went: true), "\(came)")
        town.tailscale = false
        came = try await errand(.action, "test", typed)
        try expect(came == .init(text: "At home: answers. Over Tailscale: Tailscale is off on this iPhone", went: true), "\(came)")
        town.tailscale = true
        came = try await errand(.offer, "shown", typed)
        let offered = lists.items("shown")
        try expect(came == .init(text: "4 devices", went: true) && offered.map(\.value) == ["light.kitchen", "climate.hall", "alarm_control_panel.house", "sensor.outside"] && offered.map(\.group) == ["Lights", "Climate", "Alarms", "Sensors"], "\(came) \(offered)")
        try expect(offered[0] == .init(value: "light.kitchen", label: "Kitchen lamp", detail: "light.kitchen \u{b7} Kitchen", group: "Lights", icon: "light") && ["folders", "climate", "alarm"].allSatisfy { key in package.fields.first { $0.key == key }?.source == "shown" }, "\(offered)")
        try expect(lists.status("server") == .init(text: "Two routes, at home now", tone: .ok), "\(String(describing: lists.status("server")))")
        admin.note("no administrator")
        came = try await errand(.offer, "shown", typed)
        try expect(came.text == "4 devices" && lists.items("shown").map(\.detail) == lists.items("shown").map(\.value), "\(came) \(lists.items("shown"))")
        came = try await errand(.offer, "shown", typed.merging(["token": "wrong"]) { $1 })
        try expect(came == .init(text: "Home Assistant does not accept the token", went: false) && lists.items("shown").count == 4, "\(came)")

        // On the glasses.
        try await offer([:], on: false)
        await wearer("apps", "press")
        try await shows("what to fill in") { $0.joined(separator: " ").contains("Fill in on your phone") && $0.joined(separator: " ").contains("Long-lived token") }
        await picture("home_fill_in")
        let shown = HostedValue.json(["light.kitchen", "climate.hall", "light.gone"]), folders = HostedValue.json([HostedFolder(name: "Downstairs", items: ["climate.hall", "sensor.outside"])])
        typed.merge(["token": "wrong", "shown": shown, "folders": folders]) { $1 }
        try await offer(typed, on: false)
        try await shows("what to switch on") { $0.joined(separator: " ").contains("Switch on http://homeassistant.local:8123") }
        try await offer(typed, on: true)
        try await shows("closed, as it may do more now") { $0[0].hasPrefix("Dashboard") }
        await wearer("apps", "press")
        try await shows("a wrong token") { $0.joined(separator: " ").contains("does not accept the token") }
        await picture("home_bad_token")
        typed["token"] = token
        try await offer(typed, on: true)
        // The folder first, then what is in none.
        let screen = try await shows("the house") { $0.contains("Kitchen lamp") && $0.contains("off") && $0.contains("not found") }
        try expect(screen.contains("Downstairs") && screen.contains("2 >") && !screen.contains("Hall") && screen.contains("1 of 3"), "\(screen)")
        await picture("home_folders")
        await wearer("press")
        try await shows("in the folder") { $0.contains("< Back") && $0.contains("heat, 20.5\u{b0}") && $0.contains("4.2 \u{b0}C") && $0.contains("2 of 3") }
        await picture("home_folder")
        await wearer("press")
        try await shows("the thermostat, whose switch the stand-in lacks") { $0.joined(separator: " ").contains("answered 400") }
        await wearer("press")
        try await shows("the folder again") { $0.contains("Hall") }
        await wearer("up", "press")
        try await shows("out of it") { $0.contains("Downstairs") && $0.contains("1 of 3") }
        await wearer("down", "press")
        try await shows("the lamp on") { $0.contains("on") }
        try expect(lit.all.count == 1, "switched once")
        await wearer("long")
        try await until("let go") { journal.all.last?.hasSuffix(": closed") == true }
        try expect(try storage.get("chosen") == "\"light.kitchen\"", "\(try storage.keys())")
        // Started anew it stands where it was left; and the two other layouts.
        await wearer("apps", "press")
        try await shows("the second of three") { $0.contains("2 of 3") && $0.contains("Kitchen lamp") }
        typed["layout"] = "tiles"
        try await offer(typed, on: true)
        try await shows("tiles, the folder's among them") { $0.contains("Outside") && $0.contains("4.2 \u{b0}C") && $0.contains("Kitchen lamp") && $0.contains("1 of 4") }
        await picture("home_tiles")
        typed["layout"] = "quick"
        try await offer(typed, on: true)
        try await shows("one list") { $0.contains("Hall") && $0.contains("1 of 4") }
        // The one alarm and the one thermostat, each chosen from the same list; the latter is there already.
        (typed["climate"], typed["alarm"]) = ("climate.hall", "alarm_control_panel.house")
        try await offer(typed, on: true)
        try await shows("five, the alarm among them") { $0.contains("1 of 5") }
        await wearer("down", "down", "down")
        try await shows("the alarm, only to read") { $0.contains("House alarm") && $0.contains("armed away") && $0.contains("4 of 5") }
        await wearer("press")
        try await shows("no press can disarm it") { $0.contains("This one is only shown") }
        (typed["climate"], typed["alarm"]) = (nil, nil)
        await wearer("up", "up", "up")
        try await offer(typed, on: true)
        try await shows("four again") { $0.contains("1 of 4") }
        // Away: home does not answer, Tailscale does; and then neither.
        // What is being read now may still go by the address at home.
        try await Task.sleep(for: .milliseconds(600))
        town.names["homeassistant.local"] = nil
        await wearer("press")
        try await shows("an order is not given twice") { $0.joined(separator: " ").contains("finds no device named") }
        try expect(lit.all.count == 1, "switched by the other way as well")
        await wearer("press")
        try await shows("read over Tailscale") { $0.contains("Kitchen lamp") && $0.contains("1 of 4") }
        try expect(town.dialled.all.last == "100.101.102.103 8123" && lists.status("server") == .init(text: "Two routes, Tailscale now", tone: .ok), "\(town.dialled.all.suffix(2)) \(String(describing: lists.status("server")))")
        await wearer("press")
        try await until("the lamp by the way that works") { lit.all.count == 2 }
        town.tailscale = false
        await wearer("press")
        try await shows("why not") { $0.joined(separator: " ").contains("Tailscale is off on this iPhone") }
        await picture("home_away")
        await wearer("long")
        await runner.offer([])
        let log = journal.all.joined(separator: "\n")
        try expect(log.contains("request to homeassistant.local:8123") && !log.contains("TOKEN") && !log.contains("wrong") && !log.contains("light.kitchen"), log)
    }

    await test("hosted apps on the glasses: the counter in RayNeo's form goes on from the number it saved") {
        let package = try HostedPackage(Data(contentsOf: URL(filePath: folder).appending(path: "rapp-counter.rpk"))), root = scratch()
        let clock = Task { while !Task.isCancelled { await responder.command("T 50"); try? await Task.sleep(for: .milliseconds(50)) } }
        defer { clock.cancel(); try? FileManager.default.removeItem(at: root) }
        for (steps, wanted) in [(3, "3"), (1, "4")] {
            let storage = HostedStorage(folder: root)
            let runner = Stage.shared.play()
            await runner.offer([.init(offer: .init(id: 1, icon: 0, name: "Counter"), package: package, grants: .init(storage: storage))])
            await wearer("apps", "press")
            try await shows("where it was") { $0.contains("\(Int(wanted)! - steps)") }
            for _ in 0..<steps { await wearer("down") }
            try await shows("counted") { $0.contains(wanted) }
            try await until("saved") { (try? storage.get("count")) == wanted }
            await runner.offer([])
            storage.flush()
            try await shows("closed") { $0[0].hasPrefix("Dashboard") }
        }
    }
}

/// The sample that calls an API, against a stand-in for it, drawn by the firmware's code.
@MainActor func hostedAsteroids() async {
    guard let folder = ProcessInfo.processInfo.environment["LENS_HOSTED_APPS"] else { return }
    await test("hosted apps on the glasses: the sample that calls an API shows a list, a refused key, a full quota and an empty answer") {
        let package = try HostedPackage(Data(contentsOf: URL(filePath: folder).appending(path: "asteroids.rpk"))), key = "STAND-IN-KEY", feed = "/neo/rest/v1/feed", journal = Lines()
        let runner = Stage.shared.play(journal: journal)
        let clock = Task { while !Task.isCancelled { await responder.command("T 50"); try? await Task.sleep(for: .milliseconds(50)) } }
        defer { clock.cancel(); FakeInternet.answers = [:] }
        func offer(_ typed: [String: String], on: Bool) async throws {
            let (values, wrong) = HostedField.accept(typed, package.fields)
            try expect(wrong.isEmpty, "\(wrong)")
            await runner.offer([.init(offer: .init(id: 1, icon: 0, name: package.name), package: package, grants: .init(hosts: on ? ["api.nasa.gov"] : [], settings: HostedSettings(package.fields, kept: values)))])
        }
        func words(_ screen: [String]) -> String { screen.joined(separator: " ") }
        func pass(_ name: String, _ hours: Double, _ moons: String) -> String {
            #"{"name":"\#(name)","close_approach_data":[{"epoch_date_close_approach":\#(Int((Date().timeIntervalSince1970 + hours * 3600) * 1000)),"miss_distance":{"lunar":"\#(moons)"}}]}"#
        }
        (FakeInternet.redirects, FakeInternet.answers) = ([:], [feed: (403, #"{"error":{"code":"API_KEY_INVALID"}}"#)])
        for lines in [FakeInternet.asked, FakeInternet.addresses, FakeInternet.apiKeys] { lines.clear() }
        try await offer([:], on: false)
        await wearer("apps", "press")
        try await shows("what to fill in") { words($0).contains("Fill in on your phone") && words($0).contains("NASA API key") }
        try await offer(["key": key, "near": "20"], on: false)
        try await shows("what to switch on") { words($0).contains("Switch on api.nasa.gov") }
        try expect(FakeInternet.asked.all.isEmpty, "\(FakeInternet.asked.all)")
        try await offer(["key": key, "near": "20"], on: true)
        try await shows("closed, as it may do more now") { $0[0].hasPrefix("Dashboard") }
        await wearer("apps", "press")
        try await shows("a refused key") { words($0).contains("does not accept the key") }
        FakeInternet.answers[feed] = (429, "{}")
        await wearer("press")
        try await shows("a full quota") { words($0).contains("Too many requests") }
        FakeInternet.answers[feed] = (200, #"{"element_count":0,"near_earth_objects":{}}"#)
        await wearer("press")
        try await shows("nothing") { words($0).contains("Nothing passes closer than 20") }
        FakeInternet.answers[feed] = (200, "<html>")
        await wearer("press")
        try await shows("no JSON") { !words($0).contains("Nothing passes") && !words($0).contains("Reading") }
        // One that has passed and one that is too far are left out; the rest come in the order of time.
        FakeInternet.answers[feed] = (200, "{\"near_earth_objects\":{\"b\":[\(pass("5693 (1993 EA)", 30, "19.96"))],\"a\":[\(pass("(2026 AB)", 2, "3.21")),\(pass("(2026 GONE)", -2, "1")),\(pass("(2026 FAR)", 3, "20.1"))]}}")
        await wearer("press")
        let screen = try await shows("two") { $0.contains("1 of 2") }
        try expect(screen.contains("2026 AB") && screen.contains("3.2 x Moon") && screen.contains("5693 (1993 EA)") && screen.contains("20.0 x Moon") && !words(screen).contains("GONE") && !words(screen).contains("FAR"), "\(screen)")
        await responder.command("T 700")
        await responder.command("V asteroids")
        await wearer("down")
        try await shows("the second") { $0.contains("2 of 2") }
        try expect(FakeInternet.addresses.all.count == 5 && FakeInternet.addresses.all.allSatisfy { $0.wholeMatch(of: /https:\/\/api\.nasa\.gov\/neo\/rest\/v1\/feed\?start_date=\d{4}-\d\d-\d\d&end_date=\d{4}-\d\d-\d\d/) != nil }, "\(FakeInternet.addresses.all)")
        try expect(Set(FakeInternet.apiKeys.all) == [key] && !journal.all.joined().contains(key), "the key goes in the header only, and to no log")
        await wearer("long")
        await runner.offer([])
    }
}
