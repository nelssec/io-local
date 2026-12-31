import Foundation

/// The recovery program as far as Lens can tell, on paper: the same checks, answers and restarts, and no flash.
@MainActor final class PaperRecovery: RecoveryLink {
    var running = RecoveryCopy.a
    var os = "recovery"
    var battery = 80
    var package = true
    var approved = true
    /// The checksums of the programs that lie there whole.
    var there: [String: UInt32] = ["A": 1, "B": 2]
    /// Pieces that get lost: how many are still to be lost, at every eleventh.
    var losing = 0
    /// What the next order says instead of what it should.
    var instead: RecoveryWire.Answer?
    var hangsUp = false
    var notWritten = false

    private(set) var frames = Data()
    private(set) var sent = 0
    private(set) var looks = 0
    private(set) var started: String?
    private var staged = Data(), size = 0, checksum: UInt32 = 0, sha256 = "", writing = (0, 0), got = 0

    private func note(_ business: RNLink.Business, _ payload: Data) {
        sent += 1
        frames.append(RNLink.frame(sequence: UInt16(truncatingIfNeeded: sent), business: business, payload: payload))
    }

    private func said(_ kind: Int, _ json: String) throws -> RNLink.Envelope { try RNLink.parseEnvelope(RNLink.envelope(kind: kind, json: json)) }

    private func take(_ envelope: RNLink.Envelope) -> Int {
        got += 1
        if losing > 0, got % 11 == 0 { losing -= 1 } else if envelope.json["o"]?.int == staged.count { staged.append(envelope.data) }
        return staged.count
    }

    func post(_ payload: Data) async throws {
        note(.diagnostics, payload)
        _ = take(try RNLink.parseEnvelope(payload))
    }

    func ask(_ kind: Int, _ payload: Data) async throws -> RNLink.Envelope {
        let asked = try RNLink.parseEnvelope(payload)
        try expect(asked.kind == kind, "asked for \(kind) with \(asked.kind)")
        if kind != 3 { note(.diagnostics, payload) }
        switch kind {
        case 3:
            looks += 1
            let mine: UInt32 = there[running.rawValue] ?? 0, other: UInt32 = there[running.other.rawValue] ?? 0
            let copy = running == .a ? 0 : 1, stock = package ? 1 : 0
            let first = "{\"os\":\"\(os)\",\"copy\":\(copy),\"package\":\(stock),\"restoring\":0,\"bat\":\(battery)"
            return try said(3, first + ",\"crc\":\(mine),\"other\":\(other),\"done\":\(writing.0),\"of\":\(writing.1)}")
        case 10:
            (staged, size) = (Data(), asked.json["size"]?.int ?? 0)
            checksum = UInt32(asked.json["crc32"]?.int ?? 0)
            sha256 = asked.json["sha256"]?.string ?? ""
            return try said(10, "{\"ok\":1,\"max\":778240,\"chunk\":200,\"win\":8}")
        case 11:
            let before = staged.count
            let next = take(asked)
            return try said(11, "{\"ok\":\(next > before ? 1 : 0),\"next\":\(next)}")
        default:
            let good = whole && (try? RecoveryImage(staged))?.place == .ioLocal
            if good { started = "io-local" }
            return try said(12, good ? "{\"ok\":1,\"flashing\":1}" : "{\"ok\":0,\"flashing\":0}")
        }
    }

    private var whole: Bool { size > 0 && staged.count == size && InstallBytes.sha256(staged) == sha256 }

    func order(_ payload: Data) async throws -> Data? {
        note(.recovery, payload)
        guard let first = payload.first, let order = RecoveryWire.Order(rawValue: first) else { throw Wrong(what: "an unknown order") }
        func say(_ answer: RecoveryWire.Answer) -> Data { InstallBytes.little(answer.rawValue) }
        if let instead { return say(instead) }
        if hangsUp { return nil }
        switch order {
        case .replaceOther:
            guard whole, payload.dropFirst() == InstallBytes.little(checksum), let image = try? RecoveryImage(staged), image.place == .recovery(running.other) else { return say(.image) }
            there[running.other.rawValue] = 0
            for part in 0..<4 {
                writing = (part, 4)
                try await Task.sleep(for: .milliseconds(40))
            }
            writing = (0, 0)
            if !notWritten { there[running.other.rawValue] = checksum }
            return say(.done)
        case .startOther:
            guard there[running.other.rawValue] != 0 else { return say(.no) }
            started = running.other.rawValue
        case .startIoLocal: started = "io-local"
        case .stockByUpdater, .stockByRecovery:
            guard package else { return say(.package) }
            guard approved || order == .stockByUpdater else { return say(.notApproved) }
            started = "stock"
        default: return say(.done)
        }
        return nil
    }
}

