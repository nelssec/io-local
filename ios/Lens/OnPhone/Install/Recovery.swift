import Foundation

// The recovery program of the glasses (io-local/recovery): what Lens says to it and what it answers. No glasses have
// it yet, and nothing in the app uses this file. The bytes are held to those of the desktop's tests of the program
// itself by io-local/recovery/tools/lens_vectors.py.

/// The recovery program lies on the glasses twice. Each one writes the other, never itself.
enum RecoveryCopy: String, Sendable, Equatable, CaseIterable {
    case a = "A"
    case b = "B"

    var other: RecoveryCopy { self == .a ? .b : .a }
}

/// Why something was not done, in words for the wearer.
struct RecoveryRefusal: LocalizedError, Sendable, Equatable {
    let words: String
    init(_ words: String) { self.words = words }
    var errorDescription: String? { words }
}

/// The messages themselves. Sending images uses the same three as an update of io-local (kinds 10, 11 and 12).
enum RecoveryWire {
    enum Order: UInt8, Sendable, CaseIterable {
        case openStorage = 1
        /// The number is the block.
        case eraseBlock = 2
        /// The number is where in the page the bytes go.
        case pageBytes = 3
        /// The number is the page.
        case writePage = 4
        case checkPackage = 5
        case stockByUpdater = 6
        case stockByRecovery = 7
        case startIoLocal = 8
        /// The number is the checksum of the recovery image sent before.
        case replaceOther = 9
        case startOther = 10
    }

    enum Answer: UInt32, Sendable, CaseIterable {
        case no = 0
        case done = 1
        case full = 2
        case battery = 3
        case secondCore = 4
        case notApproved = 5
        case package = 6
        case image = 7
        case broken = 8
    }

    static func order(_ order: Order, number: UInt32 = 0, data: Data = Data()) -> Data {
        var out = Data([order.rawValue])
        out.append(InstallBytes.little(number))
        out.append(data)
        return out
    }

    static func answer(_ payload: Data) throws -> Answer {
        let bytes = [UInt8](payload)
        var number: UInt32 = 0
        for (at, byte) in bytes.prefix(4).enumerated() { number |= UInt32(byte) << UInt32(8 * at) }
        guard bytes.count == 4, let answer = Answer(rawValue: number) else {
            throw RecoveryRefusal("The glasses gave an answer this version of Lens does not know.")
        }
        return answer
    }

    static let status = RNLink.envelope(kind: 3, json: "{}")
    static let commit = RNLink.envelope(kind: 12, json: "{\"commit\":1}")

    static func begin(_ image: RecoveryImage) -> Data {
        RNLink.envelope(kind: 10, json: "{\"size\":\(image.data.count),\"crc32\":\(image.checksum),\"sha256\":\"\(InstallBytes.sha256(image.data))\"}")
    }

    static func piece(_ data: Data, at: Int, answered: Bool) -> Data {
        RNLink.envelope(kind: 11, json: answered ? "{\"o\":\(at),\"a\":1}" : "{\"o\":\(at)}", data: data)
    }

    /// What an answer other than "done" means for the wearer.
    static func words(_ answer: Answer, to order: Order) -> String {
        switch answer {
        case .done: "It is done."
        case .full: "The glasses are still busy with the last message. Try again in a moment."
        case .battery: "The glasses have to be on the charger and at least half full for this. Nothing was changed."
        case .secondCore: "A part of RayNeo's firmware is missing on the glasses, so RayNeo's firmware would not start. Nothing was changed."
        case .notApproved: "This recovery was built without the permission to write there. Nothing was changed."
        case .package: "RayNeo's firmware package on the glasses is missing or damaged. It has to be sent again first."
        case .image: "The recovery did not arrive whole, or it is not the one for this place. Nothing was changed. Try again."
        case .broken: "The glasses could not write it. The recovery that is running is not touched and goes on working. Try again."
        case .no:
            switch order {
            case .startIoLocal: "There is no whole io-local on the glasses to start. Send one first."
            case .startOther: "The other recovery on the glasses is not whole, so it is not started. Send it again first."
            case .stockByRecovery: "RayNeo's firmware can only be written back by recovery A."
            default: "The glasses did not do it. Nothing was changed."
            }
        }
    }
}

/// How the recovery is, as it says itself.
struct RecoveryStatus: Sendable, Equatable {
    var copy: RecoveryCopy
    /// RayNeo's firmware package is on the glasses, read back and found right.
    var package: Bool
    var restoring: Bool
    /// Of the emptier side, in percent.
    var battery: Int
    /// The checksums of the running copy and of the other one. 0: not whole.
    var checksum: UInt32
    var other: UInt32
    /// Of the other copy, while it is being written: parts done, and parts in all. 0 of 0 otherwise.
    var written: Int
    var toWrite: Int

