import Foundation
import Network
import WebKit

/// The dashboard creator: the owner's files, files from elsewhere, and that the page can reach nothing.

/// A server on this machine that only writes down that somebody called.
final class Doorbell: @unchecked Sendable {
    private let listener: NWListener
    let rung = Lines()
    var port: UInt16 { listener.port?.rawValue ?? 0 }

    init() throws {
        listener = try NWListener(using: .tcp, on: .any)
        listener.newConnectionHandler = { [rung] call in
            call.start(queue: .global())
            // A call that says nothing counts as well: a browser may connect ahead of asking.
            rung.note("connected")
            call.receive(minimumIncompleteLength: 1, maximumLength: 4096) { data, _, _, _ in
                rung.note(data.map { String(decoding: $0.prefix(60), as: UTF8.self).components(separatedBy: "\r\n")[0] } ?? "nothing said")
                call.send(content: Data("HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\nAccess-Control-Allow-Origin: *\r\n\r\nhi".utf8), completion: .contentProcessed { _ in call.cancel() })
            }
        }
        listener.start(queue: .global())
    }
    func stop() { listener.cancel() }
}

@MainActor func dashboardTests() async {
    let folder = FileManager.default.temporaryDirectory.appending(path: "dashboards-\(UUID().uuidString)", directoryHint: .isDirectory)
    defer { try? FileManager.default.removeItem(at: folder) }
    let good = #"{"format":1,"name":"Mine","pages":{"home":[{"kind":"clock","box":[56,12,120,40]}]},"when":{}}"#
    func refused(_ what: String, _ words: String? = nil, _ body: () throws -> Void) throws {
        do { try body() } catch let problem as DashboardFiles.Problem {
            if let words { try expect(problem.words.contains(words), "\(what): \(problem.words)") }
            return
        } catch { throw Failed(message: "\(what): \(error)") }
        throw Failed(message: "\(what) was let through")
    }

    await test("dashboards: saved, read back, renamed and deleted, and still there when Lens starts again") {
        let files = try DashboardFiles(folder: folder)
        try expect(files.list().isEmpty && files.draft == nil, "empty at first")
        let id = try files.save(nil, text: good)
        let other = try files.save(nil, text: good.replacingOccurrences(of: "Mine", with: "Another"))
        try expect(try files.load(id) == good, "the text as it was")
        let again = try DashboardFiles(folder: folder)
        try expect(again.list().map(\.name) == ["Another", "Mine"], "\(again.list())")
        try expect(try again.save(id, text: good.replacingOccurrences(of: "120", with: "130")) == id && again.list().count == 2, "saved over itself")
        try again.rename(id, to: "Renamed")
        let text = try again.load(id)
        try expect(again.list().map(\.name) == ["Another", "Renamed"] && text.contains("130") && text.contains("[56,12,130,40]"), text)
        try refused("a name that is too long", "plain letters") { try again.rename(id, to: String(repeating: "x", count: 21)) }
        try refused("a name of no letters") { try again.rename(id, to: "  ") }
        try again.delete(other)
        try again.delete(other)
        try expect(again.list().map(\.id) == [id], "deleted")
        try again.keep(draft: "{\"id\":null}")
        try expect(again.draft == "{\"id\":null}" && again.list().count == 1, "the draft is not in the list")
    }

    await test("dashboards: an id or a name can not lead out of the folder") {
        let files = try DashboardFiles(folder: folder)
        let outside = folder.deletingLastPathComponent().appending(path: "outside.iodash")
        try Data(good.utf8).write(to: outside)
        defer { try? FileManager.default.removeItem(at: outside) }
        for id in ["../outside", "..", "", "/etc/passwd", "draft", "x/../../outside", UUID().uuidString + "/../../outside", "%2e%2e/outside"] {
            try refused("load \(id)") { _ = try files.load(id) }
            try refused("save \(id)") { _ = try files.save(id, text: good) }
            try refused("delete \(id)") { try files.delete(id) }
        }
        try expect(FileManager.default.fileExists(atPath: outside.path), "nothing outside was touched")
        for (name, wanted) in [("../../etc/passwd", "etcpasswd.iodash"), ("Mine", "Mine.iodash"), ("", "dashboard.iodash"), ("...", "dashboard.iodash"), ("a/b\\c:d\u{0}\u{202e}", "abcd.iodash"), (String(repeating: "x", count: 300), String(repeating: "x", count: 40) + ".iodash")] {
            try expect(DashboardFiles.fileName(name) == wanted, "\(name) gave \(DashboardFiles.fileName(name))")
        }
    }

    await test("dashboards: a file from elsewhere that is too large, too new or not one is refused with words") {
        let file = folder.appending(path: "from-elsewhere.txt")
        func take(_ data: Data) throws { try data.write(to: file); _ = try DashboardFiles.take(file) }
        try take(Data(good.utf8))
        try refused("too large", "too large") { try take(Data(good.utf8) + Data(repeating: 0x20, count: 32_768)) }
        try refused("too new", "newer version") { try take(Data(good.replacingOccurrences(of: "\"format\":1", with: "\"format\":4").utf8)) }
        for text in ["", "hello", "[]", "{}", "null", #"{"format":"1","pages":{}}"#, #"{"format":0,"pages":{}}"#, #"{"format":1,"pages":[]}"#, String(repeating: "[", count: 30_000)] {
            try refused("\(text.prefix(30))", "not a dashboard") { try take(Data(text.utf8)) }
        }
        try refused("not text") { try take(Data([0xff, 0xfe, 0x00, 0xd8])) }
        try refused("a folder") { _ = try DashboardFiles.take(folder) }
        let files = try DashboardFiles(folder: folder)
        try refused("a hostile name is not kept") { _ = try files.save(nil, text: good.replacingOccurrences(of: "Mine", with: "a\\u0000b")) }
        // A stray file in the folder does not stop the rest from being listed.
        try Data("junk".utf8).write(to: folder.appending(path: UUID().uuidString + ".iodash"))
        try expect(files.list().count == 1, "the junk is passed over")
    }

    await test("dashboards: only bytes whose header adds up are handed to the link, which says it can not show them yet") {
        var layout = Data([0x44, 0x4C, 1, 0, 1, 1, 0, 0, 0, 0, 0, 0]) + Data(count: 20) + Data(count: 4) + Data(count: 16)
        try expect(try DashboardFiles.layout(layout.base64EncodedString()) == layout, "sound")
        try refused("one byte more") { _ = try DashboardFiles.layout((layout + [0]).base64EncodedString()) }
        try refused("not base64") { _ = try DashboardFiles.layout("***") }
        try refused("too many") { _ = try DashboardFiles.layout(Data(count: 1985).base64EncodedString()) }
        for version in 2...DashboardFiles.version {
            layout[2] = UInt8(version)
            try expect(try DashboardFiles.layout(layout.base64EncodedString()) == layout, "version \(version)")
        }
        layout[2] = UInt8(DashboardFiles.version + 1)
        try refused("another version") { _ = try DashboardFiles.layout(layout.base64EncodedString()) }
        let none = NoCustomDashboards()
        try expect(await none.canPreview() == false, "no preview")
        do { try await none.use(layout, name: "x"); throw Failed(message: "it said it was shown") } catch let problem as DashboardFiles.Problem {
            try expect(problem.words == "The glasses cannot show custom dashboards yet. This needs a firmware update.", problem.words)
        }
    }

    await test("dashboards: the page reaches nothing: no request, socket, frame, window or other page") {
        let door = try Doorbell()
        defer { door.stop() }
        try await until("the doorbell is up") { door.port != 0 }
        let at = "127.0.0.1:\(door.port)"
        let other = try Doorbell()
        defer { other.stop() }
        try await until("the other doorbell is up") { other.port != 0 }
        // A doorbell does ring for a page that is not closed in, so silence means something.
        let open = WKWebView(frame: .zero)
        open.loadHTMLString("<img src='http://127.0.0.1:\(other.port)/open'>", baseURL: nil)
        try await until("the other doorbell rings") { !other.rung.all.isEmpty }

        // A page with no policy of its own, so that it is Lens's block that is tested.
        let said = Lines()
        let html = """
        <!DOCTYPE html><html><head><link rel=stylesheet href="http://\(at)/css"><script src="http://\(at)/js"></script></head><body>
        <img src="http://\(at)/img"><iframe src="http://\(at)/frame"></iframe><video src="http://\(at)/video" autoplay></video>
        <div style="background:url(http://\(at)/bg)">x</div><form id=f action="http://\(at)/form" method=post></form><a id=a href="http://\(at)/link" ping="http://\(at)/ping">x</a>
        <script>
        const startUp = Promise.resolve();
        const lensDay = async () => {
          const out = [], tell = async (n, f) => { try { await f(); out.push(n + " worked"); } catch (e) { out.push(n + " refused"); } }, u = "http://\(at)/";
          await tell("fetch", () => fetch(u + "fetch")); await tell("fetch https", () => fetch("https://\(at)/s"));
          await tell("xhr", () => new Promise((y, n) => { const x = new XMLHttpRequest(); x.onload = y; x.onerror = n; x.open("GET", u + "xhr"); x.send(); }));
          await tell("socket", () => new Promise((y, n) => { const s = new WebSocket("ws://\(at)/ws"); s.onopen = y; s.onerror = n; }));
          await tell("module", () => import(u + "module.js")); await tell("events", () => new Promise((y, n) => { const s = new EventSource(u + "events"); s.onopen = y; s.onerror = n; }));
          await tell("rtc", () => new RTCPeerConnection()); await tell("microphone", () => navigator.mediaDevices.getUserMedia({ audio: true })); await tell("file", () => fetch("file:///etc/hosts"));
          try { navigator.sendBeacon(u + "beacon", "x"); } catch {} try { window.open(u + "window"); } catch {} new Image().src = u + "image";
          document.getElementById("a").click(); document.getElementById("f").submit(); location.href = u + "left";
          const n = document.createElement("iframe"); n.srcdoc = "<img src='" + u + "inner'><script>try{parent.webkit;webkit.messageHandlers.lens.postMessage({do:'from a frame'})}catch(e){}<\\/script>"; document.body.append(n);
          await new Promise(r => setTimeout(r, 700)); await webkit.messageHandlers.lens.postMessage({ do: "result", out: out.join(", ") });
        };
        </script></body></html>
        """
        let page = try await CreatorPage(html: html) { ask in said.note("\(ask["do"] ?? "") \(ask["out"] ?? "")"); return nil }
        do { try await page.show(day: [:]) } catch { throw Failed(message: "\((error as NSError).userInfo)") }
        try await until("the page has tried everything", seconds: 30) { !said.all.isEmpty }
        try await Task.sleep(for: .milliseconds(500))
        try expect(door.rung.all.isEmpty, "came through: \(door.rung.all)")
        try expect(said.all.count == 1 && !said.all[0].contains("worked") && said.all[0].contains("rtc refused"), "\(said.all)")
        try expect(page.web.url?.absoluteString ?? "about:blank" == "about:blank", "it went to \(String(describing: page.web.url))")
    }

    await test("dashboards: creator.html opens in it, takes a file and today's data, and saves through the bridge") {
        guard let html = try? String(contentsOf: URL(filePath: "Developer/lens-link/Lens/Resources/creator.html", relativeTo: .homeDirectory), encoding: .utf8) else { throw Failed(message: "creator.html is not there") }
        let files = try DashboardFiles(folder: folder.appending(path: "page", directoryHint: .isDirectory)), said = Lines()
        let page = try await CreatorPage(html: html) { ask in
            said.note(ask["do"] as? String ?? "")
            switch ask["do"] as? String {
            case "ready": return ["preview": false]
            case "list": return files.list().map { ["id": $0.id, "name": $0.name, "text": $0.text] }
            case "save": return try files.save(ask["id"] as? String, text: ask["text"] as? String ?? "")
            case "getDraft": return files.draft
            case "draft": try files.keep(draft: ask["text"] as? String ?? "")
            case "send":
                let layout = try DashboardFiles.layout(ask["bytes"] as? String ?? "")
                said.note("\(layout.count) bytes")
                return ["shown": false, "message": NoCustomDashboards.words]
            default: break
            }
            return nil
        }
        try await page.open(good)
        try await page.show(day: ["now": 600, "date": "Tue 14 Oct", "events": [["t": 660, "end": 690, "title": "Design review"]]])
        @MainActor func js(_ script: String) async throws -> String { try await page.web.callAsyncJavaScript(script, arguments: [:], in: nil, contentWorld: .page) as? String ?? "nothing" }
        try expect(try await js("return doc.name + ' ' + days[0].name + ' ' + faults.length") == "Mine My day right now 0", "opened")
        try expect(try await js("await save(); return document.getElementById('save').textContent") == "Saved" && files.list().map(\.name) == ["Mine"], "saved: \(files.list())")
        try expect(try await js("document.getElementById('send').click(); await new Promise(r => setTimeout(r, 300)); return document.getElementById('dlg').textContent").contains("cannot show custom dashboards yet"), "\(said.all)")
        try expect(said.all.contains("48 bytes") || said.all.contains("52 bytes"), "\(said.all)")
    }
}
