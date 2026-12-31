import AppKit
import Foundation

/// The part of an app's form that the app fills while it runs, and addresses on the owner's Tailscale.

private func scratch() -> URL { FileManager.default.temporaryDirectory.appending(path: "form-\(UUID().uuidString)", directoryHint: .isDirectory) }

private let listFields = """
,"subtitle":"What to show","sections":[{"key":"hub","title":"The hub","icon":"home","fields":["token","test"]},{"key":"all","title":"Devices","icon":"nothing-like-it","fields":["shown","sets"]}],
"settings":[{"key":"token","label":"Token","kind":"secret"},{"key":"test","label":"Test it","kind":"action"},{"key":"shown","label":"Shown","kind":"pick","from":"app","max":3,"inline":true,"required":true},
{"key":"sets","label":"Folders","kind":"groups","from":"app"},{"key":"one","label":"First","kind":"choice","from":"app"},{"key":"few","label":"Few","kind":"pick","options":["a","b"]},
{"key":"look","label":"Look","kind":"choice","style":"segments","options":["x","y"],"default":"y"}]
"""

@MainActor func hostedFormTests() async {
    await test("hosted apps: cards, lists the app fills, folders and buttons are read strictly from the manifest") {
        let package = try ZipMaker.app("1", listFields), kinds = package.fields.map(\.kind)
        try expect(kinds[1...5] == [.action, .pick(nil, max: 3), .groups(nil), .offered, .pick([.init(value: "a", label: "a"), .init(value: "b", label: "b")], max: 100)], "\(kinds)")
        try expect(package.fields.map(\.fromApp) == [false, false, true, true, true, false, false] && package.fields[2].inline && package.fields[6].segments && !package.fields[5].inline, "\(package.fields)")
        try expect(package.subtitle == "What to show" && package.sections.map(\.title) == ["The hub", "Devices"] && package.sections[1].fields == ["shown", "sets"], "\(package.sections)")
        try expect(HostedIcon.symbol(package.sections[0].icon) == "house" && HostedIcon.symbol(package.sections[1].icon) == HostedIcon.other, "icons")
        for symbol in Set(HostedIcon.symbols.values).union([HostedIcon.other]) { try expect(NSImage(systemSymbolName: symbol, accessibilityDescription: nil) != nil, "there is no symbol \(symbol)") }
        func field(_ more: String) -> String { ",\"settings\":[{\"key\":\"a\",\"label\":\"A\"\(more)}]" }
        func section(_ row: String) -> String { ",\"settings\":[{\"key\":\"a\",\"label\":\"A\",\"kind\":\"text\"}],\"sections\":[\(row)]" }
        for (what, more, words) in [
            ("from elsewhere", field(",\"kind\":\"pick\",\"from\":\"https://a.example\""), "only be \"app\""), ("from and options", field(",\"kind\":\"pick\",\"from\":\"app\",\"options\":[\"a\",\"b\"]"), "without options"),
            ("a pick of nothing", field(",\"kind\":\"pick\""), "2 to 20 options"), ("max over", field(",\"kind\":\"pick\",\"from\":\"app\",\"max\":101"), "from 1 to 100"), ("half a max", field(",\"kind\":\"pick\",\"from\":\"app\",\"max\":1.5"), "whole number"),
            ("a picked default", field(",\"kind\":\"pick\",\"options\":[\"a\",\"b\"],\"default\":\"a\""), "has a default"), ("a needed button", field(",\"kind\":\"action\",\"required\":true"), "\"required\""),
            ("another style", field(",\"kind\":\"choice\",\"options\":[\"a\",\"b\"],\"style\":\"html\""), "segments"), ("five segments", field(",\"kind\":\"choice\",\"options\":[\"a\",\"b\",\"c\",\"d\",\"e\"],\"style\":\"segments\""), "2 to 4"),
            ("inline text", field(",\"kind\":\"text\",\"inline\":true"), "\"inline\""), ("text from the app", field(",\"kind\":\"text\",\"from\":\"app\""), "\"from\""),
            ("a card without a title", section("{\"key\":\"s\",\"fields\":[\"a\"]}"), "needs a title"), ("a card of an unknown field", section("{\"key\":\"s\",\"title\":\"S\",\"fields\":[\"b\"]}"), "no field \"b\""),
            ("a field in two", section("{\"key\":\"s\",\"title\":\"S\",\"fields\":[\"a\"]},{\"key\":\"t\",\"title\":\"T\",\"fields\":[\"a\"]}"), "twice"), ("a card with a picture", section("{\"key\":\"s\",\"title\":\"S\",\"fields\":[\"a\"],\"image\":\"x.png\"}"), "\"image\""),
        ] {
            do {
                _ = try ZipMaker.app("1", more)
                throw Failed(message: "\(what) was taken")
            } catch let problem as HostedPackage.Problem { try expect(problem.words.contains(words), "\(what): \(problem.words)") }
        }
    }

    await test("hosted apps: one offered list feeds several fields, and the form says what comes first") {
        func made(_ more: String) throws -> HostedPackage {
            try ZipMaker.app("1", ",\"settings\":[{\"key\":\"hub\",\"label\":\"Hub\",\"kind\":\"address\",\"required\":true},{\"key\":\"token\",\"label\":\"Token\",\"kind\":\"secret\",\"required\":true},{\"key\":\"all\",\"label\":\"All\",\"kind\":\"pick\",\"from\":\"app\",\"required\":true}\(more)]")
        }
        let package = try made(",{\"key\":\"heat\",\"label\":\"Heat\",\"kind\":\"choice\",\"from\":\"app\",\"list\":\"all\",\"group\":\"Climate\"}"), heat = package.fields[3]
        try expect(heat.kind == .offered && heat.source == "all" && heat.group == "Climate" && package.fields[2].source == "all", "\(heat)")
        for (what, more) in [("nothing", "\"none\""), ("itself", "\"heat\""), ("a secret", "\"token\""), ("a number", "1")] {
            do {
                _ = try made(",{\"key\":\"heat\",\"label\":\"Heat\",\"kind\":\"choice\",\"from\":\"app\",\"list\":\(more)}")
                throw Failed(message: "a list of \(what) was taken")
            } catch let problem as HostedPackage.Problem { try expect(problem.words.contains("list of \"heat\""), problem.words) }
        }
        let root = scratch(), lists = HostedLists(storage: HostedStorage(folder: root))
        defer { try? FileManager.default.removeItem(at: root) }
        do {
            try lists.offer(#"{"key":"heat","items":[{"value":"a"}]}"#, package.fields, secrets: [])
            throw Failed(message: "a shared list was filled by its borrower")
        } catch let problem as HostedStorage.Problem { try expect(problem.words.contains("offer that one"), problem.words) }
        let hub = try HostedHome.read("https://ha.home.arpa")
        func next(_ typed: [String: String], _ on: Set<HostedHome> = []) -> String? { HostedSteps.next(package.fields, typed, allowed: { on.contains($0) }) }
        try expect(next([:]) == "To load the list, first fill in: Hub, Token.", "the pick itself is not asked for: \(next([:]) ?? "")")
        try expect(next(["hub": "https://ha.home.arpa", "token": " "], [hub]) == "To load the list, first fill in: Token.", "a token of nothing")
        try expect(next(["hub": "https://ha.home.arpa", "token": "t"]) == "To load the list, first switch on an address.", "not switched on")
        try expect(next(["hub": "https://ha.home.arpa/", "token": "t"], [hub]) == nil && next(["hub": "https://hub.local", "token": "t"], [hub]) != nil, "the address that is typed, and no other")
        // What is gone from the list stays chosen, and the app is given it.
        let kept = HostedField.accept(["hub": "https://ha.home.arpa", "token": "t", "all": #"["gone","here"]"#, "heat": "climate.gone"], package.fields)
        let settings = HostedSettings(package.fields, kept: kept.values)
        try expect(kept.wrong.isEmpty && settings.values["all"] == .list(["gone", "here"]) && settings.values["heat"] == .text("climate.gone"), "\(kept)")
    }

    await test("hosted apps: what is picked and put in folders keeps its order, has limits, and is in no backup") {
        let fields = try ZipMaker.app("1", listFields).fields
        func accept(_ typed: [String: String]) -> (values: [String: HostedValue], wrong: [String: String]) { HostedField.accept(typed, fields) }
        let folders = [HostedFolder(name: "Up", items: ["b", "a"]), HostedFolder(name: "Down", items: [])]
        let good = accept(["shown": #"["c","a"]"#, "sets": HostedValue.json(folders), "one": "z", "few": #"["b"]"#, "test": "x"])
        try expect(good.wrong.isEmpty && good.values == ["shown": .list(["c", "a"]), "sets": .folders(folders), "one": .text("z"), "few": .list(["b"])], "\(good)")
        let many = (0..<13).map { HostedFolder(name: "F\($0)", items: []) }, full = [HostedFolder(name: "F", items: (0..<51).map { "i\($0)" })], all = (0..<5).map { at in HostedFolder(name: "F\(at)", items: (0..<41).map { "i\($0)" }) }
        for (key, typed) in [("shown", #"["a","b","c","d"]"#), ("shown", #"["a","a"]"#), ("shown", "a"), ("shown", #"["a\nb"]"#), ("few", #"["c"]"#), ("one", "a\u{202E}b"), ("sets", HostedValue.json(many)), ("sets", HostedValue.json(full)),
                             ("sets", HostedValue.json(all)), ("sets", #"[{"name":" ","items":[]}]"#), ("sets", #"[{"name":"\#(String(repeating: "x", count: 41))","items":[]}]"#)] {
            try expect(accept([key: typed]).wrong[key] != nil, "\(key) took \(typed.prefix(60))")
        }
        let suite = "form-test-\(UUID().uuidString)", defaults = UserDefaults(suiteName: suite)!, root = scratch()
        defer { defaults.removePersistentDomain(forName: suite); try? FileManager.default.removeItem(at: root) }
        func store() -> HostedValues {
            let lists = HostedLists(storage: HostedStorage(folder: root))
            return HostedValues(defaults: defaults, vault: FakeVault()) { _ in lists }
        }
        let values = store()
        let empty = values.settings("a.b", fields)
        try expect(empty.missing == ["Shown"] && empty.values["shown"] == .list([]) && empty.values["sets"] == .folders([]) && empty.values["one"] == nil && empty.values["test"] == nil, "\(empty)")
        try values.keep(good.values, app: "a.b", fields)
        try await until("written") { ((try? String(contentsOf: root.appending(path: "saved.json"), encoding: .utf8)) ?? "").contains("Down") }
        // Another Lens, from the files alone.
        let again = store().settings("a.b", fields)
        try expect(again.values["shown"] == .list(["c", "a"]) && again.values["sets"] == .folders(folders) && again.missing.isEmpty, "\(again)")
        try expect(!String(decoding: defaults.data(forKey: HostedValues.key) ?? Data(), as: UTF8.self).contains("Down"), "folders among Lens's settings, which are backed up")
        try expect(try root.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup == true, "it is in the backup")
        try values.replaced("a.b", fields.filter { $0.key != "sets" }, sameMaker: true)
        try expect(values.settings("a.b", fields).values["shown"] == .list(["c", "a"]) && values.settings("a.b", fields).values["sets"] == .folders([]), "what the new file has no field for goes")
        try values.remove("a.b")
        try expect(!FileManager.default.fileExists(atPath: root.path), "it goes with the app")
    }

    await test("hosted apps: only the entries of its own lists are the app's to fill: plain, clipped, few enough and without secrets") {
        let package = try ZipMaker.app("1", listFields), root = scratch(), secret = "eyJ0b2tlbg.SECRET"
        defer { try? FileManager.default.removeItem(at: root) }
        let told = Lines()
        let lists = HostedLists(storage: HostedStorage(folder: root)) { told.note("changed") }
        func offer(_ key: String, _ items: Any) throws { try lists.offer(String(decoding: JSONSerialization.data(withJSONObject: ["key": key, "items": items]), as: UTF8.self), package.fields, secrets: [secret, "ab1"]) }
        try offer("shown", [["value": "a", "label": "<b>Lamp</b>\n[x](https://a.example)\u{202E}\u{200B}", "detail": String(repeating: "d", count: 200), "group": "Hall", "icon": "light"], ["value": "b", "icon": "https://a.example/x.png"]])
        let items = lists.items("shown")
        // Shown letter by letter, never read as anything.
        try expect(items[0].label == "<b>Lamp</b> [x](https://a.example)" && items[0].detail.count == HostedItem.maxDetail && items[0].icon == "light" && items[1] == .init(value: "b", label: "b"), "\(items)")
        try offer("shown", [["value": "a", "label": "Lamp"], ["value": "b"]])
        try offer("shown", [["value": "a", "label": "Lamp"], ["value": "b"]])
        try expect(told.all.count == 2, "the same again is no change: \(told.all.count)")
        for (what, key, rows) in [
            ("a field that is not there", "new", [["value": "a"]]), ("a field of the manifest's own", "few", [["value": "a"]]), ("a secret field", "token", [["value": "a"]]), ("a button", "test", [["value": "a"]]),
            ("no value", "shown", [["label": "a"]]), ("a long value", "shown", [["value": String(repeating: "x", count: 129)]]), ("a value of two lines", "shown", [["value": "a\nb"]]), ("one twice", "shown", [["value": "a"], ["value": "a"]]),
            ("a secret as value", "shown", [["value": secret]]), ("a secret in a label", "shown", [["value": "a", "label": "x \(secret) y"]]), ("one behind the clip", "shown", [["value": "a", "label": String(repeating: "x", count: 100) + secret]]),
            ("a short secret", "shown", [["value": "a", "detail": "ab1"]]), ("too many", "shown", (0...HostedItem.maxItems).map { ["value": "i\($0)"] }),
        ] as [(String, String, [[String: String]])] {
            do {
                try offer(key, rows)
                throw Failed(message: "\(what) was taken")
            } catch let problem as HostedStorage.Problem { try expect(!problem.words.contains("SECRET"), problem.words) }
        }
        try expect(lists.items("shown").map(\.label) == ["Lamp", "b"] && lists.items("token").isEmpty, "what was there stays")
        let large = HostedLists(storage: HostedStorage(folder: root.appending(path: "large")))
        let rows = (0..<HostedItem.maxItems).map { ["value": "sensor.number_\($0)", "label": "Sensor number \($0)", "group": "Hall"] }
        func json(_ rows: [[String: String]]) throws -> String { String(decoding: try JSONSerialization.data(withJSONObject: ["key": "shown", "items": rows]), as: UTF8.self) }
        try large.offer(json(rows), package.fields, secrets: [])
        try expect(large.items("shown").count == HostedItem.maxItems, "as many as there may be")
        do {
            try large.offer(json(rows.map { $0.merging(["detail": String(repeating: "d", count: 80)]) { $1 } }), package.fields, secrets: [])
            throw Failed(message: "over 64 KB was taken")
        } catch let problem as HostedStorage.Problem { try expect(problem.words.contains("64 KB"), problem.words) }
        // One line for a card, in three tones and nowhere else.
        func say(_ section: String, _ text: String, _ tone: String) throws { try lists.say(#"{"key":"\#(section)","text":"\#(text)","tone":"\#(tone)"}"#, package.sections, secrets: [secret]) }
        try say("hub", "Two routes", "ok")
        try expect(lists.status("hub") == .init(text: "Two routes", tone: .ok), "\(String(describing: lists.status("hub")))")
        for (section, text, tone) in [("nowhere", "x", "ok"), ("hub", "x", "red"), ("hub", secret, "ok")] {
            do {
                try say(section, text, tone)
                throw Failed(message: "\(section) \(tone) was taken")
            } catch is HostedStorage.Problem {}
        }
        try say("hub", String(repeating: "y", count: 99), "warn")
        try expect(lists.status("hub")?.text.count == HostedStatus.maxText, "clipped")
        lists.forgetStatus()
        try expect(lists.status("hub") == nil, "saved anew, what was said is over")
        var taken = 0
        for n in 0..<50 { if (try? offer("one", [["value": "v\(n)"]])) != nil { taken += 1 } }
        try expect(taken < HostedLists.offersAMinute, "without end: \(taken)")
    }

    await test("hosted apps: the form starts the app for a list or a button, shows its one line, and lets it go") {
        let root = scratch(), secret = "eyJ0b2tlbg.SECRET", log = Lines()
        defer { try? FileManager.default.removeItem(at: root) }
        func run(_ what: HostedErrand.What, _ key: String, _ script: String, seconds: Double = 10) async throws -> (HostedErrand.Outcome, HostedLists, HostedStorage) {
            let folder = root.appending(path: UUID().uuidString), package = try ZipMaker.app(script, listFields)
            let lists = HostedLists(storage: HostedStorage(folder: folder.appending(path: "form"))), storage = HostedStorage(folder: folder.appending(path: "saved"))
            let settings = HostedSettings(package.fields, kept: ["token": .secret(secret), "sets": .folders([.init(name: "Up", items: ["b", "a"])])])
            let came = await HostedErrand.run(what, key, package: package, grants: .init(settings: settings, storage: storage, lists: lists), wires: .fake, seconds: seconds) { event in
                if case .log(let words) = event { log.note(words) }
            }
            return (came, lists, storage)
        }
        let start = "iolocal.on('stop', () => { iolocal.storage.set('stopped', 1); }); iolocal.draw((c) => c.text('x', 100, 100));"
        let (filled, lists, storage) = try await run(.offer, "shown", start + """
        iolocal.on('offer', async (key) => {
          await new Promise((done) => setTimeout(done, 200));
          const [set] = iolocal.settings.get('sets');
          iolocal.settings.offer(key, ['a', { value: 'b', label: set.name + set.items.join('') }]);
          iolocal.settings.status('hub', { text: 'Here', tone: 'ok' });
          try { iolocal.settings.offer('more', ['a']); } catch (e) { return e.message; }
        });
        """)
        try expect(filled.went && filled.text.contains("no field \"more\"") && lists.items("shown").map(\.label) == ["a", "Upba"] && lists.status("hub")?.text == "Here", "\(filled) \(lists.items("shown"))")
        try expect(try storage.keys().isEmpty, "it was told to stop, and could write over what the one on the glasses saves")
        for (what, script, went, words) in [
            ("a line", "iolocal.on('action', (key) => 'Did ' + key + '\\n<a href=x>now</a>');", true, "Did test <a href=x>now</a>"), ("nothing to say", "iolocal.on('action', () => {});", true, ""),
            ("a long line", "iolocal.on('action', () => 'z'.repeat(400));", true, String(repeating: "z", count: HostedErrand.maxText)), ("a mistake", "iolocal.on('action', () => { throw new Error('No hub here'); });", false, "No hub here"),
            ("a promise broken", "iolocal.on('action', async () => { throw new Error('Not today'); });", false, "Not today"), ("no handler", "1", false, "The app has nothing that does this."),
            ("a secret", "iolocal.on('action', () => 'It is ' + iolocal.settings.get('token'));", true, "The app's answer had a secret in it and is not shown."),
            ("a secret in a mistake", "iolocal.on('action', () => { throw new Error(iolocal.settings.get('token')); });", false, "The app's answer had a secret in it and is not shown."),
            ("a secret as it starts", "throw new Error(iolocal.settings.get('token'));", false, "The app's answer had a secret in it and is not shown."),
            ("one that hangs", "iolocal.on('action', () => { for (;;); });", false, "The app was stopped: it did not come to an end."),
        ] {
            let came = try await run(.action, "test", script).0
            try expect(came == .init(text: words, went: went), "\(what): \(came)")
        }
        let late = try await run(.action, "test", "iolocal.on('action', () => new Promise(() => {}));", seconds: 1).0
        try expect(late == .init(text: "The app did not answer within 1 seconds.", went: false), "\(late)")
        try expect(!log.all.joined().contains("SECRET"), "\(log.all)")
        // One without a form of its own, or not on the phone's desk, has no way in.
        let (_, said) = try app("try { iolocal.settings.offer('shown', []); } catch (e) { console.log(e.message); }", listFields)
        try await until("told so") { said.logs.count == 1 || said.ended != nil }
        try expect(said.logs.first?.contains("no form") == true, "\(said.all)")
    }
}

@MainActor func hostedTailscaleTests() async {
    await test("hosted apps: a Tailscale address is the owner's to type, and no other name or manifest may lead there") {
        for (typed, origin) in ["100.64.0.1:8123": "http://100.64.0.1:8123", "http://100.127.255.254": "http://100.127.255.254", "https://home.net-1.ts.net": "https://home.net-1.ts.net", "HOME.net-1.TS.NET:8123": "http://home.net-1.ts.net:8123", "http://[fd7a:115c:a1e0::5]:8123": "http://[fd7a:115c:a1e0::5]:8123"] {
            let home = try HostedHome.read(typed)
            try expect(home.origin == origin && home.overTailscale, "\(typed): \(home)")
        }
        // What a tester may type, and what is made of it.
        for (typed, origin) in ["192.168.1.20:8123": "http://192.168.1.20:8123", "http://192.168.1.20:8123": "http://192.168.1.20:8123", "https://192.168.1.20:8123": "https://192.168.1.20:8123", "http://[fd00::20]:8123": "http://[fd00::20]:8123", "fd00::20": "http://[fd00::20]",
                                "http://homeassistant.local:8123": "http://homeassistant.local:8123", "100.101.102.103:8123": "http://100.101.102.103:8123", "https://100.101.102.103:8123": "https://100.101.102.103:8123", "http://ha.tailnet-name.ts.net:8123": "http://ha.tailnet-name.ts.net:8123"] {
            try expect(try HostedHome.read(typed).origin == origin, typed)
            // Typed, it can be switched on; in a manifest's networkHosts it is said what to do instead.
            let asks = try ZipMaker.app("1", ",\"networkHosts\":[\"\(typed)\",\"api.example.com\"],\"settings\":[{\"key\":\"a\",\"label\":\"A\",\"kind\":\"address\"}]")
            try expect(asks.homeRefused == [typed] && asks.hosts == ["api.example.com"], "\(asks.homeRefused)")
            let settings = HostedSettings(asks.fields, kept: HostedField.accept(["a": typed], asks.fields).values), home = try HostedHome.read(typed), url = URL(string: origin + "/api/")!
            try expect(asks.named(settings) == [home], "\(typed): \(asks.named(settings))")
            try expect(HostedNet.check(url, manifest: [], approved: [], named: [home], homes: []) == .failure(.notApproved(origin)) && HostedNet.check(url, manifest: [], approved: [], named: [home], homes: [home]) == .success(.home(home)), "\(typed): off by default, then on")
            try expect(HostedNet.check(url, manifest: [], approved: []) == .failure(.notNamed(origin)) || home.host.hasSuffix(".ts.net"), "\(typed): from a script alone")
        }
        // As a tester typed them, two names with https and no port; and as copied text can bring them.
        for (typed, origin) in ["https://ha.home.arpa": "https://ha.home.arpa", "https://ha.example.ts.net": "https://ha.example.ts.net", "\u{2060}https://ha.home.arpa\u{200B}": "https://ha.home.arpa", "https://ha.home.arpa\u{FEFF}\n": "https://ha.home.arpa", "\u{FFFC}https://\u{200E}ha.home.arpa/ ": "https://ha.home.arpa"] {
            try expect(try HostedHome.read(typed).origin == origin, typed.debugDescription)
        }
        for (typed, words) in ["https://h\u{430}.home.arpa": "That is not an address: type one like", "my home": "That is not an address: type one like", "http://": "That is not an address: type one like", "8.8.8.8:8123": "8.8.8.8 is not on your home network or your Tailscale", "http://192.168.1.20:8123/lovelace": "Type only the address", "192.168.1.20:8123?a=1": "Type only the address",
                               "http://api.rayneo.com": "Lens always refuses api.rayneo.com", "100.63.0.1": "100.63.0.1 is not on your home network"] {
            do {
                _ = try HostedHome.read(typed)
                throw Failed(message: "\(typed) was taken")
            } catch let problem as HostedPackage.Problem { try expect(problem.words.hasPrefix(words) && problem.words.hasSuffix("."), "\(typed): \(problem.words)") }
        }
        try expect(try ZipMaker.app("1", ",\"networkHosts\":[\"api.rayneo.com\"]").homeRefused.isEmpty, "a listed host is no home address")
        for no in ["100.63.255.255", "100.128.0.1", "http://100.64.0.1/x", "8.8.8.8"] { try expect((try? HostedHome.read(no)) == nil, "\(no) was taken") }
        for plain in ["192.168.1.20", "hub.local", "ts.net", "home.ts.net.example.com", "http://[fd00::5]"] { try expect(try !HostedHome.read(plain).overTailscale, plain) }
        for (ip, wanted) in ["100.64.0.1": true, "100.127.0.1": true, "100.128.0.1": false, "100.63.0.1": false, "fd7a:115c:a1e0:ab12::1": true, "fd7a:115c:a1e1::1": false, "192.168.1.1": false] { try expect(HostedIP(ip)?.isTailscale == wanted, ip) }
        try expect(HostedIP("100.64.0.1")!.isInside && !HostedIP("100.64.0.1")!.isPrivate, "not for a public name, and not a home network's")
        let package = try ZipMaker.app("1", ",\"homeHosts\":[\"http://100.64.0.1:8123\",\"http://home.net-1.ts.net\",\"http://[fd7a:115c:a1e0::5]\",\"http://hub.local\"],\"networkHosts\":[\"100.64.0.1\"]")
        try expect(package.homes.map(\.origin) == ["http://hub.local"] && package.refusedHosts.count == 4 && package.hosts.isEmpty, "\(package.homes) \(package.refusedHosts)")
        for address in ["http://100.64.0.1", "http://home.net-1.ts.net"] {
            do {
                _ = try ZipMaker.app("1", ",\"settings\":[{\"key\":\"a\",\"label\":\"A\",\"kind\":\"address\",\"default\":\"\(address)\"}]")
                throw Failed(message: "\(address) was taken as a default")
            } catch is HostedPackage.Problem {}
        }
        log("     Tailscale is \(HostedIP.tailscaleIsOn() ? "on" : "off") on this machine, by its interfaces")
    }

    await test("hosted apps: over Tailscale only through its tunnel; else the request fails in words and no token goes out") {
        let device = try HomeDevice { line, _, _ in
            let path = line.split(separator: " ")[1]
            return path.hasPrefix("/to?") ? HomeDevice.say("302 Found", "", "Location: \(path.dropFirst(4).removingPercentEncoding!)\r\n") : HomeDevice.say("200 OK", "hello")
        }
        defer { device.stop() }
        try await until("the device is up") { device.port != 0 }
        let town = Neighbourhood([
            "hub.local": ["192.168.1.20"], "home.net-1.ts.net": ["100.101.102.103", "fd7a:115c:a1e0::5"], "six.net-1.ts.net": ["fd7a:115c:a1e0::5"], "public.net-1.ts.net": ["203.0.113.5"], "lan.net-1.ts.net": ["192.168.1.20"],
            "mixed.net-1.ts.net": ["203.0.113.5", "192.168.1.20", "100.101.102.103"], "sly.local": ["100.101.102.103"], "sly6.local": ["fd7a:115c:a1e0::5"], "sly.example.com": ["100.101.102.103"], "one.example": ["203.0.113.1"],
        ], port: device.port)
        let homes = try ["http://hub.local", "http://home.net-1.ts.net:8123", "http://six.net-1.ts.net", "http://public.net-1.ts.net", "http://lan.net-1.ts.net", "http://mixed.net-1.ts.net", "http://sly.local", "http://sly6.local", "http://100.101.102.103:8123"].map { try HostedHome.read($0) }
        let off = try HostedHome.read("http://100.101.102.104"), hosts: Set<String> = ["one.example", "sly.example.com"], said = Lines()
        func net(_ wires: HostedWires) -> HostedFetch {
            HostedFetch(app: "t", leave: .init(manifest: hosts, approved: hosts, named: Set(homes + [off]), homes: Dictionary(uniqueKeysWithValues: homes.map { ($0, "") })), wires: wires) { said.note($0) }
        }
        let on = net(town.wires)
        defer { on.close() }
        func why(_ net: HostedFetch, _ url: String) async throws -> any Error {
            do { _ = try await net.fetch(.init(url: url, headers: ["Authorization": "Bearer t0ken"])) } catch { return error }
            throw Failed(message: "\(url) was let through")
        }
        func refused(_ url: String, _ wanted: HostedNet.Refusal) async throws {
            let trouble = try await why(on, url)
            try expect(trouble as? HostedNet.Refusal == wanted, "\(url): \(trouble)")
        }
        for url in ["http://home.net-1.ts.net:8123/", "http://100.101.102.103:8123/", "http://six.net-1.ts.net/"] {
            let answer = try await on.fetch(.init(url: url, headers: ["Authorization": "Bearer t0ken"]))
            try expect(answer.status == 200 && device.heard.all.last!.contains("t0ken"), url)
        }
        try expect(town.dialled.all == ["100.101.102.103 8123", "100.101.102.103 8123", "fd7a:115c:a1e0::5 80"], "\(town.dialled.all)")
        _ = try await on.fetch(.init(url: "http://mixed.net-1.ts.net/"))
        try expect(town.dialled.all.last == "100.101.102.103 80", "of several only the one on Tailscale: \(town.dialled.all)")
        // Its own switch, to the letter.
        try await refused("http://100.101.102.104/", .notApproved("http://100.101.102.104"))
        try await refused("http://100.101.102.103:8124/", .notNamed("http://100.101.102.103:8124"))
        // Names that lie about where they are.
        var before = (town.dialled.all.count, device.heard.all.count)
        for host in ["public.net-1.ts.net", "lan.net-1.ts.net"] { try await refused("http://\(host)/", .notTailscale(host)) }
        for host in ["sly.local", "sly6.local"] { try await refused("http://\(host)/", .leadsToTailscale(host)) }
        FakeInternet.asked.clear()
        try await refused("https://sly.example.com/", .leadsHome("sly.example.com"))
        try expect(FakeInternet.asked.all.isEmpty, "a public name that leads to Tailscale")
        try expect(town.dialled.all.count == before.0 && device.heard.all.count == before.1, "one of them was connected to")
        // Redirects.
        func to(_ from: String, _ url: String) -> String { from + "/to?" + url.addingPercentEncoding(withAllowedCharacters: .alphanumerics)! }
        before = (town.dialled.all.count, 0)
        try await refused(to("http://hub.local", "http://100.101.102.103:8123/"), .changing)
        try await refused(to("http://100.101.102.103:8123", "http://hub.local/"), .changing)
        try expect(town.dialled.all.count == before.0 + 2, "only the first of each was asked")
        FakeInternet.redirects = ["/tail": "http://100.101.102.103:8123/"]
        try await refused("https://one.example/tail", .crossing)
        _ = try await on.fetch(.init(url: to("http://100.101.102.103:8123", "http://home.net-1.ts.net:8123/"), headers: ["Authorization": "Bearer t0ken"]))
        try expect(!device.heard.all.last!.contains("t0ken"), "a token was handed on")
        // Tailscale off: nothing is looked up, nothing is dialled.
        before = (town.dialled.all.count, device.heard.all.count)
        let asked = town.asked.all.count
        town.tailscale = false
        for url in ["http://home.net-1.ts.net:8123/", "http://100.101.102.103:8123/"] {
            let trouble = try await why(on, url)
            try expect(trouble as? HostedHomeTrouble == .tailscaleOff && trouble.localizedDescription == "Tailscale is off on this iPhone", "\(url): \(trouble)")
        }
        try expect(town.dialled.all.count == before.0 && town.asked.all.count == asked, "something went out with Tailscale off")
        do {
            try await HostedFetch.knock(homes[1], pin: "", wires: town.wires, patience: 1)
            throw Failed(message: "it was knocked at")
        } catch HostedHomeTrouble.tailscaleOff {}
        // It says it is on, and the only way there is no tunnel, as with a carrier's own 100.64 network:
        // the stand-in listens and would answer, and hears nothing.
        town.tailscale = true
        var carrier = town.wires
        carrier.tunnel = .other
        let mobile = net(carrier)
        defer { mobile.close() }
        let carried = try await why(mobile, "http://100.101.102.103:8123/")
        try expect(carried as? HostedHomeTrouble == .tailscaleOff, "without a tunnel: \(carried)")
        try await Task.sleep(for: .milliseconds(200))
        try expect(device.heard.all.count == before.1, "the token went out: \(device.heard.all.last ?? "")")
        let home = try await on.fetch(.init(url: "http://hub.local/"))
        try expect(home.status == 200, "home goes on as before")
        try expect(!said.all.joined().contains("t0ken"), "\(said.all)")
    }
}