    /// `nil`: whatever answered is not the recovery. io-local answers the same question.
    init?(_ envelope: RNLink.Envelope) {
        let json = envelope.json
        guard envelope.kind == 3, json["os"]?.string == "recovery", let copy = json["copy"]?.int, copy == 0 || copy == 1,
              let battery = json["bat"]?.int, let package = json["package"]?.int, let restoring = json["restoring"]?.int else { return nil }
        self.copy = copy == 0 ? .a : .b
        (self.package, self.restoring, self.battery) = (package == 1, restoring == 1, battery)
        checksum = json["crc"]?.int.flatMap { UInt32(exactly: $0) } ?? 0
        other = json["other"]?.int.flatMap { UInt32(exactly: $0) } ?? 0
        written = json["done"]?.int ?? 0
        toWrite = json["of"]?.int ?? 0
    }
}

/// A program for the glasses, looked at before it is sent. The glasses look again, and write nothing that is not right.
struct RecoveryImage: Sendable, Equatable {
    enum Place: Sendable, Equatable {
        case ioLocal
        case recovery(RecoveryCopy)
    }

    let data: Data
    let place: Place
    let checksum: UInt32

    init(_ data: Data) throws {
        let bytes = [UInt8](data)
        func word(_ at: Int) -> UInt32 { (0..<4).reduce(UInt32(0)) { $0 | UInt32(bytes[at + $1]) << UInt32(8 * $1) } }
        guard bytes.count >= 0x1000, bytes.count % 4 == 0, word(8) == UInt32(bytes.count) else {
            throw RecoveryRefusal("This file is not a whole program for the glasses.")
        }
        let most: Int
        switch (word(0), word(0x64)) {
        case (0x4F52_4E47, 0x10A9_C015): (place, most) = (.ioLocal, 0xB_E000)
        case (0x5956_4352, 0x10D0_0015): (place, most) = (.recovery(.a), 0x4_0000)
        case (0x5956_4352, 0x1019_2015): (place, most) = (.recovery(.b), 0x4_0000)
        default: throw RecoveryRefusal("This file is not a program for a place Lens knows on the glasses.")
        }
        // Over everything but the sum itself.
        let sum = bytes.withUnsafeBytes { all in
            InstallBytes.crc32(UnsafeRawBufferPointer(rebasing: all[0x24...]), from: InstallBytes.crc32(UnsafeRawBufferPointer(rebasing: all[..<0x20])))
        }
        guard bytes.count <= most, sum == word(0x20) else { throw RecoveryRefusal("This file is damaged, or too large for its place on the glasses.") }
        self.data = data
        checksum = sum
    }
}

enum RecoveryProgress: Sendable, Equatable {
    /// To the glasses. Nothing is written yet.
    case sending(Double)
    /// By the glasses, on their flash.
    case writing(Double)
    /// They have hung up to restart, as they should.
    case restarting
}

/// The way to glasses that run the recovery: the app's own link, or a stand-in in the tests.
@MainActor protocol RecoveryLink {
    /// A message on the diagnostics channel that is not answered.
    func post(_ payload: Data) async throws
    /// One that is, by the next message of the same kind.
    func ask(_ kind: Int, _ payload: Data) async throws -> RNLink.Envelope
    /// An order on the recovery's channel, and its answer, which can take minutes. `nil`: the glasses hung up without one.
    /// Other questions may be asked meanwhile.
    func order(_ payload: Data) async throws -> Data?
}

/// What Lens can ask of the recovery. Every job looks first at who is there.
@MainActor struct Recovery {
    /// The glasses ask for it too; asked here so that nothing is sent for minutes and then refused.
    static let enoughBattery = 50

    let link: any RecoveryLink
    /// Between two looks at how far the writing is.
    var betweenLooks = Duration.milliseconds(700)

    func status() async throws -> RecoveryStatus {
        guard let status = RecoveryStatus(try await link.ask(3, RecoveryWire.status)) else {
            throw RecoveryRefusal("The glasses are not in the recovery now.")
        }
        return status
    }

    /// Writes the other copy of the recovery. The one that runs stays as it is, so the glasses always have a whole one.
    /// The new one is not started by this: see `startOther`.
    func replaceOther(_ image: RecoveryImage, progress: @escaping @MainActor (RecoveryProgress) -> Void = { _ in }) async throws {
        let before = try await status()
        guard image.place == .recovery(before.copy.other) else {
            throw RecoveryRefusal("Recovery \(before.copy.rawValue) is running, and it can only write recovery \(before.copy.other.rawValue).")
        }
        if before.other == image.checksum { return }
        guard before.battery >= Self.enoughBattery else { throw RecoveryRefusal(RecoveryWire.words(.battery, to: .replaceOther)) }
        try await send(image, progress)
        let looking = Task { @MainActor in
            while !Task.isCancelled {
                try? await Task.sleep(for: betweenLooks)
                if !Task.isCancelled, let now = try? await status(), !Task.isCancelled, now.toWrite > 0 {
                    progress(.writing(min(1, Double(now.written) / Double(now.toWrite))))
                }
            }
        }
        defer { looking.cancel() }
        guard let said = try await link.order(RecoveryWire.order(.replaceOther, number: image.checksum)) else {
            throw RecoveryRefusal("The connection was lost while the glasses were writing. The recovery that was running is whole. Connect again and look.")
        }
        try Self.expect(said, .replaceOther)
        looking.cancel()
        guard try await status().other == image.checksum else {
            throw RecoveryRefusal("The glasses say it is done, but the new recovery does not read back right. Send it again.")
        }
        progress(.writing(1))
    }

