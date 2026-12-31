import Foundation

/// The glasses' microphone as one unbroken stream, for translating while someone is still
/// talking. It keeps what has been said since the last pause, so the sentence so far can be
/// sent again and again as it grows, and nothing is lost between one sentence and the next.
///
/// The sound is what the glasses heard: `GlassesEars` gives it through `add` and `quiet`. The
/// phone's microphone is never used. Everything here is behind a lock and none of it belongs
/// to the main actor.
final class LiveMicrophone: @unchecked Sendable {
    struct Moment: Sendable {
        /// Someone has spoken since the last `take()`.
        var spoke = false
        /// Seconds held, and seconds since the last loud moment.
        var seconds = 0.0
        var quiet = 0.0
        /// How loud the last moment was, in decibels below full scale.
        var level: Float = -90
        /// When the last loud moment was, in milliseconds since 1970, where the glasses' clock says.
        var saidUntil: Int64?
        /// When the first loud moment began, likewise.
        var saidFrom: Int64?

        /// A pause ends a sentence. When people talk over each other there are no pauses, only
        /// dips, so after a few seconds the first short dip will do: pieces end between words,
        /// not in the middle of one, and none runs long.
        var endsSentence: Bool { quiet >= 0.6 || (seconds >= 4 && quiet >= 0.22) || seconds >= 10 }
    }

    static let rate = 16_000.0
    /// Someone is speaking when it is this much louder (decibels) than the room has been, and
    /// louder than the quietest a voice could be. A fixed level does not work: a voice across a
    /// table is far quieter than the wearer's own.
    static let aboveRoom: Float = 9
    static let faintest: Float = -62
    /// How loud the room is with nobody talking: drops at once to anything quieter, creeps up slowly.
    private var room: Float = 0

    private let lock = NSLock()
    private var samples: [Int16] = []
    /// Whether each sample was loud enough at the glasses to be the wearer's
    /// (`GlassesAudio.ownQuery`). As long as `samples`; empty while a voice sample is kept.
    private var own: [UInt8] = []
    /// The sentence last cut: how long its file is, and whose it was, as the desktop is told.
    private var cut: (bytes: Int, own: String)?
    private var spoke = false
    private var lastLoud = 0
    private var saidUntil: Int64?
    private var saidFrom: Int64?
    /// Off, everything heard is thrown away but the last moment.
    private var capturing = false
    /// Keeping everything, quiet stretches too: a voice sample, not a sentence.
    private var whole = false
    private var heard = false
    private var lastLevel: Float = -90

    /// The most a voice sample may run to, so one that is never collected does not grow for ever.
    static let longest = 60.0

    /// Start or stop keeping what is heard. Either way what was held is dropped. `whole` keeps
    /// the quiet before and between words as well, for a sample of someone's voice.
    func capture(_ on: Bool, whole: Bool = false) {
        lock.lock()
        defer { lock.unlock() }
        capturing = on
        self.whole = on && whole
        own.removeAll(keepingCapacity: true)
        samples.removeAll(keepingCapacity: true)
        spoke = false
        lastLoud = 0
        saidUntil = nil
        saidFrom = nil
    }

    /// Time in which nothing was recorded because nobody spoke (the glasses leave it out): it
    /// counts as quiet for finding where a sentence ends, and says nothing about how loud the room is.
    func quiet(_ count: Int) {
        guard count > 0 else { return }
        lock.lock()
        defer { lock.unlock() }
        keep([Int16](repeating: 0, count: count), speaking: false, own: nil)
    }

    /// A moment of sound, about 40 ms of it: the room's level is followed at that pace. `own`
    /// is whose each 20 ms of it was, where the glasses said (`GlassesAudio.mark`), and `until` when
    /// it ended by their clock, in milliseconds since 1970.
    func add(_ chunk: [Int16], own: [UInt8]? = nil, until: Int64? = nil) {
        var sum = 0.0
        for sample in chunk { sum += Double(sample) * Double(sample) }
        let level = Float(10 * log10(max(sum / Double(max(chunk.count, 1)), 1) / (32768.0 * 32768.0)))
        lock.lock()
        defer { lock.unlock() }
        if !heard {
            heard = true
            room = level
            Crumbs.mark("microphone: first audio arrived")
        }
        // About 25 pieces arrive a second, so the room's level rises half a decibel a second at most.
        room = level < room ? level : min(room + 0.02, level)
        let speaking = level > max(room + Self.aboveRoom, Self.faintest)
        lastLevel = level
        if speaking {
            saidUntil = until
            if saidFrom == nil { saidFrom = until.map { $0 - Int64(Double(chunk.count) * 1000 / Self.rate) } }
        }
        keep(chunk, speaking: speaking, own: own)
    }

