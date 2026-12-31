import Foundation

/// What an app may be told of where the wearer is, which way they face, what is said near them and how they move their head.
/// Each is asked for in the manifest and has a switch of its own for each app, which starts off.
enum HostedSense: String, CaseIterable, Sendable {
    case location, heading, listen, motion

    /// Asked for in place of `iolocal.location`: the position to about a kilometre.
    static let coarse = "iolocal.location.coarse"
    static var permissions: Set<String> { Set(allCases.map(\.permission) + [coarse]) }

    var permission: String { "iolocal.\(rawValue)" }

    private var title: String {
        switch self {
        case .location: "Location"
        case .heading: "Heading"
        case .listen: "Listening"
        case .motion: "Movement"
        }
    }

    /// Said to an app that asks for it without the switch, for it to show.
    var off: String { "\(title) is off for this app. Switch it on in Lens." }
}

/// Why an app does not get something, in words it can show.
struct HostedRefusal: LocalizedError, Equatable {
    var words: String
    var errorDescription: String? { words }

    static let paused = HostedRefusal(words: "Listening is paused in Lens.")
    static let away = HostedRefusal(words: "The app is not on the display.")
}

struct HostedFix: Sendable, Equatable {
    var latitude: Double
    var longitude: Double
    /// Metres.
    var accuracy: Double
    /// Metres a second, and degrees right of true north; nil when the phone does not know.
    var speed: Double?
    var course: Double?
    var at: Date

    /// On a grid of about a kilometre. Without speed and course: added up, they would tell the way taken exactly.
    var coarse: HostedFix {
        let step = 0.01, latitude = (latitude / step).rounded() * step
        let wide = step / max(0.01, cos(latitude * .pi / 180))
        let longitude = min(180, max(-180, (longitude / wide).rounded() * wide))
        return HostedFix(latitude: latitude, longitude: longitude, accuracy: max(1000, accuracy), at: at)
    }
}

struct HostedHeading: Sendable, Equatable {
    /// Degrees right of north.
    var degrees: Double
    /// From the glasses' compass, which has been set up. If not, it is the way the phone moves.
    var calibrated: Bool
    var trueNorth: Bool
}

/// How a listening session goes on.
enum HostedHeard: Sendable, Equatable {
    /// What has been made out so far.
    case words(String)
    /// The microphone is given back; the last words are still being made out.
    case closed
    case done(String)
    case failed(String)
}

/// Where it all comes from: Lens itself (`LensSenses`), or a stand-in for the tests.
struct HostedSources: Sendable {
    typealias Stop = @MainActor @Sendable () -> Void
    typealias Tell<Value> = @MainActor @Sendable (Result<Value, HostedRefusal>) -> Void

    struct Ear: Sendable {
        /// That was it: make the words out.
        var finish: Stop
        /// Throw it away.
        var cancel: Stop
    }

    /// Whether the switch is on at this moment.
    var allowed: @MainActor @Sendable (HostedSense) -> Bool
    /// Each begins at once, and runs until what it returns is called.
    var location: @MainActor @Sendable (@escaping Tell<HostedFix>) -> Stop
    var heading: @MainActor @Sendable (@escaping Tell<HostedHeading>) -> Stop
    /// Throws a `HostedRefusal` or anything else with words when the microphone cannot be had.
    var listen: @MainActor @Sendable (_ told: @escaping @MainActor @Sendable (HostedHeard) -> Void) throws -> Ear
}

// MARK: In words, for the owner

extension HostedPackage {
    var senses: [HostedSense] { HostedSense.allCases.filter(wants) }

    func wants(_ sense: HostedSense) -> Bool {
        permissions.contains(sense.permission) || (sense == .location && permissions.contains(HostedSense.coarse))
    }

    /// Only the coarse position is asked for. One that asks for both gets, and is said to get, the exact one.
    var coarseLocation: Bool { wants(.location) && !permissions.contains(HostedSense.location.permission) }

