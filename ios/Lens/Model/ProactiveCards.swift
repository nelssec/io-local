import Foundation
import Observation

/// Cards that come up by themselves: with the switch on, every sentence the glasses hear goes to
/// the desktop as it ends, and now and then one comes back with a card, an answer, a correction,
/// something to do or to remember, which is shown on the glasses at once.
///
/// `PhoneMicrophone` cuts the sentences; this sends them and shows what comes back. Sentences
/// are sent without waiting for the one before, a few at a time, and what comes back is shown in
/// the order it was said.
@MainActor
@Observable
final class ProactiveCards {
    static let shared = ProactiveCards()

    struct Card: Equatable, Sendable {
        let text: String
        let kind: GlassesWire.LiveKind
        let at: Date
    }

    private static let key = LensDefaults.listenAllDay.key

    /// "Listen all day". On as it comes (`LensDefaults`): it is what the glasses are for. Off
    /// until listening has been agreed to once; switch it on with `switchOn`.
    var on: Bool = ListeningConsent.listens() {
        didSet {
            guard on != oldValue else { return }
            UserDefaults.standard.set(on, forKey: Self.key)
            if !on {
                for sentence in waiting { outcomes[sentence.number] = .leftOut }
                waiting = []
                settle()
                keeper.forget()
                problem = nil
                stopAsking()
            }
            PhoneMicrophone.shared.cardsSwitched()
            // One switch: on keeps the day as well, off stops keeping it.
            if on {
                MeetingRecorder.shared.keepListening()
            } else if MeetingRecorder.shared.listeningID != nil {
                Task { await MeetingRecorder.shared.stop() }
            }
        }
    }

    /// Switch listening on, or, if it was never agreed to, ask that first. Returns whether it is on.
    @discardableResult
    func switchOn() -> Bool {
        guard ListeningConsent.agreed() else {
            ListeningAsk.shared.ask()
            return false
        }
        on = true
        return true
    }

    /// Take up the switch as it is stored, for when it could not be read as Lens started.
    func follow() {
        ListeningConsent.settle()
        if !on, ListeningConsent.listens() { on = true }
    }

    private static let namedKey = "namedVoicesOnly"

    /// Keep only what named voices say, for cards and for all-day listening: the desktop leaves
    /// out the television and strangers.
    var namedOnly: Bool = UserDefaults.standard.bool(forKey: ProactiveCards.namedKey) {
        didSet {
            guard namedOnly != oldValue else { return }
            UserDefaults.standard.set(namedOnly, forKey: Self.namedKey)
        }
    }

    private static let glassesKey = LensDefaults.onlyWithGlasses.key

    /// Keep nothing that is heard while the glasses are not connected, cards and all-day listening
    /// alike: the phone alone, with the glasses left behind, sends nothing to the desktop.
    /// On as it comes (`LensDefaults`).
    var withGlassesOnly: Bool = LensDefaults.onlyWithGlasses.value() {
        didSet {
            guard withGlassesOnly != oldValue else { return }
            UserDefaults.standard.set(withGlassesOnly, forKey: Self.glassesKey)
        }
    }

    /// Whether what is heard now may leave the phone: not before it was agreed to, not while the wearer has paused listening,
    /// with "Only with the glasses" not while they are away, and not without a relay to send it to.
    var mayKeep: Bool { ListeningConsent.agreed() && Brain.current != nil && !ListeningPause.shared.isPaused && (!withGlassesOnly || GlassesLink.shared.withWearer) }

    /// The wearer paused listening: sentences heard but not yet sent stay on the phone until the
    /// pause is over, and go to the day then.
    func pauseBegan() {
        for sentence in waiting {
            outcomes[sentence.number] = .leftOut
            if let id = sentence.kept { keeper.later(id) }
        }
        waiting = []
        settle()
        stopAsking()
    }

    /// The glasses were folded, or the link to them ended: there is nobody to show a card to. The relay goes on, and what
    /// it makes goes with the next sentence.
    func glassesGone() { asks.end() }

    /// Nothing more is waited for, and the relay makes nothing of the talk under way.
    private func stopAsking() {
        questions = []
        if let id = asks.end() { stopTurn(id) }
    }

    private func stopTurn(_ id: String) {
        guard let relay = Relay.current else { return }
        Task { try? await relay.stopTurn(id) }
    }

    /// The last card that came up, and when.
    private(set) var latest: Card?
    /// When a sentence was last heard and understood, card or no card.
    private(set) var lastHeard: Date?
    /// Why no cards are coming, when that is so.
    private(set) var problem: String?
    /// The microphone is gathering sentences now. Off while a prompt or a translation has it.
    private(set) var listening = false

    /// At most this many sentences are with the desktop at once, and this many more wait their
    /// turn. Beyond that the oldest waiting is left out: a card about it would come too late.
    private static let atOnce = 3
    private static let mayWait = 2

    private struct Sentence {
        let number: Int
        let audio: Data
        /// The all-day listening session it was said in, which the desktop then adds it to.
        let meeting: String?
        /// Where in it the wearer was speaking, by how loud it was at the glasses, if they said.
        var own: String?
        /// Its name on the phone's disk, where there is a relay to keep it for.
        var kept: String?
    }

