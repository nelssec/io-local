import CryptoKit
import Foundation

/// The byte-level protocol the glasses speak over Bluetooth: frames, the sign-in handshake, and the
/// small messages inside. Nothing here touches Bluetooth, so it runs the same in tests on a Mac.
enum RNLink {
    enum Business: UInt8, Sendable {
        case ota = 0x09
        case system = 0x0F
        case pairing = 0x10
        /// Orders to the recovery program (`RecoveryWire`). io-local does not answer them.
        case recovery = 0xF0
        /// Apps' own messages; here only those about hosted apps (`HostedWire`).
        case nativeApp = 0xF1
        case appUpdate = 0xF2
        /// Read-only diagnostics: the glasses' boot record, log and sensors.
        case diagnostics = 0xF3
    }

    struct Failure: LocalizedError, Sendable, Equatable {
        let message: String
        init(_ message: String) { self.message = message }
        var errorDescription: String? { message }
    }

    struct Frame: Sendable, Equatable {
        let sequence: UInt16
        let business: UInt8
        let payload: Data
    }

    /// CRC-16/XMODEM, as the glasses compute it over everything between the length and the CRC.
    static func crc16(_ data: Data) -> UInt16 {
        var crc: UInt16 = 0
        for byte in data {
            crc ^= UInt16(byte) << 8
            for _ in 0..<8 {
                crc = crc & 0x8000 != 0 ? (crc << 1) ^ 0x1021 : crc << 1
            }
        }
        return crc
    }

    static func frame(sequence: UInt16, business: Business, payload: Data) -> Data {
        var body = Data([UInt8(sequence >> 8), UInt8(sequence & 0xFF), 0, business.rawValue])
        body.append(payload)
        var out = Data([0xAA, 0x55, UInt8(body.count >> 8), UInt8(body.count & 0xFF)])
        out.append(body)
        let crc = crc16(body)
        out.append(contentsOf: [UInt8(crc >> 8), UInt8(crc & 0xFF)])
        return out
    }

    /// Puts notification chunks back together into frames. Acknowledgement frames are dropped.
    struct FrameReader: Sendable {
        private var buffer = Data()

        mutating func feed(_ data: Data) throws -> [Frame] {
            buffer.append(data)
            var frames: [Frame] = []
            while buffer.count >= 4 {
                let bytes = [UInt8](buffer.prefix(4))
                let data = bytes[0] == 0xAA && bytes[1] == 0x55
                let ack = bytes[0] == 0x55 && bytes[1] == 0xAA
                guard data || ack else {
                    // Lost our place: skip to the next thing that looks like the start of a frame.
                    let rest = [UInt8](buffer)
                    if let next = (1..<max(1, rest.count - 1)).first(where: { rest[$0] == 0xAA && rest[$0 + 1] == 0x55 }) {
                        buffer = Data(rest[next...])
                        continue
                    }
                    buffer.removeAll()
                    break
                }
                let size = (Int(bytes[2]) << 8 | Int(bytes[3])) + 6
                guard size >= 10 else { throw Failure("The glasses sent a frame with a bad length.") }
                guard buffer.count >= size else { break }
                let raw = [UInt8](buffer.prefix(size))
                buffer = Data(buffer.dropFirst(size))
                let body = Data(raw[4..<(size - 2)])
                guard crc16(body) == UInt16(raw[size - 2]) << 8 | UInt16(raw[size - 1]) else {
                    throw Failure("The glasses sent a damaged frame.")
                }
                if ack { continue }
                frames.append(Frame(sequence: UInt16(raw[4]) << 8 | UInt16(raw[5]), business: raw[7], payload: Data(raw[8..<(size - 2)])))
            }
            return frames
        }
    }

    // MARK: Tag-length-value, used by the sign-in handshake

    static func tlv(_ tag: UInt8, _ value: Data) -> Data {
        var out = Data([tag, UInt8(value.count >> 8), UInt8(value.count & 0xFF)])
        out.append(value)
        return out
    }

    static func untlv(_ data: Data) throws -> [(tag: UInt8, value: Data)] {
        let bytes = [UInt8](data)
        var fields: [(UInt8, Data)] = []
        var at = 0
        while at < bytes.count {
            guard bytes.count - at >= 3 else { throw Failure("The glasses sent a cut-off sign-in message.") }
            let size = Int(bytes[at + 1]) << 8 | Int(bytes[at + 2])
            guard size <= bytes.count - at - 3 else { throw Failure("The glasses sent a cut-off sign-in message.") }
            fields.append((bytes[at], Data(bytes[(at + 3)..<(at + 3 + size)])))
            at += 3 + size
        }
        return fields
    }

