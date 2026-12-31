import Foundation
import Observation
import UIKit

/// Listening through the glasses' own microphone.
///
/// What the glasses hear is what Lens listens to: it is read a block at a time
/// (`GlassesAudio`), turned back into sound, and given to a `LiveMicrophone` that cuts it into
/// sentences. The cards, the day's transcript and "Hey Claude" all work from the glasses'
/// sound. The phone's microphone is never used for them: when the glasses stop answering (out
/// of reach, an older firmware, an update), nothing is listened to until they are back.
///
/// What the glasses recorded while the phone was not reading (it was away, or Lens was closed)
/// is older sound: it goes to the day's transcript with the time it was recorded, and to nothing
/// else. A card about something said forty minutes ago would only be noise.
@MainActor
@Observable
final class GlassesEars {
    static let shared = GlassesEars()

    /// What the glasses last said about their stream, while connected.
    private(set) var status: GlassesAudio.Status?

    /// The glasses' sound, cut into sentences: the only microphone `PhoneMicrophone` hands out.
    @ObservationIgnored let ears = LiveMicrophone()

    @ObservationIgnored private let store: GlassesAudio.Store
    @ObservationIgnored private var reader: Task<Void, Never>?
    @ObservationIgnored private var watch: Task<Void, Never>?
    /// Where the last live block ended, to tell how much quiet lies before the next.
    @ObservationIgnored private var last: (boot: UInt32, seq: UInt32, end: UInt32)?
    /// The live blocks go through this one decoder in order. (Opus, which glasses with an older
    /// build may still send, carries on from block to block.)
    @ObservationIgnored private var decoder = GlassesAudio.Decoder()
    /// The battery switches: the glasses' processor at half pace while their display is off, a
    /// deeper rest while folded, and deep sleep once folded for ten minutes. Each is on only
    /// until the glasses next restart: a restart is what one gone wrong looks like from here,
    /// so it ends them.
    nonisolated static let slowClockKey = LensDefaults.slowClock.key
    nonisolated static let deeperRestKey = LensDefaults.deeperRest.key
    nonisolated static let deepSleepKey = LensDefaults.deepSleep.key
    /// A test of ship mode was asked for in Maintenance and has not been sent yet.
    @ObservationIgnored private var shipTestWanted = false
    /// The start of the glasses the trials were switched on in (their `boot` number).
    nonisolated static let trialBootKey = "glassesPowerTrialBoot"
    /// Why the trials were last switched off by Lens, for Maintenance.
    private(set) var trialNote: String?
    @ObservationIgnored private var waitedOut = false
    @ObservationIgnored private var late: Task<Void, Never>?
    /// Fetches what the glasses kept on their own storage while the phone was away.
    @ObservationIgnored private var stored: Task<Void, Never>?
    @ObservationIgnored private var sendingLate = false
    @ObservationIgnored private var grace = UIBackgroundTaskIdentifier.invalid
    @ObservationIgnored private var graceEnd: Task<Void, Never>?
    @ObservationIgnored private var awake = AwakeRule()

    /// Counted for the phone's log, a line a minute.
    @ObservationIgnored private var tally = Tally()

    private struct Tally {
        var since = Date()
        var blocks = 0
        var samples = 0
        var squares = 0.0
        var peak = 0
        var sentences = 0
        /// Frames (20 ms) that came with a mark, and those marked loud enough to be the wearer's.
        var marked = 0
        var own = 0
        /// Frames the bone-conduction pickup spoke for, and those it marked the wearer's.
        var picked = 0
        var bone = 0
    }

    private init() {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        store = GlassesAudio.Store(folder: base.appendingPathComponent("glasses-audio", isDirectory: true))
        store.adopt()
        LensDefaults.clearRetired()
        if !store.waiting().isEmpty { sendLate(after: .seconds(5)) }
    }

    /// Whether the glasses should be capturing: listening is on and not paused, or something was
    /// asked for (a question, a translation, a voice sample, a meeting) that needs a microphone now.
    private var wanted: Bool {
        guard ListeningConsent.agreed() else { return false }
        // All day only with something to listen for it: capturing costs the glasses' battery.
        return (ProactiveCards.shared.on && !ListeningPause.shared.isPaused && Brain.current != nil) || PhoneMicrophone.shared.asked
            || MeetingRecorder.shared.recordingMeeting
    }

    // MARK: The link