    private func what(_ sense: HostedSense) -> String {
        switch sense {
        case .location: coarseLocation ? "your position to about 1 km" : "your exact position, speed and direction of travel"
        case .heading: "the way you face"
        case .listen: "what anybody near you says, as text, after you press"
        case .motion: "how you move your head"
        }
    }

    /// For when it is put in. `old` is the version it takes the place of.
    func asksWords(old: HostedPackage?) -> String {
        guard !senses.isEmpty else { return "" }
        let list = { (some: [String]) in some.joined(separator: "; ") }
        let all = senses.map(what), before = Set((old?.senses ?? []).compactMap { old?.what($0) })
        let new = old == nil ? [] : all.filter { !before.contains($0) }
        return " It asks for \(list(all)). This is off until you switch it on below."
            + (new.isEmpty ? "" : " New in this version: \(list(new)).")
    }

    func switchTitle(_ sense: HostedSense) -> String {
        switch sense {
        case .location: coarseLocation ? "Get my position to about 1 km" : "Get my exact position"
        case .heading: "Get the way I face"
        case .listen: "Get words said near me"
        case .motion: "Get my head movements"
        }
    }

    /// Under the switch: what the app gets, and where that can go.
    func switchWords(_ sense: HostedSense, _ allowed: HostedAllowed, _ settings: HostedSettings) -> String {
        let gets = switch sense {
        case .location where coarseLocation:
            "The app gets your position, rounded to about 1 km, while it is open on the glasses."
        case .location: "The app gets your exact position, speed and direction of travel while it is open on the glasses."
        case .heading: "The app gets the way you face while it is open on the glasses. Without a set-up compass it gets the way you move."
        case .listen:
            "After you press in the app, whatever anybody near you says goes to this app as text, for 30 seconds at most. The app never gets the sound. Lens does not save the text."
        case .motion: "The app is told when you nod or look up, and it can get the raw movement of your head up to 50 times a second, while it is open on the glasses. The raw movement uses more battery: about 1 to 2 percent an hour, which is an estimate and not measured. Walking can look like a nod. A shake of the head still turns the display off."
        }
        return "\(gets) The app can save it on this iPhone. \(reach(allowed, settings))"
    }

    private func reach(_ allowed: HostedAllowed, _ settings: HostedSettings) -> String {
        let places = hosts.map { $0 + (allowed.hosts.contains($0) ? "" : " (off now)") }
            + named(settings).map(\.origin).filter { allowed.home[$0] != nil }.sorted()
        return places.isEmpty ? "It has no address to send it to." : "It can send it to: \(places.joined(separator: ", "))."
    }
}

// MARK: The microphone's mark

/// Three small bars at the top right, as on the glasses' dashboard. Lens puts them on every screen of an app while its
/// microphone session is open; the app has no say in it.
enum HostedMark {
    static func draw(on canvas: inout HostedCanvas) throws {
        // An app may have left the drawing cut to a part of the screen.
        try canvas.clip(nil)
        for (at, tall) in [6.0, 12, 8].enumerated() {
            let x = 516 + 6 * Double(at)
            try canvas.line(x, 16 - tall / 2, x, 16 + tall / 2, width: 3, tone: .peak)
        }
    }

    /// A screen with the mark over it. An app that may listen is held to screens that leave room for it (`HostedSandbox.picture`).
    static func over(_ frame: Data) -> Data {
        var alone = HostedCanvas()
        try? draw(on: &alone)
        return frame + alone.data.dropFirst()
    }
}

// MARK: One app's

/// What one running app has asked to be told, and what it is given. Nothing runs that no app has asked for, and all of it
/// stops as the app leaves the display. Nothing of what passes here is written down or logged.
@MainActor
final class HostedSenser {
    struct Pace: Sendable {
        /// The least time between two of each.
        var location = 1.0, heading = 0.2
        /// A position older than this is not given.
        var fresh = 10.0
        /// How long `get()` waits for one.
        var patience = 15.0
        var listen = HostedSenser.longest
    }

    nonisolated static let longest = 30.0
    private static let nothing: HostedSources.Stop = {}

