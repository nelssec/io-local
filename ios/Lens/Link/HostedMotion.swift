import Foundation

/// What an app has asked to be told of the way the head moves. The glasses look out for this and nothing more,
/// and only while the app is on the display. A shake is never among it: that puts the display to sleep.
struct HostedMotion: Sendable, Equatable {
    struct Kinds: OptionSet, Sendable, Equatable {
        let rawValue: UInt8
        static let nod = Kinds(rawValue: 1), glance = Kinds(rawValue: 2)
        static let names: [(name: String, kind: Kinds)] = [("nod", .nod), ("glance", .glance)]
    }

    static let none = HostedMotion()
    /// Said to the app when the glasses do not answer to being asked.
    static let tooOld = "These glasses cannot tell apps how the head moves. Update the glasses in Lens."

    var kinds: Kinds = []
    /// Raw samples a second, one of `rates`; 0 for none.
    var rate: UInt8 = 0
    static let rates: [UInt8] = [10, 25, 50]

    /// Raw samples as they come: five at a time, evenly spaced.
    struct Samples: Sendable, Equatable {
        static let bytes = 72
        var rate: UInt8
        /// Milliseconds on the glasses' own clock, at the last of them. More between two of these than five samples take: some were left out.
        var time: UInt32
        /// For each the acceleration in g (right, ahead, up; at rest 1 up) and the turning in degrees a second about the same three.
        var values: [[Double]]

        /// `b`: a whole message, of the length above.
        init(_ b: [UInt8]) {
            rate = b[5]
            time = (0..<4).reduce(0) { $0 | UInt32(b[6 + $1]) << (8 * UInt32($1)) }
            values = (0..<5).map { sample in
                (0..<6).map { axis in
                    let at = 12 + sample * 12 + axis * 2
                    return Double(Int16(bitPattern: UInt16(b[at]) | UInt16(b[at + 1]) << 8)) / (axis < 3 ? 1000 : 10)
                }
            }
        }
    }
}