    /// Gives the other copy the next start, once, and restarts. If it does not work, the start after that is as ever.
    func startOther(progress: @MainActor (RecoveryProgress) -> Void = { _ in }) async throws { try await restart(.startOther, progress) }

    /// Starts the io-local that is on the glasses, with all its tries.
    func startIoLocal(progress: @MainActor (RecoveryProgress) -> Void = { _ in }) async throws { try await restart(.startIoLocal, progress) }

    /// Sends an io-local, which the glasses check, write and start. Any io-local that was there is gone.
    func installIoLocal(_ image: RecoveryImage, progress: @escaping @MainActor (RecoveryProgress) -> Void = { _ in }) async throws {
        guard image.place == .ioLocal else { throw RecoveryRefusal("This file is not an io-local.") }
        _ = try await status()
        try await send(image, progress)
        guard try await link.ask(12, RecoveryWire.commit).json["ok"]?.int == 1 else {
            throw RecoveryRefusal("io-local did not arrive whole, so the glasses did not write it. Try again.")
        }
        progress(.restarting)
    }

    enum StockWay: Sendable, Equatable {
        /// The maker's own updater installs the package.
        case updater
        /// Recovery A writes it. Goes on by itself after a power cut.
        case recovery
    }

    /// Asks for RayNeo's firmware to be put back from the package on the glasses. The glasses read all of it first.
    /// They refuse unless the recovery was built with the owner's permission (`.recovery`).
    func stockBack(by way: StockWay, progress: @MainActor (RecoveryProgress) -> Void = { _ in }) async throws {
        let now = try await status()
        guard now.battery >= Self.enoughBattery else { throw RecoveryRefusal(RecoveryWire.words(.battery, to: .stockByUpdater)) }
        if way == .recovery, now.copy != .a { throw RecoveryRefusal(RecoveryWire.words(.no, to: .stockByRecovery)) }
        try await restart(way == .updater ? .stockByUpdater : .stockByRecovery, progress)
    }

    private static func expect(_ said: Data, _ order: RecoveryWire.Order) throws {
        let answer = try RecoveryWire.answer(said)
        guard answer == .done else { throw RecoveryRefusal(RecoveryWire.words(answer, to: order)) }
    }

    /// Orders that end in a restart have an answer only when they were refused.
    private func restart(_ order: RecoveryWire.Order, _ progress: @MainActor (RecoveryProgress) -> Void) async throws {
        if let said = try await link.order(RecoveryWire.order(order)) {
            let answer = try RecoveryWire.answer(said)
            throw RecoveryRefusal(RecoveryWire.words(answer, to: order))
        }
        progress(.restarting)
    }

    /// Into the memory of the glasses, as `GlassesSession.install` does it: several pieces for one answer, which says
    /// what they want next.
    private func send(_ image: RecoveryImage, _ progress: @MainActor (RecoveryProgress) -> Void) async throws {
        let begun = try await link.ask(10, RecoveryWire.begin(image))
        guard begun.json["ok"]?.int == 1 else {
            throw RecoveryRefusal(begun.json["err"]?.string == "busy" ? "The glasses are still writing the last one. Try again in a moment." : "The glasses do not take a file of this size.")
        }
        let count = image.data.count
        let size = min(max(begun.json["chunk"]?.int ?? 200, 32), 200)
        let window = min(max(begun.json["win"]?.int ?? 8, 1), 16)
        var at = 0, unanswered = 0, setbacks = 0
        while at < count {
            let end = min(at + size, count)
            let start = image.data.startIndex
            let piece = image.data.subdata(in: (start + at)..<(start + end))
            unanswered += 1
            if unanswered < window, end < count {
                try await link.post(RecoveryWire.piece(piece, at: at, answered: false))
                at = end
                continue
            }
            unanswered = 0
            let answer = try await link.ask(11, RecoveryWire.piece(piece, at: at, answered: true))
            guard let next = answer.json["next"]?.int, (0...count).contains(next) else {
                throw RecoveryRefusal("The glasses stopped taking the file.")
            }
            if next != end {
                setbacks += 1
                guard setbacks < 200 else { throw RecoveryRefusal("Pieces kept getting lost on the way. Bring the phone closer and try again.") }
            }
            at = next
            progress(.sending(Double(at) / Double(count)))
        }
    }
}