    /// Something for the app, as JSON.
    struct Message {
        /// What it holds, checked again as it is handed over; nil when it holds nothing of the wearer's.
        var sense: HostedSense?
        var text: String
        /// What the app gets if by then it may not have that.
        var instead: String?
        /// A newer one takes the place of one that still waits.
        var event = false
    }

    private struct Flow { var life: Int, stop: HostedSources.Stop? }

    private let package: HostedPackage
    private let on: Set<HostedSense>
    private let sources: HostedSources?
    private let pace: Pace
    private let give: (Message) -> Void
    private let microphone: (Bool) -> Void
    /// What the glasses are to look out for, each time that changes.
    private let motion: (HostedMotion) -> Void
    private var moves = HostedMotion.none, asked = HostedMotion.none

    private(set) var front: Bool
    private var over = false
    private var life = 0
    private var flows: [HostedSense: Flow] = [:]
    /// The events the app wants, also while it is off the display.
    private var wanted: Set<HostedSense> = []
    private var gets: [HostedSense: [Int]] = [:]
    private var newest: [HostedSense: (value: [String: Any], at: Double)] = [:]
    private var given: [HostedSense: Double] = [:]
    private var due: Set<HostedSense> = []
    /// The last trouble an app was told of, so that it is told once.
    private var trouble: [HostedSense: String] = [:]
    private var hearing: (life: Int, ear: HostedSources.Ear?, open: Bool, said: String)?

    init(_ package: HostedPackage, on: Set<HostedSense>, sources: HostedSources?, front: Bool, pace: Pace = Pace(),
         give: @escaping (Message) -> Void, motion: @escaping (HostedMotion) -> Void = { _ in }, microphone: @escaping (Bool) -> Void) {
        (self.package, self.on, self.sources, self.front, self.pace, self.give, self.motion, self.microphone) = (package, on, sources, front, pace, give, motion, microphone)
    }

    func may(_ sense: HostedSense) -> Bool {
        !over && package.wants(sense) && on.contains(sense) && sources?.allowed(sense) == true
    }

    // MARK: What the app asks

    /// `pressed`: the app is working on a press of the wearer's. Returns nothing, or "!" and why not.
    func ask(_ text: String, pressed: Bool) -> String {
        let words = text.split(separator: " ").map(String.init)
        guard words.count >= 2, let sense = HostedSense(rawValue: words[1]) else { return "!Lens has no such call." }
        if sense == .motion { return askMotion(words) }
        // To stop is always allowed.
        if words[0] == "off" {
            wanted.remove(sense)
            closeIfIdle(sense)
            return ""
        }
        if words[0] == "stop" {
            if sense == .listen, hearing?.open == true { hearing?.ear?.finish() }
            return ""
        }
        guard package.wants(sense) else { return "!The manifest of this app does not ask for \(sense.permission)." }
        guard may(sense) else { return "!" + sense.off }
        switch (words[0], sense) {
        case ("on", .location), ("on", .heading):
            wanted.insert(sense)
            trouble[sense] = nil
            if front { open(sense) }
            return ""
        case ("get", .location), ("get", .heading):
            guard front else { return "!" + HostedRefusal.away.words }
            guard words.count == 3, let id = Int(words[2]), gets[sense, default: []].count < 8 else { return "!Too many at once." }
            get(sense, id)
            return ""
        case ("start", .listen):
            guard front else { return "!" + HostedRefusal.away.words }
            guard pressed else { return "!Listening starts only from a press." }
            guard hearing == nil else { return "!It is listening already." }
            return listen()
        default: return "!Lens has no such call."
        }
    }

    // MARK: On the display, and off it

    /// Off the display. All of it stops now.
    func leave() {
        guard front else { return }
        front = false
        for sense in Array(flows.keys) { close(sense) }
        for (sense, ids) in gets { for id in ids { settle(sense, id, problem: HostedRefusal.away.words) } }
        gets = [:]
        endListening(HostedRefusal.away.words)
        watchHead()
    }

    func back() {
        guard !front, !over else { return }
        (front, trouble) = (true, [:])
        for sense in wanted {
            if may(sense) { open(sense) } else { failed(sense, sense.off) }
        }
        watchHead()
    }

