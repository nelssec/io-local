import CryptoKit
import Darwin
import Foundation

// Tests of Lens/OnPhone/Install on a Mac: see test.sh. A made-up stock file is always used; the real
// one and the desktop's package only when INSTALL_FIXTURES names the folder they are in.

nonisolated(unsafe) var passed = 0
nonisolated(unsafe) var failed = 0

struct Wrong: Error { let what: String }
func log(_ text: String) { FileHandle.standardError.write(Data((text + "\n").utf8)) }
func expect(_ condition: Bool, _ what: @autoclosure () -> String) throws { if !condition { throw Wrong(what: what()) } }

@MainActor func test(_ name: String, _ body: @MainActor () async throws -> Void) async {
    do {
        try await body()
        passed += 1
        log("ok   \(name)")
    } catch {
        failed += 1
        log("FAIL \(name): \((error as? Wrong)?.what ?? "\(error)")")
    }
}

nonisolated(unsafe) let files = FileManager.default
let scratch = files.temporaryDirectory.appendingPathComponent("install-harness-\(getpid())")
try files.createDirectory(at: scratch, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
func fresh() throws -> URL {
    let folder = scratch.appendingPathComponent(UUID().uuidString)
    try files.createDirectory(at: folder, withIntermediateDirectories: true)
    return folder
}
func piece(_ data: Data) -> InstallRelease.Piece { MadeUp.piece(data) }
func listing(_ folder: URL) -> [String] { (try? files.contentsOfDirectory(atPath: folder.path)) ?? ["(no folder)"] }
@MainActor func builder(_ c: Case, _ work: URL, _ out: URL) -> InstallBuilder {
    var builder = InstallBuilder(stock: c.stock, mux: c.mux, payload: c.payload, release: c.release, output: out.appendingPathComponent("package.zip"))
    builder.workIn = work
    builder.layout = c.layout
    return builder
}

/// Build, expect it to stop in `step` with `words`, and leave nothing behind.
@MainActor func refuses(_ c: Case, _ step: InstallProblem.Step, _ words: String, change: (inout InstallBuilder) -> Void = { _ in }) async throws {
    let work = try fresh(), out = try fresh()
    var b = builder(c, work, out)
    change(&b)
    do {
        _ = try await b.build()
        throw Wrong(what: "it was accepted")
    } catch let problem as InstallProblem {
        try expect(problem.step == step && problem.words.contains(words), "stopped with: \(problem.localizedDescription)")
    }
    try expect(listing(work).isEmpty && listing(out).isEmpty, "left behind: \(listing(work)) \(listing(out))")
}

/// The same zip with some members' contents changed, or left out where the answer is nil.
func remade(_ url: URL, _ change: (String, Data) throws -> Data?) throws -> URL {
    let zip = try InstallZip(url), to = try fresh().appendingPathComponent("remade.zip")
    let writer = try InstallZipWriter(to)
    for member in zip.members { if let data = try change(member.name, zip.read(member.name)) { try writer.add(member, data) } }
    try writer.finish()
    return to
}

/// The case with another stock file, described as if it were the right one: what stops it then is
/// not its hash but the check that is meant to.
@MainActor func trusting(_ c: Case, _ stock: URL) throws -> Case {
    let data = try Data(contentsOf: stock)
    var c = c
    c.stock = stock
    c.release.stock.size = data.count
    c.release.stock.sha256 = InstallBytes.sha256(data)
    c.layout.stockSHA256 = c.release.stock.sha256
    return c
}

func flipped(_ data: Data, _ at: Int) -> Data {
    var data = data
    data[data.startIndex + at] ^= 1
    return data
}

func footprint() -> (now: Int, peak: Int) {
    var info = task_vm_info_data_t(), count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<natural_t>.size)
    let got = withUnsafeMutablePointer(to: &info) { $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) } }
    return got == KERN_SUCCESS ? (Int(info.phys_footprint), Int(info.ledger_phys_footprint_peak)) : (0, 0)
}