/// What was said on the way.
@MainActor final class RecoverySteps {
    private(set) var all: [RecoveryProgress] = []
    func add(_ step: RecoveryProgress) { all.append(step) }
}

/// The made-up images of io-local/recovery/tools/lens_vectors.py.
func madeUpImage(_ name: String) -> Data {
    let magic: UInt32 = name == "io-local" ? 0x4F52_4E47 : 0x5956_4352
    let base: UInt32 = switch name {
    case "io-local": 0xA9_C000
    case "recovery-a": 0xD0_0000
    default: 0x19_2000
    }
    var out = Data((0..<RecoveryVectors.imageSize).map { UInt8(($0 * 7 + ($0 >> 8)) & 0xFF) })
    let words: [(Int, UInt32)] = [(0, magic), (8, UInt32(RecoveryVectors.imageSize)), (0x64, 0x1000_0000 + base + 0x15)]
    for (at, word) in words {
        out.replaceSubrange(at..<(at + 4), with: InstallBytes.little(word))
    }
    return sealed(out)
}

func sealed(_ image: Data) -> Data {
    var image = image
    let rest = Data(image[0..<0x20]) + Data(image[0x24...])
    image.replaceSubrange(0x20..<0x24, with: InstallBytes.little(rest.withUnsafeBytes { InstallBytes.crc32($0) }))
    return image
}

