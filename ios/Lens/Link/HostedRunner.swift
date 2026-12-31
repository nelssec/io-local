import Foundation

/// Stands between the glasses and the hosted apps: offers the list, starts the app the wearer
/// opens, sends its screens no faster than the glasses take them, and hands it the crown.
///
/// One app runs at a time. One that is left, or whose display goes dark, stands still and is
/// kept ten minutes, so that opening it again finds it as it was. All of it ends with the link.
actor HostedRunner {
    struct App: Sendable {
        var offer: HostedWire.Offer
        var package: HostedPackage
        var grants: HostedSandbox.Grants
    }

    enum State: Sendable, Equatable {
        case none
        case running(String)
        case waiting(String)
        /// The package, and why it stopped.
        case stopped(String, String)
    }

    private let session: GlassesSession
    private let note: @Sendable (String) -> Void
    private let changed: @Sendable (State) -> Void
    private let keep: Duration
    private let wires: HostedWires
    /// What an app that holds a secret, or may be told of `HostedSense`, prints, by package; kept out of the log.
    private let console: @Sendable (String, String) -> Void
    private var apps: [App] = []

    private var sandbox: HostedSandbox?
    private var running: HostedPackage?
    private var holdsSecret = false
    /// Counts sandboxes, so that words of one that is over are not taken for the next one's.
    private var life = 0
    /// The glasses' number for this opening; `nil` while the app is not on the display.
    private var opening: UInt8?
    /// The newest screen the app drew, and whether the glasses have been sent it.
    private var frame: Data?
    private var unsent = false
    /// Whether the last screen sent had the microphone's mark on it.
    private var marked = false
    /// Sent and not yet answered.
    private var inFlight: UInt16?
    private var rev: UInt16 = 0
    private var gap = 100
    private var notBefore = ContinuousClock.now
    private var turn: Task<Void, Never>?
    /// What the glasses were last asked to look out for in this opening, and the wait for their answer.
    private var motion = HostedMotion.none
    private var motionWait: Task<Void, Never>?
    private var expiry: Task<Void, Never>?

    init(session: GlassesSession, keep: Duration = .seconds(600), wires: HostedWires = .init(), note: @escaping @Sendable (String) -> Void,
         console: @escaping @Sendable (String, String) -> Void = { _, _ in }, changed: @escaping @Sendable (State) -> Void = { _ in }) {
        (self.session, self.keep, self.wires, self.note, self.console, self.changed) = (session, keep, wires, note, console, changed)
    }

    /// Take these as the apps on offer, and tell the glasses. An app that is no longer offered,
    /// or may now do something else, is stopped.
    func offer(_ apps: [App]) async {
        let was = self.apps.first { $0.package.id == running?.id }
        self.apps = Array(apps.prefix(HostedWire.maxApps))
        if let running {
            let still = self.apps.first { $0.package.id == running.id }
            if still?.package != running || still?.grants.hosts != was?.grants.hosts || still?.grants.homes != was?.grants.homes
                || (still?.grants.calendar == nil) != (was?.grants.calendar == nil) || (still?.grants.notice == nil) != (was?.grants.notice == nil)
                || still?.grants.senses != was?.grants.senses {
                await stop(nil)
            } else if let new = still?.grants.settings, new != was?.grants.settings {
                holdsSecret = holdsSecret || new.holdsSecret
                sandbox?.settings(new)
            }
        }
        try? await session.postHosted([HostedWire.catalog(self.apps.map(\.offer))])
    }

    /// Runs until the link ends, and then stops the app.
    func run() async {
        for await reply in session.hosted { await handle(reply) }
        await stop(nil, tell: false)
    }

    private func handle(_ reply: HostedWire.Reply) async {
        switch reply {
        case .open(let id, let session): await open(id, session)
        case .turn(let session, let steps) where session == opening: sandbox?.turn(steps)
        case .press(let session) where session == opening: sandbox?.press()
        case .moved(let session, let kind) where session == opening: sandbox?.moved(kind)
        case .samples(let session, let samples) where session == opening: sandbox?.moved(samples)
        case .motion(let session, let now) where session == opening && now == motion:
            motionWait?.cancel()
        case .status(let session, let shown, let gap, let note) where session == opening:
            self.gap = min(max(gap, 50), 5000)
            switch note {
            case .fine where shown == inFlight:
                inFlight = nil
                notBefore = .now + .milliseconds(self.gap)
            case .fine: break
            case .resend:
                inFlight = nil
                unsent = frame != nil
            case .refused:
                inFlight = nil
                self.note("app \(running?.id ?? ""): the glasses refused a screen")
            case .asking:
                // Whatever was sent has not arrived; and an app with nothing new says it is there.
                if inFlight != nil { (inFlight, unsent) = (nil, true) }
                if !unsent, sandbox != nil { try? await self.session.postHosted([HostedWire.keepalive(session: session)]) }
            }
            await send()
        case .display(let on, let app):
            if !on || app != HostedWire.appID { leave() }
        default: break // for an opening that is over
        }
    }

    private func open(_ id: UInt16, _ session: UInt8) async {
        guard let app = apps.first(where: { $0.offer.id == id }) else {
            try? await self.session.postHosted([HostedWire.close(session: session)])
            return
        }
        expiry?.cancel()
        (opening, inFlight, rev, notBefore) = (session, nil, 0, .now)
        forgetMotion()
        if let running, running.id == app.package.id, let sandbox {
            changed(.running(running.id))
            unsent = frame != nil
            sandbox.resume()
            await askMotion()
            return await send()
        }
        await stop(nil, tell: false)
        opening = session
        life += 1
        let mine = life
        note("app \(app.package.id) \(app.package.version): opened")
        changed(.running(app.package.id))
        running = app.package
        holdsSecret = app.grants.settings.holdsSecret || !app.grants.senses.isEmpty
        let (events, sink) = AsyncStream.makeStream(of: HostedSandbox.Event.self, bufferingPolicy: .bufferingNewest(64))
        let sandbox = HostedSandbox(app.package, grants: app.grants, wires: wires) { [note, console, id = app.package.id] event in
            // Straight to the log: a flood of screens must not push a line about a request out.
            switch event {
            case .log(let words): note(words)
            case .console(let words): console(id, words)
            default: sink.yield(event)
            }
        }
        self.sandbox = sandbox
        Task { [weak self] in
            for await event in events {
                await self?.said(event, life: mine)
                if case .ended = event { break }
            }
        }
        sandbox.start(onGlasses: true)
    }

    private func said(_ event: HostedSandbox.Event, life: Int) async {
        guard life == self.life else { return }
        // Looked at with whatever comes, so that no flood of screens can push the news of it out.
        if let sandbox, sandbox.isListening != marked, frame != nil { unsent = true }
        await askMotion()
        switch event {
        case .frame(let data):
            // The same screen again costs nothing.
            if data != frame { (frame, unsent) = (data, true) }
            await send()
        case .listening: await send()
        case .log, .console, .answer, .motion: break
        case .ended(let why): await stop(why)
        }
    }

    /// Glasses begin each opening looking out for nothing.
    private func forgetMotion() {
        motionWait?.cancel()
        motion = .none
    }

    /// Tell the glasses what to look out for, if that has changed. Ones that never answer cannot do it.
    private func askMotion() async {
        guard let opening, let sandbox, sandbox.motion != motion else { return }
        motion = sandbox.motion
        let (new, mine) = (motion, life)
        motionWait?.cancel()
        motionWait = new == .none ? nil : Task { [weak self] in
            try? await Task.sleep(for: .seconds(4))
            if !Task.isCancelled { await self?.noMotion(mine, opening) }
        }
        try? await session.postHosted([HostedWire.motion(new, session: opening)])
    }

    private func noMotion(_ mine: Int, _ session: UInt8) {
        if mine == life, session == opening { sandbox?.noMotion(HostedMotion.tooOld) }
    }

    /// Send the newest screen when the last has been shown and its time is up.
    private func send() async {
        guard let opening, let frame, unsent, inFlight == nil else { return }
        let wait = ContinuousClock.now.duration(to: notBefore)
        guard wait <= .zero else {
            if turn == nil {
                turn = Task { [weak self] in
                    try? await Task.sleep(for: wait)
                    await self?.turnCame()
                }
            }
            return
        }
        rev = rev == .max ? 1 : rev + 1
        (inFlight, unsent) = (rev, false)
        marked = sandbox?.isListening == true
        try? await session.postHosted(HostedWire.parts(marked ? HostedMark.over(frame) : frame, session: opening, rev: rev))
    }

    private func turnCame() async {
        turn = nil
        await send()
    }

    /// The app is off the display: it stands still, and is let go after a while.
    private func leave() {
        guard opening != nil else { return }
        opening = nil
        inFlight = nil
        forgetMotion()
        guard let sandbox, let running else { return }
        sandbox.pause()
        changed(.waiting(running.id))
        let (keep, mine) = (keep, life)
        expiry?.cancel()
        expiry = Task { [weak self] in
            try? await Task.sleep(for: keep)
            if !Task.isCancelled { await self?.expire(mine) }
        }
    }

    private func expire(_ mine: Int) async {
        if mine == life, opening == nil { await stop(nil) }
    }

    /// End the app. With `why`, the glasses show that before they close it themselves.
    private func stop(_ why: String?, tell: Bool = true) async {
        guard let running else { return }
        life += 1
        forgetMotion()
        sandbox?.stop()
        (sandbox, self.running, frame, unsent) = (nil, nil, nil, false)
        expiry?.cancel()
        // The words an app fails with are its own, and could be a secret it was handed.
        note("app \(running.id): \(holdsSecret && why?.hasPrefix(HostedSandbox.failed) == true ? "it failed; why is said only on the phone" : why ?? "closed")")
        changed(why.map { .stopped(running.id, $0) } ?? .none)
        guard tell, let opening else { return }
        if let why {
            var canvas = HostedCanvas()
            try? canvas.text(running.name, x: 270, y: 50, size: 22, align: .center, tone: .peak)
            for (row, line) in HostedText.wrap(why, size: 16, width: 420, lines: 4).enumerated() {
                try? canvas.text(line, x: 270, y: 90 + 22 * Double(row), size: 16, align: .center)
            }
            rev = rev == .max ? 1 : rev + 1
            try? await session.postHosted(HostedWire.parts(canvas.data, session: opening, rev: rev))
        } else {
            try? await session.postHosted([HostedWire.close(session: opening)])
        }
        self.opening = nil
    }
}