    /// Whose the sentence in `audio` was, if it is the one `wav(clear: true)` last gave and
    /// the glasses said: what goes to the desktop with it. Asked once.
    func own(of audio: Data) -> String? {
        lock.lock()
        defer { lock.unlock() }
        guard let last = cut, last.bytes == audio.count else { return nil }
        cut = nil
        return last.own
    }

    /// Called with the lock held.
    private func keep(_ chunk: [Int16], speaking: Bool, own marks: [UInt8]?) {
        // Whose each sample is goes beside it, and is cut at the front as the samples are.
        if !whole {
            for at in 0..<chunk.count {
                let frame = at / GlassesAudio.frameSamples
                own.append(marks.map { frame < $0.count ? $0[frame] : GlassesAudio.ownNo } ?? GlassesAudio.ownUnknown)
            }
        }
        defer {
            if own.count > samples.count { own.removeFirst(own.count - samples.count) }
        }
        if whole {
            if samples.count < Int(Self.rate * Self.longest) { samples.append(contentsOf: chunk) }
            if speaking {
                spoke = true
                lastLoud = samples.count
            }
            return
        }
        samples.append(contentsOf: chunk)
        if !capturing {
            if samples.count > Int(Self.rate * 0.35) { samples.removeFirst(samples.count - Int(Self.rate * 0.35)) }
            return
        }
        if speaking {
            spoke = true
            lastLoud = samples.count
        } else if !spoke, samples.count > Int(Self.rate * 0.5) {
            // Nobody is talking: keep only the last moment, so the first word is not clipped.
            samples.removeFirst(samples.count - Int(Self.rate * 0.35))
        }
    }

    var moment: Moment {
        lock.lock()
        defer { lock.unlock() }
        return Moment(spoke: spoke, seconds: Double(samples.count) / Self.rate, quiet: Double(samples.count - lastLoud) / Self.rate, level: lastLevel, saidUntil: saidUntil, saidFrom: saidFrom)
    }

    /// What is held of the sentence being said, past the first `taken` samples.
    func held(after taken: Int) -> [Int16] {
        lock.lock()
        defer { lock.unlock() }
        return taken < samples.count ? Array(samples[max(0, taken)...]) : []
    }

    /// Whose it was so far, as `own(of:)` says of a whole sentence.
    var ownSoFar: String? {
        lock.lock()
        defer { lock.unlock() }
        return GlassesAudio.ownQuery(own)
    }

    /// What has been said so far, as a WAV file; `clear` starts the next sentence.
    func wav(clear: Bool) -> Data {
        lock.lock()
        let held = samples
        if clear {
            cut = GlassesAudio.ownQuery(own).map { (44 + held.count * 2, $0) }
            own.removeAll(keepingCapacity: true)
            samples.removeAll(keepingCapacity: true)
            spoke = false
            lastLoud = 0
            saidUntil = nil
            saidFrom = nil
        }
        lock.unlock()
        var file = Data(capacity: 44 + held.count * 2)
        func put32(_ value: Int) { withUnsafeBytes(of: UInt32(value).littleEndian) { file.append(contentsOf: $0) } }
        func put16(_ value: Int) { withUnsafeBytes(of: UInt16(value).littleEndian) { file.append(contentsOf: $0) } }
        file.append(contentsOf: Array("RIFF".utf8)); put32(36 + held.count * 2)
        file.append(contentsOf: Array("WAVEfmt ".utf8)); put32(16); put16(1); put16(1)
        put32(Int(Self.rate)); put32(Int(Self.rate) * 2); put16(2); put16(16)
        file.append(contentsOf: Array("data".utf8)); put32(held.count * 2)
        held.withUnsafeBufferPointer { file.append(UnsafeBufferPointer(start: UnsafeRawPointer($0.baseAddress)?.assumingMemoryBound(to: UInt8.self), count: held.count * 2)) }
        return file
    }
}