    /// The app is over: nothing more comes.
    func end() {
        guard !over else { return }
        over = true
        for sense in Array(flows.keys) { close(sense) }
        (gets, wanted, moves) = ([:], [], .none)
        endListening(nil)
        watchHead()
    }

    // MARK: Movements of the head

    private func askMotion(_ words: [String]) -> String {
        let kind = words.count < 3 ? nil : HostedMotion.Kinds.names.first { $0.name == words[2] }?.kind, raw = words.count > 2 && words[2] == "samples"
        guard kind != nil || raw, ["on", "off"].contains(words[0]) else { return "!Lens has no such call." }
        if words[0] == "off" {
            if let kind { moves.kinds.remove(kind) } else { moves.rate = 0 }
        } else {
            guard package.wants(.motion) else { return "!The manifest of this app does not ask for \(HostedSense.motion.permission)." }
            guard may(.motion) else { return "!" + HostedSense.motion.off }
            if let kind {
                moves.kinds.insert(kind)
            } else {
                guard words.count == 4, let rate = UInt8(words[3]), HostedMotion.rates.contains(rate) else { return "!The raw movement can be had 10, 25 or 50 times a second." }
                moves.rate = rate
            }
        }
        watchHead()
        return ""
    }

    private func watchHead() {
        let new = front && may(.motion) ? moves : .none
        guard new != asked else { return }
        asked = new
        motion(new)
    }

    /// From the glasses.
    func moved(_ kind: HostedMotion.Kinds) {
        guard front, asked.kinds.contains(kind), let name = HostedMotion.Kinds.names.first(where: { $0.kind == kind })?.name else { return }
        guard may(.motion) else { return noMotion(HostedSense.motion.off) }
        give(Message(sense: .motion, text: json(["of": name, "value": [String: Any]()])))
    }

    /// Those of the rate before the last change are let go. One that waits for a busy app makes way for the next.
    func moved(_ samples: HostedMotion.Samples) {
        guard front, asked.rate != 0, samples.rate == asked.rate else { return }
        guard may(.motion) else { return noMotion(HostedSense.motion.off) }
        give(Message(sense: .motion, text: json(["of": "motion", "value": ["rate": Int(samples.rate), "time": Int(samples.time), "samples": samples.values]]), event: true))
    }

    /// There is nothing to be had, and why. Said once to everything that waits for it.
    func noMotion(_ why: String) {
        let told = moves
        moves = .none
        watchHead()
        for (name, kind) in HostedMotion.Kinds.names where told.kinds.contains(kind) { give(Message(text: json(["of": name, "value": ["problem": why]]))) }
        if told.rate != 0 { give(Message(text: json(["of": "motion", "value": ["problem": why]]))) }
    }

    // MARK: Position and heading

    private var now: Double { ProcessInfo.processInfo.systemUptime }

    private func get(_ sense: HostedSense, _ id: Int) {
        gets[sense, default: []].append(id)
        open(sense)
        if newest[sense] != nil { handOver(sense) }
        Task { [weak self, pace] in
            try? await Task.sleep(for: .seconds(pace.patience))
            guard let self, let at = gets[sense]?.firstIndex(of: id) else { return }
            gets[sense]?.remove(at: at)
            settle(sense, id, problem: sense == .location ? "There is no position yet." : "There is no heading yet.")
            closeIfIdle(sense)
        }
    }

    private func open(_ sense: HostedSense) {
        guard flows[sense] == nil, let sources else { return }
        life += 1
        let mine = life
        // Noted first: a source may have something at once.
        flows[sense] = Flow(life: mine, stop: nil)
        let stop: HostedSources.Stop = switch sense {
        case .location: sources.location { [weak self] in self?.located($0, mine) }
        case .heading: sources.heading { [weak self] in self?.faced($0, mine) }
        case .listen, .motion: Self.nothing
        }
        if flows[sense]?.life == mine { flows[sense]?.stop = stop } else { stop() }
    }

    private func close(_ sense: HostedSense) {
        let flow = flows.removeValue(forKey: sense)
        newest[sense] = nil
        flow?.stop?()
    }