    private enum Outcome {
        case reply(Relay.Proactive, meeting: String?)
        case failed(RelayError)
        case leftOut
    }

    private var count = 0
    private var waiting: [Sentence] = []
    private var sent = 0
    private var outcomes: [Int: Outcome] = [:]
    private var next = 1
    private var failures = 0

    /// What was said and has not reached the relay, on the phone's disk (`SentenceKeeper`).
    @ObservationIgnored private lazy var keeper = SentenceKeeper(
        shelf: SentenceShelf(folder: KeptFolder.base.appendingPathComponent("unsent-sentences", isDirectory: true)),
        send: { kept, sound in try await ProactiveCards.sendKept(kept, sound) },
        say: { ProactiveCards.shared.relay($0) })

    /// The numbers of spoken questions that have no answer yet.
    @ObservationIgnored private var questions: Set<String> = []
    /// The line the relay also sends for the last call, for a Lens that has no box for it.
    @ObservationIgnored private var instead: String?

    /// What a sentence left to be finished, fetched once it is there.
    @ObservationIgnored private lazy var asks = makeAsks()

    private func makeAsks() -> LaterAsks<Relay.Proactive> {
        LaterAsks(
            ask: { id in
                guard let brain = Brain.current else { throw RelayError.badURL }
                return try await brain.proactiveLater(id)
            },
            show: { [weak self] in self?.show($0) },
            came: { [weak self] id, reply in
                // Whatever has come, the box does not go on saying "Thinking...".
                guard self?.questions.remove(id) != nil, reply?.card ?? "" == "", reply?.pushes ?? [] == [] else { return }
                MeetingRecorder.shared.post("No answer came. Ask again.")
            },
            awake: { GlassesEars.shared.waitsForAnswer($0) },
            again: { ($0 as? RelayError)?.isTemporary == true },
            pause: { try? await Task.sleep(for: .seconds($0)) })
    }

    private init() {
        // Once this is made: what an earlier run of Lens could not send goes now.
        Task { @MainActor in _ = ProactiveCards.shared.keeper.count }
    }

    static let keeping = "The relay does not answer. Lens keeps what you say."
    static let full = "The relay does not answer and Lens has no more room. What is said now is not kept."

    /// One from the disk goes into the day it was said in, at its time: no card comes of it.
    private static func sendKept(_ kept: SentenceShelf.Kept, _ sound: Data) async throws -> SentenceKeeper.Outcome {
        guard shared.on, !ListeningPause.shared.isPaused, let relay = Relay.current, let day = MeetingRecorder.shared.listeningID else { return .notNow }
        _ = try await relay.uploadLate(sound, to: day, at: kept.at, known: kept.known, own: kept.own, clip: kept.id)
        return .taken
    }

    /// The relay went, or came back: said once, on the glasses and here.
    private func relay(_ now: SentenceKeeper.Said) {
        switch now {
        case .away: problem = Self.keeping
        case .full: problem = Self.full
        case .back: problem = nil
        }
        LinkJournal.note("cards: the relay \(now == .back ? "answers again" : now == .full ? "is away and there is no more room" : "does not answer; what is said is kept")")
        GlassesLink.shared.post(.relay(away: now != .back, kept: now != .full))
        if now != .back, let problem { GlassesLink.shared.post(.live(kind: .card, text: problem)) }
    }

    // MARK: From the microphone

    func microphone(listening: Bool, problem: String?) {
        if self.listening != listening { self.listening = listening }
        if let problem {
            self.problem = problem
        } else if listening, self.problem != nil, failures == 0, !keeper.away {
            self.problem = nil
        }
    }

    /// One finished sentence, as a WAV file.
    func sentence(_ audio: Data, own: String? = nil) {
        // One that began before a pause ended holds words said during it.
        guard on, mayKeep, !ListeningPause.shared.touchedSentence else { return }
        // A script being read aloud is not talk: no card, and not the day's text either.
        if VoiceFollow.shared.holdsBack { return }
        count += 1
        var sentence = Sentence(number: count, audio: audio, meeting: MeetingRecorder.shared.listeningID, own: own)
        if Relay.current != nil, !MeetingRecorder.shared.recordingMeeting {
            // On the disk before it goes anywhere: nothing said is lost to a relay that is away.
            // (A meeting being recorded keeps its own sound: `PieceShelf`.)
            let id = UUID().uuidString
            let kept = SentenceShelf.Kept(id: id, at: Date().addingTimeInterval(-PackedSound.seconds(audio)), known: namedOnly, own: own)
            sentence.kept = id
            guard keeper.keep(kept, PackedSound.packed(audio)) else {
                outcomes[count] = .leftOut
                return settle()
            }
        }
        waiting.append(sentence)
        while waiting.count > Self.mayWait {
            let late = waiting.removeFirst()
            outcomes[late.number] = .leftOut
            if let id = late.kept { keeper.later(id) }
            LinkJournal.note("cards: the desktop is behind, a sentence goes to the day later, without a card")
        }
        pump()
    }