    /// The glasses are connected and signed in: start reading what they hear.
    func connected(_ session: GlassesSession) {
        reader?.cancel()
        status = nil
        last = nil
        let store = store
        if BrainMode.isPhone { KeptRunner.shared.connected(store) }
        store.passLive()
        reader = Task { [weak self] in
            let listener = GlassesAudio.Listener(
                wanted: { await GlassesEars.shared.wanted },
                // Nothing is said of the trials before the glasses have said which start this is: after
                // a restart they were asked for once more, by the very first word to the glasses.
                slowClock: {
                    guard await GlassesEars.shared.status != nil else { return nil }
                    return UserDefaults.standard.bool(forKey: GlassesEars.slowClockKey)
                },
                folded: {
                    guard await GlassesEars.shared.status != nil else { return nil }
                    let defaults = UserDefaults.standard
                    return (
                        defaults.bool(forKey: GlassesEars.deeperRestKey),
                        defaults.bool(forKey: GlassesEars.deepSleepKey) ? LensDefaults.deepSleepMinutes : 0,
                        await GlassesEars.shared.takeShipTest()
                    )
                },
                status: { await GlassesEars.shared.told($0) },
                block: { await GlassesEars.shared.heard($0, live: $1, offset: $2) }
            )
            do {
                try await GlassesAudio.listen(session, store: store, to: listener)
            } catch is CancellationError {
                return
            } catch {
                guard !Task.isCancelled else { return }
                if (error as? RNLink.Failure) == GlassesAudio.unsupported {
                    LinkJournal.note("the glasses' firmware has no microphone stream; nothing is listened to")
                }
                self?.status = nil
            }
        }
        // What the glasses kept on their own storage (while the phone was away, or while Lens
        // was not reading) comes by another road than the live blocks: see `GlassesStorage`.
        stored?.cancel()
        stored = Task { [weak self] in
            try? await Task.sleep(for: .seconds(5))
            await GlassesStorage.keepFetching(
                going: { (try? GlassesLink.shared.storageSession()) === session },
                fetch: { owed in
                    // Without a relay it is turned into text here, and stays on the glasses until that is saved.
                    if BrainMode.isPhone {
                        await KeptRunner.shared.work(session, store)
                        return .init()
                    }
                    return try await GlassesStorage.drain(session, store: store, owed: owed)
                },
                note: { LinkJournal.note($0) },
                came: { count in
                    LinkJournal.note("fetched \(count) blocks the glasses kept on their storage")
                    await self?.sendLate()
                })
        }
        if watch == nil {
            watch = Task { [weak self] in
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(1))
                    await self?.everySecond()
                }
            }
        }
    }

    /// The link dropped. Nothing is listened to until the glasses are back.
    func disconnected() {
        reader?.cancel()
        reader = nil
        status = nil
    }

    private func told(_ now: GlassesAudio.Status) async {
        status = now
        trials(boot: now.boot)
    }

    /// Ask the glasses, with the next word to them, to test ship mode once.
    func askShipTest() {
        shipTestWanted = true
    }

    private func takeShipTest() -> Bool {
        defer { shipTestWanted = false }
        return shipTestWanted
    }

    /// The battery trials end when the glasses restart: they come back with all off, and are
    /// not switched on again until someone does it in Maintenance.
    private func trials(boot: UInt32) {
        let defaults = UserDefaults.standard
        guard defaults.bool(forKey: Self.slowClockKey)
            || defaults.bool(forKey: Self.deeperRestKey) || defaults.bool(forKey: Self.deepSleepKey)
        else {
            defaults.removeObject(forKey: Self.trialBootKey)
            return
        }
        guard let begun = defaults.object(forKey: Self.trialBootKey) as? Int else {
            defaults.set(Int(boot), forKey: Self.trialBootKey)
            trialNote = nil
            return
        }
        if begun != Int(boot) {
            defaults.set(false, forKey: Self.slowClockKey)
            defaults.set(false, forKey: Self.deeperRestKey)
            defaults.set(false, forKey: Self.deepSleepKey)
            defaults.removeObject(forKey: Self.trialBootKey)
            trialNote = "The glasses restarted, so these were switched off."
            LinkJournal.note("the glasses restarted: battery trials switched off")
        }
    }

    // MARK: Sound

    private func heard(_ block: GlassesAudio.Block, live: Bool, offset: Int64) async {
        stayAwake()
        guard live else {
            sendLate(after: .seconds(3))
            return
        }
        await feed(block, offset: offset)
        store.remove(block, live: true)
    }

    /// Gives a live block to the sentence cutter, with the quiet that lies before it. `offset` is the
    /// phone's time when the glasses' clock read 0.
    private func feed(_ block: GlassesAudio.Block, offset: Int64) async {
        let rate = GlassesAudio.rate
        tally.blocks += 1
        if let last, last.boot == block.boot, block.seq == last.seq + 1, !block.gap {
            // The glasses record nothing while nobody speaks: the next block says how long that was.
            let quiet = Int(Int32(bitPattern: block.t0 &- last.end))
            if quiet > 0 { silence(min(quiet, 2000) * rate / 1000) }
        } else {
            // Something is missing before this block, so whatever was being said ends here.
            silence(rate)
        }
        await settle()
        let stretches = decoder.decode(block)
        // Which 20 ms were loud enough at the glasses to be the wearer's own speech, where they said.
        let own = decoder.own
        // And by the bone-conduction pickup, while it is on (`WearerMark`).
        let bone = decoder.bone
        var sounds = 0
        if let own {
            tally.marked += own.reduce(0) { $0 + $1.count }
            tally.own += own.reduce(0) { $0 + $1.count(where: { $0 }) }
        }
        if let bone {
            tally.picked += bone.reduce(0) { $0 + $1.count }
            tally.bone += bone.reduce(0) { $0 + $1.count(where: { $0 }) }
        }
        for stretch in stretches {
            switch stretch {
            case .sound(let began, let samples):
                let picked = bone?[sounds]
                let marks = own?[sounds].enumerated().map { at, own in GlassesAudio.mark(own: own, bone: picked?[at]) }
                sounds += 1
                // Two frames at a time: the pace the cutter follows the room's level at.
                var at = 0
                while at < samples.count {
                    let end = min(at + 2 * GlassesAudio.frameSamples, samples.count)
                    let frame = at / GlassesAudio.frameSamples
                    sound(Array(samples[at..<end]), own: marks.map { Array($0[min(frame, $0.count)..<min(frame + 2, $0.count)]) },
                          until: offset + Int64(began) + Int64(end * 1000 / rate))
                    at = end
                    await settle()
                }
            case .quiet(_, let frames):
                silence(min(frames * GlassesAudio.frameMs, 2000) * rate / 1000)
                await settle()
            }
        }
        last = (block.boot, block.seq, block.t0 &+ UInt32(GlassesAudio.span(block)))
    }

    /// Sound for the sentence finder, counted on the way.
    private func sound(_ chunk: [Int16], own: [UInt8]? = nil, until: Int64? = nil) {
        ears.add(chunk, own: own, until: until)
        MeetingRecorder.shared.sound(chunk, own: own)
        SpeechTrial.shared.feed(chunk)
        VoiceFollow.shared.feed(chunk)
        tally.samples += chunk.count
        for value in chunk {
            tally.squares += Double(value) * Double(value)
            tally.peak = max(tally.peak, abs(Int(value)))
        }
    }

    /// Time the glasses recorded nothing in, as the sentence finder is told of it.
    private func silence(_ count: Int) {
        ears.quiet(count)
        MeetingRecorder.shared.quiet(count)
        SpeechTrial.shared.quiet(count)
        VoiceFollow.shared.quiet(count)
    }

    /// How many were, since Lens was started.
    @ObservationIgnored private(set) var sentencesCut = 0

    /// A sentence was cut from the glasses' sound and sent on.
    func sentenceCut() {
        tally.sentences += 1
        sentencesCut += 1
    }

    // MARK: The phone's log

    private func everySecond() async {
        guard Date().timeIntervalSince(tally.since) >= 60 else { return }
        let last = tally
        tally = Tally()
        let seconds = Double(last.samples) / Double(GlassesAudio.rate)
        let level = { (power: Double) in power > 0 ? String(format: "%.0f dB", 10 * log10(power / (32768.0 * 32768.0))) : "nothing" }
        let pickup = last.picked > 0 ? ", \(last.bone) of \(last.picked) by the pickup" : ""
        LinkJournal.note("listening, the last minute: through the glasses, \(last.blocks) blocks read from the glasses, "
            + String(format: "%.1f s of sound, ", seconds) + "\(last.sentences) sentences cut, level mean \(level(last.samples > 0 ? last.squares / Double(last.samples) : 0)) "
            + "peak \(level(Double(last.peak) * Double(last.peak)))" + (last.marked > 0 ? ", \(last.own) of \(last.marked) frames marked loud enough to be the wearer's own speech (by loudness)\(pickup)" : "") + (status.map { $0.capturing ? "" : ", the glasses not capturing (\($0.why ?? "not asked"))" } ?? ", no word from the glasses"))
    }

    /// Sound can arrive faster than it was spoken. Whoever takes the sentences looks ten times
    /// a second, so when one has ended it is given a moment to be taken before more is added
    /// to it; once for each sentence, so a listener that does not take it holds nothing up.
    private func settle() async {
        var now = ears.moment
        guard now.spoke else {
            waitedOut = false
            return
        }
        guard now.endsSentence, !waitedOut else { return }
        for _ in 0..<16 {
            try? await Task.sleep(for: .milliseconds(25))
            now = ears.moment
            if !now.spoke { return }
        }
        waitedOut = true
    }

    // MARK: Older sound, for the day's transcript

    /// Lens goes to work without the relay (`BrainSwitch`), or with it again.
    func setAside(_ away: Bool) {
        store.setAside(away)
        if !away { sendLate(after: .seconds(5)) }
    }

    private func sendLate(after wait: Duration) {
        late?.cancel()
        late = Task { [weak self] in
            try? await Task.sleep(for: wait)
            guard !Task.isCancelled else { return }
            await self?.sendLate()
        }
    }

    /// Sends what is waiting, oldest first, a piece of up to a minute at a time. A piece goes
    /// from the phone's disk only when the desktop has answered for it.
    private func sendLate() async {
        // Without a relay `KeptRunner` turns it into text, while the glasses are connected.
        if BrainMode.isPhone { return }
        guard !sendingLate else { return }
        sendingLate = true
        defer { sendingLate = false }
        while !Task.isCancelled {
            let kept = store.waiting()
            guard let first = kept.first else { return }
            var blocks: [GlassesAudio.Block] = []
            for file in kept.prefix(400) where file.boot == first.boot {
                if let block = store.block(file) {
                    blocks.append(block)
                } else {
                    try? FileManager.default.removeItem(at: file.url)
                }
            }
            guard let piece = GlassesAudio.piece(from: blocks), piece.blocks > 0 else { continue }
            let used = blocks.prefix(piece.blocks)
            let seconds = Double(piece.samples.count) / Double(GlassesAudio.rate)
            // Without the glasses' clock set against the phone's there is no saying when it was.
            let began = (store.memory.offsets[GlassesAudio.Store.key(first.boot)] ?? GlassesStorage.offset(of: first.boot, in: store.folder))
                .map { Date(timeIntervalSince1970: Double($0 + Int64(piece.at)) / 1000) }
            var keep = seconds >= 0.4 && ProactiveCards.shared.on
            if let began {
                // Recorded during a pause the glasses never heard of, or too long ago to place.
                if ListeningPause.shared.covered(from: began, to: began.addingTimeInterval(seconds)) { keep = false }
                if began.timeIntervalSinceNow < -14 * 86_400 || began.timeIntervalSinceNow > 60 { keep = false }
            } else {
                keep = false
            }
            if keep, let began {
                guard let relay = Relay.current, let id = MeetingRecorder.shared.listeningID else {
                    return sendLate(after: .seconds(60))
                }
                stayAwake()
                do {
                    _ = try await relay.uploadLate(GlassesAudio.wav(piece.samples), to: id, at: began, known: ProactiveCards.shared.namedOnly,
                                                   own: GlassesAudio.ownQuery(piece.own))
                    LinkJournal.note(String(format: "sent %.0f s the glasses kept from earlier", seconds))
                } catch {
                    // Out of reach: it stays on the phone and is tried again. Refused: it is let go.
                    if (error as? RelayError)?.isTemporary != false { return sendLate(after: .seconds(60)) }
                }
            }
            for block in used { store.remove(block, live: false) }
        }
    }

    // MARK: In the background

    /// With the phone's microphone let go, Lens runs in the background only for the moments iOS
    /// gives it when the glasses send something. This asks for a little longer each time, so
    /// what was just read can be sent on.
    private func stayAwake() {
        awake.heard(at: Date())
        rest()
    }

    /// An answer is waited for, so many seconds at most (`LaterAsks`); nil: it has come, or is not waited for any more.
    func waitsForAnswer(_ seconds: Double?) {
        awake.waits(seconds, at: Date())
        rest()
    }

    private func rest() {
        graceEnd?.cancel()
        let left = awake.left(at: Date())
        guard left > 0 else { return letGo() }
        if grace == .invalid {
            grace = UIApplication.shared.beginBackgroundTask(withName: "Glasses audio") {
                Task { @MainActor in GlassesEars.shared.letGo() }
            }
        }
        graceEnd = Task { [weak self] in
            try? await Task.sleep(for: .seconds(left))
            if !Task.isCancelled { self?.letGo() }
        }
    }

    private func letGo() {
        guard grace != .invalid else { return }
        UIApplication.shared.endBackgroundTask(grace)
        grace = .invalid
    }
}