    private func closeIfIdle(_ sense: HostedSense) {
        if !wanted.contains(sense), gets[sense, default: []].isEmpty { close(sense) }
    }

    private func located(_ got: Result<HostedFix, HostedRefusal>, _ mine: Int) {
        guard flows[.location]?.life == mine else { return }
        switch got {
        case .failure(let why): failed(.location, why.words)
        case .success(let exact):
            // iOS begins with where the phone was last, which can be long ago.
            guard abs(exact.at.timeIntervalSinceNow) <= pace.fresh, (-90...90).contains(exact.latitude), (-180...180).contains(exact.longitude), exact.accuracy.isFinite, exact.accuracy >= 0 else { return }
            let fix = package.coarseLocation ? exact.coarse : exact
            let known = { (value: Double?) -> Any in
                if let value, value.isFinite, value >= 0 { return value }
                return NSNull()
            }
            took(.location, ["latitude": fix.latitude, "longitude": fix.longitude, "accuracy": fix.accuracy, "speed": known(fix.speed), "course": known(fix.course),
                             "time": (fix.at.timeIntervalSince1970 * 1000).rounded(), "coarse": package.coarseLocation])
        }
    }

    private func faced(_ got: Result<HostedHeading, HostedRefusal>, _ mine: Int) {
        guard flows[.heading]?.life == mine else { return }
        switch got {
        case .failure(let why): failed(.heading, why.words)
        case .success(let heading):
            guard heading.degrees.isFinite else { return }
            let turned = heading.degrees.truncatingRemainder(dividingBy: 360)
            took(.heading, ["degrees": turned < 0 ? turned + 360 : turned, "calibrated": heading.calibrated, "trueNorth": heading.trueNorth])
        }
    }

    private func took(_ sense: HostedSense, _ value: [String: Any]) {
        newest[sense] = (value, now)
        handOver(sense)
    }

    private func least(_ sense: HostedSense) -> Double { sense == .location ? pace.location : pace.heading }

    /// Give the newest, or wait until the time since the last is up and give what is the newest then.
    private func handOver(_ sense: HostedSense) {
        guard may(sense) else { return failed(sense, sense.off) }
        guard front, let (value, at) = newest[sense] else { return }
        let wait = (given[sense] ?? -.infinity) + least(sense) - now
        guard wait <= 0 else {
            guard due.insert(sense).inserted else { return }
            Task { [weak self] in
                try? await Task.sleep(for: .seconds(wait))
                self?.due.remove(sense)
                self?.handOver(sense)
            }
            return
        }
        newest[sense] = nil
        guard now - at <= pace.fresh else { return }
        given[sense] = now
        trouble[sense] = nil
        if wanted.contains(sense) {
            give(Message(sense: sense, text: json(["of": sense.rawValue, "value": value]), event: true))
        }
        for id in gets.removeValue(forKey: sense) ?? [] {
            let instead = json(["of": sense.rawValue, "id": id, "problem": HostedRefusal.away.words])
            give(Message(sense: sense, text: json(["of": sense.rawValue, "id": id, "value": value]), instead: instead))
        }
        closeIfIdle(sense)
    }

    private func failed(_ sense: HostedSense, _ why: String) {
        newest[sense] = nil
        for id in gets.removeValue(forKey: sense) ?? [] { settle(sense, id, problem: why) }
        if wanted.contains(sense), trouble[sense] != why {
            trouble[sense] = why
            give(Message(text: json(["of": sense.rawValue, "value": ["problem": why]])))
        }
        closeIfIdle(sense)
        if !may(sense) { close(sense) }
    }

    private func settle(_ sense: HostedSense, _ id: Int, problem: String) {
        give(Message(text: json(["of": sense.rawValue, "id": id, "problem": problem])))
    }

    private func json(_ value: [String: Any]) -> String {
        (try? JSONSerialization.data(withJSONObject: value)).map { String(decoding: $0, as: UTF8.self) } ?? "{}"
    }

    // MARK: Listening