    /// The fields inside the single outer field `tag`.
    static func container(_ payload: Data, tag: UInt8) throws -> [UInt8: Data] {
        let outer = try untlv(payload)
        guard outer.count == 1, outer[0].tag == tag else { throw Failure("The glasses sent an unexpected sign-in message.") }
        var fields: [UInt8: Data] = [:]
        for (tag, value) in try untlv(outer[0].value) {
            guard fields.updateValue(value, forKey: tag) == nil else { throw Failure("The glasses sent a sign-in field twice.") }
        }
        return fields
    }

    private static let salt = Data([0x07, 0x12, 0xC8, 0xAD, 0x27, 0x74, 0x41, 0x95, 0xDE, 0x5F, 0xA1, 0xEA, 0x6D, 0x02, 0x5F, 0xB8])

    /// What each side sends to show it knows the handshake: SHA-256 of the other's random bytes, both
    /// addresses and a fixed salt. The salt is public, so this identifies the glasses; it is not a secret.
    static func proof(random: Data, phone: Data, glasses: Data) -> Data {
        Data(SHA256.hash(data: random + phone + glasses + salt))
    }

    static func hello(phone: Data, name: String) -> Data {
        let fields: [(UInt8, Data)] = [
            (16, Data([1])), (17, phone), (18, Data(name.utf8)), (19, Data([2])),
            (22, Data("iOS".utf8)), (23, Data("Phone".utf8)), (27, Data([1])),
        ]
        return tlv(17, fields.reduce(into: Data()) { $0.append(tlv($1.0, $1.1)) })
    }

    // MARK: Envelopes: a kind number, a little JSON and optional bytes

    struct Envelope: Sendable {
        let kind: Int
        let json: [String: JSONValue]
        let data: Data
    }

    enum JSONValue: Sendable, Equatable {
        case string(String), number(Double), bool(Bool), other

        var string: String? { if case .string(let value) = self { value } else { nil } }
        var int: Int? { if case .number(let value) = self, value == value.rounded(), abs(value) < 1e15 { Int(value) } else { nil } }
        var bool: Bool? { if case .bool(let value) = self { value } else { nil } }
    }

    static func varint(_ value: Int) -> Data {
        var value = value
        var out = Data()
        while value >= 128 {
            out.append(UInt8(value & 127) | 128)
            value >>= 7
        }
        out.append(UInt8(value))
        return out
    }

    static func envelope(kind: Int, json: String, data: Data = Data()) -> Data {
        var out = Data([0x08, 0x01, 0x10])
        out.append(varint(kind))
        let text = Data(json.utf8)
        out.append(0x1A)
        out.append(varint(text.count))
        out.append(text)
        if !data.isEmpty {
            out.append(0x22)
            out.append(varint(data.count))
            out.append(data)
        }
        return out
    }

    static func parseEnvelope(_ payload: Data) throws -> Envelope {
        let bytes = [UInt8](payload)
        var at = 0
        func readVarint() throws -> Int {
            var value = 0
            for shift in stride(from: 0, to: 35, by: 7) {
                guard at < bytes.count else { throw Failure("The glasses sent a cut-off message.") }
                let byte = bytes[at]
                at += 1
                value |= Int(byte & 127) << shift
                if byte < 128 { return value }
            }
            throw Failure("The glasses sent a message this app cannot read.")
        }
        var version: Int?, kind: Int?, json: Data?, data = Data()
        while at < bytes.count {
            let key = try readVarint()
            switch (key >> 3, key & 7) {
            case (1, 0): version = try readVarint()
            case (2, 0): kind = try readVarint()
            case (3, 2), (4, 2):
                let size = try readVarint()
                guard size <= bytes.count - at else { throw Failure("The glasses sent a cut-off message.") }
                let value = Data(bytes[at..<(at + size)])
                at += size
                if key >> 3 == 3 { json = value } else { data = value }
            default: throw Failure("The glasses sent a message this app cannot read.")
            }
        }
        // Stock firmware leaves the JSON out of a request that has nothing to say.
        guard version == 1, let kind,
              let object = json.map({ try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }) ?? [:] else {
            throw Failure("The glasses sent a message this app cannot read.")
        }
        let values = object.mapValues { value -> JSONValue in
            if let text = value as? String { return .string(text) }
            if let number = value as? NSNumber {
                return CFGetTypeID(number) == CFBooleanGetTypeID() ? .bool(number.boolValue) : .number(number.doubleValue)
            }
            return .other
        }
        return Envelope(kind: kind, json: values, data: data)
    }

    /// A JSON string literal, for the small hand-built messages the glasses parse.
    static func quoted(_ text: String) -> String {
        String(decoding: (try? JSONEncoder().encode(text)) ?? Data("\"\"".utf8), as: UTF8.self)
    }
}
