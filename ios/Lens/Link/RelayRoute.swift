import Foundation
import Network

/// Which of the relay's two addresses is called: the one at home while it answers, the other one elsewhere. Both are the
/// same relay with the same data. With one address there is nothing to choose, and nothing is asked but what was asked before.
///
/// The home address is tried when the phone's network has changed and when Lens comes to the front, once and shortly; never by
/// the clock. A change while Lens may ask nothing is remembered, and the next request to the relay waits for the try.
final class RelayRoute: @unchecked Sendable {
    enum Place: String, Sendable {
        case home, away
        var other: Place { self == .home ? .away : .home }
        var words: String { self == .home ? "at home" : "away" }
    }

    struct Standing: Sendable, Equatable {
        /// The address in use, or nil without any.
        var place: Place?
        /// The last request found no relay at any address.
        var silent = false
        /// When it last answered, since Lens started.
        var answered: Date?
    }

    /// How long the home address may take to answer.
    static let patience: TimeInterval = 1.5

    static let shared = RelayRoute()

    private let addresses: @Sendable () -> RelayAddress.Pair
    private let allowed: @Sendable () -> Bool
    /// Whether a relay answers at this address within this time.
    private let ask: @Sendable (URL, TimeInterval) async -> Bool
    private let now: @Sendable () -> Date

    private let lock = NSLock()
    private var pair = RelayAddress.Pair()
    private var place = Place.away
    private var silent = false
    private var answered: Date?
    /// Whether the home address was tried since the network last changed.
    private var tried = false
    private var trying: Task<Void, Never>?
    private var online = true
    /// Requests under way to the home address which may be sent again, and how each is broken off.
    private var under: [UUID: @Sendable () -> Void] = [:]
    private var monitor: NWPathMonitor?
    private var path: NWPath?

    init(addresses: @escaping @Sendable () -> RelayAddress.Pair = { RelayAddress.pair() },
         allowed: @escaping @Sendable () -> Bool = { !BrainMode.isPhone },
         ask: @escaping @Sendable (URL, TimeInterval) async -> Bool = { await RelayAddress.health($0, within: $1)?.ok == true },
         now: @escaping @Sendable () -> Date = { Date() }) {
        (self.addresses, self.allowed, self.ask, self.now) = (addresses, allowed, ask, now)
    }

    // MARK: When to choose

    /// Follows the phone's network from here on.
    func start() {
        let made: NWPathMonitor? = lock.withLock {
            guard monitor == nil else { return nil }
            monitor = NWPathMonitor()
            return monitor
        }
        made?.pathUpdateHandler = { [weak self] path in
            guard let self else { return }
            // iOS tells of the same network more than once, and first of the one there is.
            let (first, same) = self.lock.withLock {
                defer { self.path = path }
                return (self.path == nil, self.path == path)
            }
            if first ? path.status != .satisfied : !same { self.networkChanged(online: path.status == .satisfied) }
        }
        made?.start(queue: .global(qos: .utility))
    }

    func networkChanged(online: Bool = true) {
        lock.withLock { (self.online, tried) = (online, false) }
        choose()
    }

    /// Lens came to the front. A home address that has just answered is not asked again.
    func front() {
        lock.withLock {
            let fresh = place == .home && !silent && answered.map { now().timeIntervalSince($0) < 15 } == true
            if !fresh, trying == nil { tried = false }
        }
        choose()
    }

    /// Tries the home address, if that is due and there are two to choose from.
    @discardableResult
    private func choose() -> Task<Void, Never>? {
        guard allowed() else { return nil }
        let pair = addresses()
        return lock.withLock {
            take(pair)
            guard pair.home != nil, pair.away != nil, online else { return nil }
            if let trying { return trying }
            guard !tried else { return nil }
            let task = Task { await self.tryHome() }
            trying = task
            return task
        }
    }

    private func tryHome() async {
        while true {
            let home = lock.withLock {
                tried = true
                return pair.home
            }
            let there = if let home { await ask(home, Self.patience) } else { false }
            let left: [@Sendable () -> Void]? = lock.withLock {
                // The network or the address changed meanwhile: what was found out is about the one before.
                if !tried, online, pair.home != nil, pair.away != nil { return nil }
                trying = nil
                guard tried, home != nil, pair.home == home else { return [] }
                if there {
                    if place != .home { LinkJournal.note("the relay is called at its home address") }
                    (place, silent, answered) = (.home, false, now())
                    return []
                }
                return leaveHome()
            }
            guard let left else { continue }
            left.forEach { $0() }
            return
        }
    }

