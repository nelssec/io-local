import Foundation

/// A look at 64 KB of the glasses' main flash, from 0xD40000 on, where the recovery program is to keep its records one
/// day: which of its sixteen 4 KB places are empty. One question, answered by io-local's reading side (`backup.rs`, kind
/// 22), which has no way to write.
enum RecordArea {
    static let title = "Look at the record area"
    static let explained = "Reads 16 places in the glasses' memory and says which are empty. Nothing is written."
    static let first = 0xD4_0000, piece = 4096, count = 16
    /// All that is ever sent. The numbers are decimal: io-local reads no others.
    static let ask = GlassesBackup.Ask(k: 22, j: "{\"d\":0,\"o\":\(first),\"n\":\(count)}")

    struct Seen: Sendable, Equatable {
        /// In the order they lie.
        let empty: [Bool]

        var full: Int { empty.filter { !$0 }.count }

        /// One line for each place.
        var rows: [String] {
            empty.enumerated().map { String(format: "0x%06X", first + $0 * piece) + ($1 ? ": empty" : ": not empty") }
        }

        var meaning: String {
            switch full {
            case 0: "All 16 places are empty. The recovery could keep its records there."
            case 1: "1 of 16 places is not empty. Something is stored there, so the recovery must not use this area yet."
            default: "\(full) of 16 places are not empty. Something is stored there, so the recovery must not use this area yet."
            }
        }

        /// For the journal, in one line: 1 is an empty place.
        var line: String { "record area 0xD40000, 16 places of 4 KB, 1 is empty: " + empty.map { $0 ? "1" : "0" }.joined() + ". \(meaning)" }
    }

    /// Read an answer. `nil` unless it is about all of these places and came whole.
    static func seen(_ answer: GlassesBackup.Answer) -> Seen? {
        guard answer.kind == ask.k, let object = try? JSONSerialization.jsonObject(with: answer.json) as? [String: Any],
              object["ok"] as? Int == 1, object["d"] as? Int == 0, object["o"] as? Int == first, object["n"] as? Int == count,
              answer.data.count == count, answer.data.allSatisfy({ $0 <= 1 }),
              (object["c"] as? NSNumber)?.uint32Value == HostedZip.crc32([UInt8](answer.data)) else { return nil }
        return Seen(empty: answer.data.map { $0 == 1 })
    }

    static func look(_ session: GlassesSession, patience: Duration = .seconds(4)) async throws -> Seen {
        guard let answer = try await session.storage([ask], patience: patience).first(where: { $0.kind == ask.k }) else {
            throw RNLink.Failure("The glasses did not answer. Update io-local, then try again.")
        }
        guard let seen = seen(answer) else {
            throw RNLink.Failure("The glasses gave no answer that Lens can use. Their storage may be busy: try again in a minute.")
        }
        return seen
    }
}