    private func listen() -> String {
        guard let sources else { return "!" + HostedSense.listen.off }
        life += 1
        let mine = life
        hearing = (mine, nil, true, "")
        do {
            let ear = try sources.listen { [weak self] in self?.heard($0, mine) }
            guard hearing?.life == mine else {
                ear.cancel()
                return ""
            }
            hearing?.ear = ear
        } catch {
            hearing = nil
            return "!" + ((error as? HostedRefusal)?.words ?? error.localizedDescription)
        }
        microphone(true)
        Task { [weak self, pace] in
            try? await Task.sleep(for: .seconds(pace.listen))
            guard let self, let now = hearing, now.life == mine, now.open else { return }
            now.ear?.finish()
            // Whatever the source does, the microphone is not left open.
            try? await Task.sleep(for: .seconds(1))
            if hearing?.life == mine, hearing?.open == true { endListening("The microphone did not stop in time.") }
        }
        return ""
    }

    private func heard(_ what: HostedHeard, _ mine: Int) {
        guard let now = hearing, now.life == mine else { return }
        guard may(.listen) else { return endListening(HostedSense.listen.off) }
        switch what {
        case .words(let words):
            guard now.open, !words.isEmpty, words != now.said else { return }
            hearing?.said = words
            said(words, final: false)
        case .closed: shut()
        case .done(let words):
            shut()
            hearing = nil
            said(words, final: true)
        case .failed(let why):
            shut()
            hearing = nil
            brokeOff(why)
        }
    }

    private func shut() {
        guard hearing?.open == true else { return }
        hearing?.open = false
        microphone(false)
    }

    /// Break off; what was said is thrown away. With `why` the app is told that it is over.
    private func endListening(_ why: String?) {
        guard let now = hearing else { return }
        shut()
        hearing = nil
        now.ear?.cancel()
        if let why { brokeOff(why) }
    }

    private func said(_ words: String, final: Bool) {
        give(Message(sense: .listen, text: json(["of": "listen", "value": ["text": String(words.prefix(4000)), "final": final]]),
                     instead: final ? broken(HostedRefusal.away.words) : nil, event: !final))
    }

    private func brokeOff(_ why: String) { give(Message(text: broken(why))) }
    private func broken(_ why: String) -> String { json(["of": "listen", "value": ["text": "", "final": true, "problem": why]]) }
}

// MARK: In the app

extension HostedSense {
    /// The calls, put into `HostedPrelude.source` where `iolocal` is made. They only pass on what is asked: `HostedSenser` judges it.
    static let prelude = #"""
  const sense = (...words) => { call('sense', words.join(' ')); };
  const senseAsks = new Map();
  let lastSenseAsk = 0;
  const senseGet = (of) => () => new Promise((resolve, reject) => {
    const id = ++lastSenseAsk;
    sense('get', of, id);
    senseAsks.set(id, { resolve, reject });
  });
  iolocal.location = Object.freeze({ get: senseGet('location') });
  iolocal.heading = Object.freeze({ get: senseGet('heading') });
  iolocal.listen = Object.freeze({ start() { sense('start', 'listen'); }, stop() { sense('stop', 'listen'); } });
  iolocal.motion = Object.freeze({ start(rate = 25) { sense('on', 'motion', 'samples', Number(rate)); }, stop() { sense('off', 'motion', 'samples'); } });
  const plainOn = iolocal.on;
  iolocal.on = (name, work) => {
    if (name === 'nod' || name === 'glance') sense(work ? 'on' : 'off', 'motion', name);
    else if (!['location', 'heading', 'listen', 'motion'].includes(name)) return plainOn(name, work);
    else if (name !== 'listen' && name !== 'motion') sense(work ? 'on' : 'off', name);
    handlers[name] = work;
  };
  const sensed = (text) => {
    const { of, id, value, problem } = parse(text);
    if (of === 'location' && value && value.time !== undefined) value.time = new Date(value.time);
    if (id === undefined) return tell(of, { problem: null, ...value });
    const ask = senseAsks.get(id);
    senseAsks.delete(id);
    if (ask) { if (problem === undefined) ask.resolve(value); else ask.reject(new Error(problem)); }
  };
"""#
}