    /// With the lock held. Gives what breaks off the requests that would wait there in vain.
    private func leaveHome() -> [@Sendable () -> Void] {
        guard pair.away != nil else { return [] }
        if place == .home { LinkJournal.note("the relay is called at its other address") }
        place = .away
        defer { under = [:] }
        return Array(under.values)
    }

    /// With the lock held. New addresses begin anew.
    private func take(_ new: RelayAddress.Pair) {
        guard new != pair else { return }
        pair = new
        (place, silent, answered, tried) = (new.away == nil ? .home : .away, false, nil, false)
    }

    // MARK: What a request asks

    /// Which address a request is for: nil when it is for neither, and is none of ours.
    func place(of url: URL?) -> Place? {
        let pair = addresses()
        lock.withLock { take(pair) }
        guard let url else { return nil }
        if let away = pair.away, Self.same(url, away) { return .away }
        if let home = pair.home, Self.same(url, home) { return .home }
        return nil
    }

    /// The address to call now, once a try under way, or due, is over.
    func current() async -> Place {
        await choose()?.value
        return lock.withLock { place }
    }

    /// Where a request goes that got no answer at `failed`, or nil when there is nowhere else. `slow` is one whose time ran
    /// out, which a relay with much to do can cause as well: home is then left only if it does not answer the short try
    /// either, and from the other address home is not tried again for it unless that is due. To go home it is always tried
    /// first: from elsewhere it would be waited for in vain.
    func instead(of failed: Place, slow: Bool) async -> Place? {
        let both = lock.withLock {
            guard pair.home != nil, pair.away != nil else { return false }
            if failed == .home ? slow && place == .home : !slow, trying == nil { tried = false }
            return true
        }
        guard both else { return nil }
        if failed == .home, !slow {
            lock.withLock { leaveHome() }.forEach { $0() }
            return .away
        }
        let now = await current()
        return now == failed ? nil : now
    }

    func url(_ place: Place) -> URL? { lock.withLock { place == .home ? pair.home : pair.away } }

    /// The same request at the other address.
    func moved(_ request: URLRequest, to place: Place) -> URLRequest {
        guard let base = url(place), let url = request.url, !Self.same(url, base), var parts = URLComponents(url: url, resolvingAgainstBaseURL: false),
              let there = URLComponents(url: base, resolvingAgainstBaseURL: false) else { return request }
        (parts.scheme, parts.host, parts.port) = (there.scheme, there.host, there.port)
        var request = request
        request.url = parts.url ?? url
        return request
    }

    private static func same(_ one: URL, _ other: URL) -> Bool {
        func port(_ url: URL) -> Int { url.port ?? (url.scheme == "http" ? 80 : 443) }
        return one.scheme == other.scheme && one.host() == other.host() && port(one) == port(other)
    }

    /// A relay answered there.
    func answered(at place: Place) {
        lock.withLock { if url(of: place) != nil { (silent, answered) = (false, now()) } }
    }

    /// No relay answered, at any address. Not said of one that has answered since `start`, and was only slow.
    func nobody(since start: Date) { lock.withLock { if answered.map({ $0 < start }) ?? true { silent = true } } }

    var time: Date { now() }

    private func url(of place: Place) -> URL? { place == .home ? pair.home : pair.away }

    /// Has a request to the home address broken off when that is left.
    func watch(_ place: Place, _ leave: @escaping @Sendable () -> Void) -> UUID? {
        let id = UUID()
        let gone: Bool? = lock.withLock {
            guard place == .home, pair.away != nil else { return nil }
            // It was left since the request was sent there.
            guard self.place == .home else { return true }
            under[id] = leave
            return false
        }
        if gone == true { leave() }
        return gone == nil ? nil : id
    }

    /// Whether it was broken off.
    func done(_ id: UUID?) -> Bool {
        guard let id else { return false }
        return lock.withLock { under.removeValue(forKey: id) == nil }
    }

    // MARK: For Settings

    var standing: Standing {
        let pair = addresses()
        return lock.withLock {
            take(pair)
            return pair.home == nil && pair.away == nil ? Standing() : Standing(place: place, silent: silent, answered: answered)
        }
    }

    /// The page with the addresses was opened, or one was saved: finds out what answers now, home first.
    func look() async {
        front()
        guard allowed() else { return }
        let place = await current()
        if let answered = standing.answered, now().timeIntervalSince(answered) < 15, !standing.silent { return }
        guard let url = url(place) else { return }
        let start = now()
        if await ask(url, 10) { answered(at: place) } else if !Task.isCancelled { nobody(since: start) }
    }
}

extension RelayRoute.Standing {
    /// "Using: at home".
    var words: String {
        guard let place else { return "" }
        return silent ? "No relay answers" : "Using: \(place.words)"
    }
}