    // MARK: To the desktop and back

    private func pump() {
        while sent < Self.atOnce, !waiting.isEmpty {
            let sentence = waiting.removeFirst()
            sent += 1
            Task {
                let outcome: Outcome
                do {
                    if let id = sentence.kept, let relay = Relay.current {
                        outcome = .reply(try await relay.proactive(sentence.audio, meeting: sentence.meeting, known: self.namedOnly, own: sentence.own, clip: id), meeting: sentence.meeting)
                        // Its words are in the day's transcript now, or there is no day to put them in.
                        self.keeper.answered(id)
                    } else {
                        guard let brain = Brain.current else { throw RelayError.badURL }
                        outcome = .reply(try await brain.proactive(sentence.audio, meeting: sentence.meeting, known: self.namedOnly, own: sentence.own), meeting: sentence.meeting)
                    }
                } catch where RelayCall.calledOff(error) {
                    outcome = .leftOut
                    if let id = sentence.kept { self.keeper.later(id) }
                } catch {
                    let failure = error as? RelayError ?? .unreachable
                    outcome = .failed(failure)
                    if let id = sentence.kept { RelayCall.hopeless(error) ? self.keeper.answered(id) : self.keeper.missed(id) }
                }
                self.sent -= 1
                if case .reply(let reply, _) = outcome, reply.call != nil, reply.ignored != true {
                    // The wearer called: that is not kept waiting for what was said before it.
                    self.outcomes[sentence.number] = .leftOut
                    self.failures = 0
                    self.show(reply)
                } else {
                    self.outcomes[sentence.number] = outcome
                }
                self.settle()
                self.pump()
            }
        }
        settle()
    }

    /// Takes what has come back, in the order it was said, as far as there are no gaps.
    private func settle() {
        while let outcome = outcomes.removeValue(forKey: next) {
            next += 1
            switch outcome {
            case .leftOut:
                break
            case .failed(let error):
                failures += 1
                // One sentence lost on the way is not worth a word; two running, or a refusal, is.
                if failures >= 2 || !error.isTemporary, !keeper.away { problem = error.localizedDescription }
            case .reply(let reply, _):
                failures = 0
                if !keeper.away { problem = nil }
                // Left out on purpose, not lost: nothing to show.
                if reply.ignored == true { continue }
                show(reply)
            }
        }
    }

    private func show(_ reply: Relay.Proactive) {
        guard on, reply.ignored != true else {
            if !on, let pending = reply.pending { stopTurn(pending) }
            return
        }
        if let heard = reply.heard, !heard.isEmpty {
            lastHeard = Date()
            // The first name only: the line on the glasses is narrow.
            let who = reply.speaker?.split(separator: " ").first.map(String.init) ?? ""
            GlassesLink.shared.post(.live(kind: .heard, text: who.isEmpty ? heard : "\(who): \(heard)"))
            if reply.kept == true { MeetingRecorder.shared.heardByCards(heard) }
        }
        if let text = reply.card, !text.isEmpty {
            let kind: GlassesWire.LiveKind = switch reply.kind {
            case "task": .task
            case "reminder": .reminder
            default: .card
            }
            latest = Card(text: text, kind: kind, at: Date())
            // The glasses put it up as a banner over whatever the wearer is looking at, so it is
            // not sent as a note as well. Not over a script that is being read aloud: of talk from
            // before it, a card can still come (`LaterAsks`), and then it is only shown here.
            if !VoiceFollow.shared.holdsBack { GlassesLink.shared.post(.live(kind: kind, text: text)) }
        }
        if let call = reply.call, !ListeningPause.shared.isPaused {
            // A box over whatever the wearer is looking at, waking the display. The answer takes its place.
            GlassesLink.shared.post(.live(kind: call.question.isEmpty ? .called : .asked, text: call.question.isEmpty ? "Listening..." : call.question))
        }
        // While listening all day, the desktop's other lines and reminders come this way too.
        // (one of them the call that the box already shows: it may come with a later reply)
        if let call = reply.call { instead = GlassesLink.shared.connected ? call.said : nil }
        let lines = (reply.pushes ?? []).filter { $0 != instead }
        for line in lines { MeetingRecorder.shared.post(line) }
        // An answer comes with whichever reply is the next.
        if reply.call == nil, !lines.isEmpty { questions = [] }
        for timer in reply.timers ?? [] { _ = Timers.shared.take(timer) }
        if let found = reply.reminders, !found.isEmpty {
            Task {
                for item in found { await RemindersBridge.shared.add(item) }
                await RemindersBridge.shared.sync()
            }
        }
        // A card for the talk under way, something being looked up, or written into Reminders: its result comes when it
        // is ready and does not hold up the sentences after it.
        if let pending = reply.pending {
            // The reply to something said just before a pause.
            if ListeningPause.shared.isPaused, Relay.current != nil { return stopTurn(pending) }
            let asked = reply.call?.question.isEmpty == false
            if asked { questions.insert(pending) }
            asks.left(pending, askIn: reply.askIn, said: reply.heard != nil, asked: asked)
        }
    }
}