final class Most: @unchecked Sendable {
    private let lock = NSLock()
    private var value = 0
    private var ended = false
    func see(_ new: Int) { lock.withLock { value = max(value, new) } }
    func end() { lock.withLock { ended = true } }
    var most: Int { lock.withLock { value } }
    var over: Bool { lock.withLock { ended } }
}

@MainActor func tests(_ kind: String, _ c: Case) async throws {
    let good = try fresh().appendingPathComponent("good.zip")

    await test("\(kind): the package is the expected one, byte for byte, and nothing else is left") {
        let work = try fresh(), out = try fresh()
        let package = try await builder(c, work, out).build()
        let made = try Data(contentsOf: package.url)
        try expect(made == Data(contentsOf: c.wanted!), "the zips differ")
        try expect(package.match == .sameZip && package.sha256 == c.release.result.sha256 && package.size == made.count, "accepted as \(package.match.rawValue)")
        try expect(package.audit.count == 26 && package.audit.allSatisfy(\.passed), "audit: \(package.audit.filter { !$0.passed })")
        try expect(listing(work).isEmpty && listing(out) == ["package.zip"], "left behind: \(listing(work)) \(listing(out))")
        let contents = try package.contents()
        let rows = try JSONSerialization.jsonObject(with: contents.list) as! [[String: Any]]
        try expect(Set(rows.map { $0["Name"] as! String }) == Set(contents.members.keys), "the list and the files differ")
        for row in rows {
            let data = contents.members[row["Name"] as! String]!
            try expect(data.count == row["Size"] as! Int && InstallBytes.hex(Insecure.MD5.hash(data: data)) == row["Md5"] as! String, "\(row["Name"]!) does not match the list")
        }
        try made.write(to: good)
    }
    await test("\(kind): another stock file, one too short and one too long") {
        for change: (inout Data) -> Void in [{ $0 = flipped($0, $0.count / 2) }, { $0.removeLast(5000) }, { $0.append(0) }] {
            var data = try Data(contentsOf: c.stock)
            change(&data)
            var other = c
            other.stock = try fresh().appendingPathComponent("other.zip")
            try data.write(to: other.stock)
            try await refuses(other, .stock, "not RayNeo's original file")
        }
    }
    await test("\(kind): a release that describes another stock file as the right one") {
        var other = c
        other.release.stock.sha256 = String(repeating: "0", count: 64)
        try await refuses(other, .release, "not made for RayNeo's 1.0.8.22")
    }
    await test("\(kind): one flipped byte at each patch place") {
        for place in c.layout.patchPlaces {
            let stock = try remade(c.stock) { $0 == c.layout.mainMember ? flipped($1, place + 1) : $1 }
            try await refuses(trusting(c, stock), .image, "other bytes than expected at \(String(place, radix: 16))")
        }
    }
    await test("\(kind): one flipped byte elsewhere in the stock firmware") {
        let stock = try remade(c.stock) { $0 == c.layout.mainMember ? flipped($1, 0x400000) : $1 }
        try await refuses(trusting(c, stock), .image, "not the published one")
    }
    await test("\(kind): a zip cut short whose hash is taken as right") {
        let cut = try fresh().appendingPathComponent("cut.zip")
        try Data(contentsOf: c.stock).dropLast(5000).write(to: cut)
        try await refuses(trusting(c, cut), .stock, "not a zip file, or it is not whole")
    }
    await test("\(kind): packed bytes damaged inside a zip whose hash is taken as right") {
        let bad = try fresh().appendingPathComponent("bad.zip"), data = try Data(contentsOf: c.stock)
        try flipped(data, data.count / 2).write(to: bad)
        try await refuses(trusting(c, bad), .image, "is damaged")
    }
    await test("\(kind): a missing member") {
        for (name, step) in [(c.layout.mainMember, InstallProblem.Step.image), (c.layout.radioMember, .image), (c.layout.listMember, .list)] {
            try await refuses(trusting(c, remade(c.stock) { $0 == name ? nil : $1 }), step, "\(name) is not in the file")
        }
    }
    await test("\(kind): another radio part, and a file list written differently") {
        try await refuses(trusting(c, remade(c.stock) { $0 == c.layout.radioMember ? flipped($1, 9) : $1 }), .image, "radio part")
        try await refuses(trusting(c, remade(c.stock) { $0 == c.layout.listMember ? $1 + Data("x".utf8) : $1 }), .list, "not the published one")
        try await refuses(trusting(c, remade(c.stock) { $0 == c.layout.listMember ? Data("[]".utf8) : $1 }), .list, "not written as expected")
    }
    await test("\(kind): our own files changed, too long or absent") {
        for (key, name) in [(\Case.mux, "The boot switcher"), (\Case.payload, "The io-local firmware")] {
            for change: (Data) -> Data in [{ flipped($0, 100) }, { $0 + Data([0]) }, { $0.dropLast() }] {
                var other = c
                other[keyPath: key] = try fresh().appendingPathComponent("piece.bin")
                try change(Data(contentsOf: c[keyPath: key])).write(to: other[keyPath: key])
                try await refuses(other, .pieces, "\(name) is not the one in the release")
            }
            var none = c
            none[keyPath: key] = try fresh().appendingPathComponent("none.bin")
            try await refuses(none, .pieces, "could not be read")
        }
    }
    await test("\(kind): a wrong hash for the result, the firmware or the list") {
        let zeros = String(repeating: "0", count: 64)
        var other = c
        other.release.result.sha256 = zeros
        other.release.members[1].sha256 = zeros
        try await refuses(other, .result, "\(c.release.members[1].name) in the finished package is not the published one")
        other = c
        other.release.image.sha256 = zeros
        try await refuses(other, .release, "do not fit together")
        other.release.members = other.release.members.map { $0.name == c.layout.mainMember ? .init(name: $0.name, size: $0.size, sha256: zeros) : $0 }
        try await refuses(other, .image, "not the published one")
        other = c
        other.release.image.manifestSHA256 = zeros
        try await refuses(other, .release, "do not fit together")
        other.release.members = other.release.members.map { $0.name == c.layout.listMember ? .init(name: $0.name, size: $0.size, sha256: zeros) : $0 }
        try await refuses(other, .list, "not the published one")
    }
    await test("\(kind): the same contents packed at another level are accepted, and said to be that") {
        for level: Int32 in [1, 9] {
            let work = try fresh(), out = try fresh()
            var b = builder(c, work, out)
            b.level = level
            let package = try await b.build(), made = try Data(contentsOf: package.url)
            try expect(made != Data(contentsOf: c.wanted!), "level \(level) gave the same zip, so this tests nothing")
            try expect(package.match == .sameContents, "accepted as \(package.match.rawValue)")
            try expect(package.audit.count == 26 && package.audit.allSatisfy(\.passed), "the audit")
            try expect(package.size == made.count && package.sha256 == InstallBytes.sha256(made), "described as another zip")
            let contents = try package.contents(), wanted = try InstallZip(c.wanted!)
            try expect(contents.list == wanted.read(c.layout.listMember), "the list")
            try expect(contents.members.count == wanted.members.count - 1, "\(contents.members.count) files")
            for (name, data) in contents.members { try expect(data == wanted.read(name), "\(name) differs") }
        }
    }
    await test("\(kind): any one file differing by a byte is refused, and so is one too few, too many or elsewhere") {
        func refused(_ zip: URL, _ words: String) throws {
            do {
                let match = try InstallBuilder.match(Data(contentsOf: zip), c.release)
                throw Wrong(what: "accepted as \(match.rawValue)")
            } catch let fault as InstallFault {
                try expect(fault.words.contains(words), "stopped with: \(fault.words)")
            }
        }
        for member in c.release.members {
            for at in Set([0, member.size / 2, member.size - 1]) where member.size > 0 {
                try refused(remade(good) { $0 == member.name ? flipped($1, at) : $1 }, "\(member.name) in the finished package")
            }
            try refused(remade(good) { $0 == member.name ? $1 + Data([0]) : $1 }, "\(member.name) in the finished package")
            try refused(remade(good) { $0 == member.name ? nil : $1 }, "does not have the published files")
        }
        var other = c.release
        other.result.sha256 = String(repeating: "0", count: 64)
        try expect(try InstallBuilder.match(Data(contentsOf: good), other) == .sameContents, "the good one")
        for change: (inout [InstallRelease.Member]) -> Void in [{ $0.swapAt(0, 1) }, { $0.removeLast() }, { $0.append($0[0]) }, { $0 = [] }] {
            var wrong = other
            change(&wrong.members)
            do { _ = try InstallBuilder.match(Data(contentsOf: good), wrong); throw Wrong(what: "accepted with other files described") } catch is InstallFault {}
        }
    }
    await test("\(kind): a patch at another place, or one that leads elsewhere") {
        var other = c
        other.release.image.patches[0].at += 4
        try await refuses(other, .release, "do not fit together")
        // Described consistently, hashes and all: only the audit can stop this one.
        other = c
        other.release.image.patches[0].bytes = "03a0a910"
        var image = try InstallZip(good).read(c.layout.mainMember)
        image[c.layout.entryAt] = 3
        let md5 = InstallBytes.hex(Insecure.MD5.hash(data: image))
        let list = String(decoding: try InstallZip(good).read(c.layout.listMember), as: UTF8.self).replacingOccurrences(of: c.release.image.md5, with: md5)
        other.release.image.sha256 = InstallBytes.sha256(image)
        other.release.image.md5 = md5
        other.release.image.manifestSHA256 = InstallBytes.sha256(Data(list.utf8))
        other.release.members = other.release.members.map {
            $0.name == c.layout.mainMember ? .init(name: $0.name, size: $0.size, sha256: other.release.image.sha256)
                : $0.name == c.layout.listMember ? .init(name: $0.name, size: list.utf8.count, sha256: other.release.image.manifestSHA256) : $0
        }
        try await refuses(other, .audit, InstallAudit.Check.newEntry.rawValue)
    }
    await test("\(kind): no free space, as told beforehand") {
        try await refuses(c, .space, "MB free, and this iPhone has 12 MB") { $0.freeSpace = { _ in 12_000_000 } }
        try await refuses(c, .space, "MB free") { $0.freeSpace = { _ in InstallBuilder.spaceNeeded(for: c.release) - 1 } }
    }
    await test("\(kind): stopped by the user at each step") {
        for stop in InstallProblem.Step.allCases {
            let work = try fresh(), out = try fresh(), b = builder(c, work, out)
            let gate = Gate()
            let task = Task { try await b.build { if $0 == stop { gate.open(); gate.wait() } } }
            await gate.opened()
            task.cancel()
            gate.go()
            let result = await task.result
            // The last step has nothing after it to stop: then the package is whole.
            if stop == .saving {
                try expect(listing(out) == ["package.zip"], "nothing was saved")
            } else {
                guard case .failure(let error) = result, error is CancellationError else { throw Wrong(what: "went on after \(stop)") }
                try expect(listing(out).isEmpty, "a package after \(stop)")
            }
            try expect(listing(work).isEmpty, "left behind after \(stop): \(listing(work))")
        }
    }
    await test("\(kind): a good package stays when a later build fails, and what a killed build left goes") {
        let work = try fresh(), out = try fresh()
        _ = try await builder(c, work, out).build()
        let stale = work.appendingPathComponent("lens-install-work")
        try files.createDirectory(at: stale, withIntermediateDirectories: true)
        try Data(count: 1000).write(to: stale.appendingPathComponent("stock.zip"))
        var bad = c
        bad.release.result.sha256 = String(repeating: "0", count: 64)
        bad.release.members[0].size += 1
        do { _ = try await builder(bad, work, out).build(); throw Wrong(what: "it was accepted") } catch is InstallProblem {}
        try expect(try Data(contentsOf: out.appendingPathComponent("package.zip")) == Data(contentsOf: good), "the good package is gone")
        try expect(listing(work).isEmpty, "left behind: \(listing(work))")
    }
    await test("\(kind): the audit finds one changed byte in each region, and by the right check") {
        let l = c.layout, length = c.release.payload.size
        let regions: [(Int, InstallAudit.Check)] = [
            (0x1000, .stockBytes), (l.entryAt, .newEntry), (l.hooks[0].at, .newCalls), (l.hooks[1].at, .newCalls), (l.mux - 1, .stockPadding),
            (l.payload, .payloadMark), (l.payload + 8, .payloadLength), (l.payload + 0x64, .payloadLayout), (l.payload + length - 1, .payloadSum),
            (l.payload + length, .payloadPadding), (l.radio, .radioHeading), (l.radio + 8, .radioSum), (l.radio + 16 + l.radioSize - 1, .radioSame),
            (l.latch, .latch), (l.footer - 1, .latch), (l.footer, .footerPadding), (l.total - 1, .footer),
        ]
        for (place, wanted) in regions {
            var image = Data()
            let bad = try remade(good) { name, data in
                if name == l.mainMember { image = flipped(data, place); return image }
                return data
            }
            // With the list put right, so that only the check meant for the region can tell.
            let honest = try remade(bad) { name, data in
                name != l.listMember ? data : Data(String(decoding: data, as: UTF8.self)
                    .replacingOccurrences(of: c.release.image.md5, with: InstallBytes.hex(Insecure.MD5.hash(data: image))).utf8)
            }
            let work = try fresh()
            func failures(_ zip: URL) -> Set<InstallAudit.Check> { Set(InstallAudit(layout: l).run(stock: c.stock, candidate: zip, workIn: work).filter { !$0.passed }.map(\.check)) }
            try expect(failures(honest).contains(wanted) && !failures(honest).contains(.mainRow), "at \(String(place, radix: 16)): \(failures(honest))")
            try expect(failures(bad).contains(.mainRow), "the list did not tell at \(String(place, radix: 16))")
            try expect(listing(work).isEmpty, "left behind: \(listing(work))")
            for zip in [bad, honest] { try files.removeItem(at: zip) }
        }
    }
    await test("\(kind): the audit finds changed, damaged, missing and moved members, and changed rows") {
        func failures(_ stock: URL, _ zip: URL) throws -> Set<InstallAudit.Check> {
            let all = InstallAudit(layout: c.layout).run(stock: stock, candidate: zip, workIn: try fresh())
            try expect(all.count == 26, "\(all.count) checks")
            return Set(all.filter { !$0.passed }.map(\.check))
        }
        let main = c.layout.mainMember, list = c.layout.listMember, radio = c.layout.radioMember
        try expect(try failures(c.stock, good).isEmpty, "the good one")
        try expect(try failures(c.stock, remade(good) { $0 == radio ? flipped($1, 0) : $1 }) == [.changedMembers], "a changed member")
        try expect(try failures(c.stock, remade(good) { $0 == radio ? nil : $1 }) == [.sameMembers], "a missing member")
        try expect(try failures(good, good).contains(.stockFile), "another stock file")
        try expect(try failures(c.stock, c.stock).isSuperset(of: [.changedMembers, .imageSize, .newEntry, .newCalls, .payloadMark, .radioHeading, .footer]), "stock itself")
        try expect(try failures(c.stock, remade(good) { $0 == main ? nil : $1 }).count > 15, "no main firmware")
        func text(_ from: String, _ to: String) throws -> URL {
            try remade(good) { $0 == list ? Data(String(decoding: $1, as: UTF8.self).replacingOccurrences(of: from, with: to).utf8) : $1 }
        }
        try expect(try failures(c.stock, text("\"BurnMode\": 1", "\"BurnMode\": 2")) == [.mainRow, .otherRows], "changed rows")
        try expect(try failures(c.stock, text("[\n", "[\n  {},\n")).contains(.listLength), "one row more")
        let cut = try fresh().appendingPathComponent("cut.zip")
        try Data(contentsOf: good).dropLast(100).write(to: cut)
        try expect(try failures(c.stock, cut).contains(.wholeMembers), "a package cut short")
        let bytes = try Data(contentsOf: good), hurt = try fresh().appendingPathComponent("hurt.zip")
        try flipped(bytes, bytes.count / 2).write(to: hurt)
        try expect(try failures(c.stock, hurt).contains(.wholeMembers), "a damaged member")
    }
}