@MainActor func recoveryTests() async {
    func hex(_ data: Data) -> String { InstallBytes.hex(data) }
    @MainActor func refused(_ words: String, _ what: String, _ body: @MainActor () async throws -> Void) async throws {
        do { try await body() } catch let refusal as RecoveryRefusal {
            return try expect(refusal.words.contains(words), "\(what): \(refusal.words)")
        }
        throw Wrong(what: "\(what) was accepted")
    }
    @MainActor func recovery(_ paper: PaperRecovery) -> Recovery {
        var out = Recovery(link: paper)
        out.betweenLooks = .milliseconds(10)
        return out
    }

    await test("recovery: every message is the one the program itself is tested with") {
        for (index, order) in RecoveryWire.Order.allCases.enumerated() {
            let number = UInt32(order.rawValue) * 0x0102_0304
            let payload = RecoveryWire.order(order, number: number, data: order == .pageBytes ? Data("page".utf8) : Data())
            try expect(hex(RNLink.frame(sequence: 1, business: .recovery, payload: payload)) == RecoveryVectors.orders[index], "order \(order)")
        }
        try expect(RecoveryVectors.orders.count == RecoveryWire.Order.allCases.count, "orders Lens does not know")
        let b = try RecoveryImage(madeUpImage("recovery-b"))
        for (payload, wanted) in [(RecoveryWire.status, RecoveryVectors.status), (RecoveryWire.begin(b), RecoveryVectors.begin), (RecoveryWire.commit, RecoveryVectors.commit)] {
            let made = hex(RNLink.frame(sequence: 1, business: .diagnostics, payload: payload))
            try expect(made == wanted, "\(made) and not \(wanted)")
        }
        for (name, sum) in RecoveryVectors.images { try expect(InstallBytes.sha256(madeUpImage(name)) == sum, "the made-up \(name)") }
    }
    await test("recovery: a whole conversation is the same, frame for frame") {
        let paper = PaperRecovery()
        let b = try RecoveryImage(madeUpImage("recovery-b"))
        try await recovery(paper).replaceOther(b)
        try expect(InstallBytes.sha256(paper.frames) == RecoveryVectors.replacing, "replacing the other copy, \(paper.sent) frames")
        try expect(paper.there["B"] == b.checksum && paper.started == nil, "not written, or started without being told")
        let other = PaperRecovery()
        try await recovery(other).installIoLocal(RecoveryImage(madeUpImage("io-local")))
        try expect(InstallBytes.sha256(other.frames) == RecoveryVectors.updating && other.started == "io-local", "sending an io-local, \(other.sent) frames")
    }
    await test("recovery: what the glasses answer is read right, and io-local is not taken for the recovery") {
        var reader = RNLink.FrameReader()
        for (index, text) in RecoveryVectors.answers.enumerated() {
            let frame = try reader.feed(InstallBytes.unhex(text)!)[0]
            try expect(try RecoveryWire.answer(frame.payload).rawValue == UInt32(index) && frame.business == RNLink.Business.recovery.rawValue, "answer \(index)")
        }
        try expect(RecoveryVectors.answers.count == RecoveryWire.Answer.allCases.count, "answers Lens does not know")
        let frame = try reader.feed(InstallBytes.unhex(RecoveryVectors.statusAnswer)!)[0]
        let status = try RecoveryStatus(RNLink.parseEnvelope(frame.payload))
        let sums = try ["recovery-a", "recovery-b"].map { try RecoveryImage(madeUpImage($0)).checksum }
        try expect(status?.copy == .a && status?.battery == 80 && status?.package == false && status?.checksum == sums[0] && status?.other == sums[1] && status?.toWrite == 0, "read as \(String(describing: status))")
        for bytes in [Data(), Data([1]), Data([9, 0, 0, 0]), Data([1, 0, 0, 1]), Data([1, 0, 0, 0, 0])] {
            try await refused("does not know", "answer \(hex(bytes))") { _ = try RecoveryWire.answer(bytes) }
        }
        let paper = PaperRecovery()
        paper.os = "io-local 261230.1200"
        try await refused("not in the recovery", "io-local") { _ = try await recovery(paper).status() }
        try await refused("not in the recovery", "io-local") { try await recovery(paper).replaceOther(RecoveryImage(madeUpImage("recovery-b"))) }
        try expect(paper.sent == 0, "something was sent to io-local")
    }
    await test("recovery: only a whole program for a known place is sent") {
        let good = madeUpImage("recovery-a")
        try expect(try RecoveryImage(good).place == .recovery(.a) && RecoveryImage(madeUpImage("io-local")).place == .ioLocal, "the place")
        // A piece of something larger has other indices.
        try expect(try RecoveryImage((Data([1, 2, 3]) + good).dropFirst(3)).checksum == RecoveryImage(good).checksum, "a slice")
        for at in [4, 0x20, 0x24, 3000, good.count - 1] {
            try await refused("damaged", "a changed byte at \(at)") { _ = try RecoveryImage(flipped(good, at)) }
        }
        for size in [0, 3, 100, 4096, good.count - 4] { try await refused("not a whole", "\(size) bytes") { _ = try RecoveryImage(Data(good.prefix(size))) } }
        for at in [0, 0x64] { try await refused("place Lens knows", "another word at \(at)") { _ = try RecoveryImage(sealed(flipped(good, at))) } }
        var large = Data(count: 0x4_0004)
        large.replaceSubrange(0..<good.count, with: good)
        large.replaceSubrange(8..<12, with: InstallBytes.little(UInt32(large.count)))
        try await refused("too large", "a recovery larger than its place") { _ = try RecoveryImage(sealed(large)) }
    }
    await test("recovery: how far it is, first sending and then writing") {
        let paper = PaperRecovery()
        paper.running = .b
        let steps = RecoverySteps()
        try await recovery(paper).replaceOther(RecoveryImage(madeUpImage("recovery-a"))) { steps.add($0) }
        var sending: [Double] = [], writing: [Double] = [], turned = false
        for step in steps.all {
            switch step {
            case .sending(let part): sending.append(part); try expect(!turned, "sending after writing")
            case .writing(let part): writing.append(part); turned = true
            case .restarting: throw Wrong(what: "a restart nobody asked for")
            }
        }
        try expect(sending == sending.sorted() && sending.last == 1, "sending: \(sending)")
        try expect(writing == writing.sorted() && writing.last == 1 && writing.count > 2, "writing: \(writing)")
        let looks = paper.looks
        try await Task.sleep(for: .milliseconds(60))
        try expect(paper.looks == looks, "it still asks after the end")
        // The same one again: nothing to do.
        let sent = paper.sent
        try await recovery(paper).replaceOther(RecoveryImage(madeUpImage("recovery-a")))
        try expect(paper.sent == sent, "sent again")
    }
    await test("recovery: pieces that get lost are sent again") {
        let paper = PaperRecovery()
        paper.losing = 3
        let b = try RecoveryImage(madeUpImage("recovery-b"))
        try await recovery(paper).replaceOther(b)
        try expect(paper.losing == 0 && paper.there["B"] == b.checksum, "not all of it came")
        paper.losing = .max
        paper.there["B"] = 0
        // Every eleventh is lost for ever, and still it comes to an end.
        try await recovery(paper).replaceOther(b)
    }
    await test("recovery: reasons in words, and nothing sent that would be refused") {
        let a = try RecoveryImage(madeUpImage("recovery-a")), b = try RecoveryImage(madeUpImage("recovery-b")), ioLocal = try RecoveryImage(madeUpImage("io-local"))
        let paper = PaperRecovery()
        try await refused("can only write recovery B", "its own place") { try await recovery(paper).replaceOther(a) }
        try await refused("can only write recovery B", "an io-local as recovery") { try await recovery(paper).replaceOther(ioLocal) }
        try await refused("not an io-local", "a recovery as io-local") { try await recovery(paper).installIoLocal(b) }
        paper.battery = 49
        try await refused("charger", "a low battery") { try await recovery(paper).replaceOther(b) }
        try await refused("charger", "a low battery for stock") { try await recovery(paper).stockBack(by: .updater) }
        try expect(paper.sent == 0, "\(paper.sent) messages were sent")
        for (answer, words) in [(RecoveryWire.Answer.battery, "charger"), (.notApproved, "permission"), (.image, "whole"), (.broken, "goes on working"), (.full, "busy"), (.no, "did not do it")] {
            let refusing = PaperRecovery()
            refusing.instead = answer
            try await refused(words, "\(answer)") { try await recovery(refusing).replaceOther(b) }
        }
        let gone = PaperRecovery(), forgetful = PaperRecovery()
        gone.hangsUp = true
        try await refused("connection was lost", "a cut") { try await recovery(gone).replaceOther(b) }
        forgetful.notWritten = true
        try await refused("read back", "a copy that is not there") { try await recovery(forgetful).replaceOther(b) }
        for order in RecoveryWire.Order.allCases {
            for answer in RecoveryWire.Answer.allCases { try expect(RecoveryWire.words(answer, to: order).hasSuffix("."), "no words for \(answer) to \(order)") }
        }
    }
    await test("recovery: the other copy, io-local or stock is started only when told, and stock not without permission") {
        let steps = RecoverySteps(), good = PaperRecovery(), damaged = PaperRecovery()
        try await recovery(good).startOther { steps.add($0) }
        try expect(good.started == "B" && steps.all == [.restarting], "started \(good.started ?? "nothing")")
        damaged.there["B"] = 0
        try await refused("not whole", "a damaged copy") { try await recovery(damaged).startOther() }
        try await recovery(damaged).startIoLocal()
        try expect(damaged.started == "io-local", "io-local")
        for way in [Recovery.StockWay.updater, .recovery] {
            let ready = PaperRecovery(), empty = PaperRecovery()
            try await recovery(ready).stockBack(by: way)
            try expect(ready.started == "stock", "stock by \(way)")
            empty.package = false
            try await refused("sent again", "no package") { try await recovery(empty).stockBack(by: way) }
        }
        let paper = PaperRecovery()
        paper.approved = false
        try await refused("permission", "no permission") { try await recovery(paper).stockBack(by: .recovery) }
        paper.running = .b
        try await refused("recovery A", "copy B") { try await recovery(paper).stockBack(by: .recovery) }
        try expect(paper.started == nil, "it was started all the same")
    }
}