final class Gate: @unchecked Sendable {
    private let reached = DispatchSemaphore(value: 0), released = DispatchSemaphore(value: 0)
    func open() { reached.signal() }
    func wait() { released.wait() }
    func go() { released.signal() }
    func opened() async { await withCheckedContinuation { done in DispatchQueue.global().async { self.reached.wait(); done.resume() } } }
}

let environment = ProcessInfo.processInfo.environment
var real: Case?
if let path = environment["INSTALL_FIXTURES"], !path.isEmpty {
    let folder = URL(fileURLWithPath: path)
    real = Case(
        stock: folder.appendingPathComponent("stock.zip"), mux: folder.appendingPathComponent("io-local-mux.bin"), payload: folder.appendingPathComponent("io-local-payload.bin"),
        release: try JSONDecoder().decode(InstallRelease.self, from: Data(contentsOf: folder.appendingPathComponent("release.json"))),
        wanted: folder.appendingPathComponent("desktop.zip")
    )
}

// INSTALL_ONLY=releases leaves out the slow tests of the package itself.
let onlyReleases = environment["INSTALL_ONLY"] == "releases"
if let c = real, !onlyReleases {
    // First, while this process has done nothing else.
    await test("memory and space while the real package is made") {
        let work = try fresh(), out = try fresh(), before = footprint(), disk = Most()
        let watch = Thread {
            while !disk.over {
                let inside = work.appendingPathComponent("lens-install-work")
                disk.see(listing(inside).reduce(0) { $0 + (((try? files.attributesOfItem(atPath: inside.appendingPathComponent($1).path))?[.size] as? Int) ?? 0) })
                usleep(1000)
            }
        }
        watch.start()
        let start = Date()
        _ = try await builder(c, work, out).build()
        let took = Date().timeIntervalSince(start), after = footprint()
        disk.end()
        log(String(format: "     memory %.1f MB before, %.1f MB at most; %.1f MB of files at most, %.1f MB asked for; %.1f s",
                   Double(before.now) / 1e6, Double(after.peak) / 1e6, Double(disk.most) / 1e6, Double(InstallBuilder.spaceNeeded(for: c.release)) / 1e6, took))
        try expect(disk.most <= Int(InstallBuilder.spaceNeeded(for: c.release)), "it took more room than it asked for")
        try expect(after.peak - before.now < 30_000_000, "it took more memory than it should")
    }
}
if let small = environment["INSTALL_SMALL_DISK"], !small.isEmpty {
    await test("a disk that really fills up half way") {
        let c = try real ?? MadeUp.make(in: fresh()), work = URL(fileURLWithPath: small)
        // Of what is on the disk only our folder is looked at: macOS keeps its own things there.
        let had = Set(listing(work))
        var b = builder(c, work, work)
        b.freeSpace = { _ in .max }
        do {
            _ = try await b.build()
            throw Wrong(what: "it all fitted")
        } catch let problem as InstallProblem {
            try expect(problem.words.contains("ran out of space"), "stopped with: \(problem.localizedDescription)")
            log("     stopped with: \(problem.localizedDescription)")
        }
        try expect(Set(listing(work)) == had, "left behind: \(listing(work))")
    }
}
if !onlyReleases { try await tests("made-up", MadeUp.make(in: fresh())) }
await releaseTests()
await bundledTests()
await recoveryTests()
if let real {
    if !onlyReleases { try await tests("real", real) }
    await realReleaseTests(real)
} else {
    log("SKIP the real stock file and the desktop's package: INSTALL_FIXTURES is not set (see ios/InstallHarness/test.sh)")
}
try? files.removeItem(at: scratch)
log("\(passed) passed, \(failed) failed")
exit(failed == 0 ? 0 : 1)
