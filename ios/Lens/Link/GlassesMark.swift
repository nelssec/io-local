import Foundation

/// A moment marked with two taps on the temple, as the glasses tell of it: `{"action":"mark", ..., "at":…, "age":…}`.
/// They keep it until they are sent the field `marked` with the same `at`, and then tell of the next one.
struct GlassesMark: Sendable, Equatable {
    /// Its name on the glasses: seconds since the start of 2020 on their clock, which shows local time.
    let at: Int
    /// How many seconds ago it was. Left out when they were off in between.
    var age: Int?

    /// Also for a to-do added on the glasses, which has its time in the same way.
    init?(_ action: GlassesWire.Action) {
        guard action.kind == .mark || action.kind == .todoAdd, let at = action.at, at >= 0 else { return nil }
        self.at = at
        age = action.age
    }

    /// Further back than this no time of theirs is believed.
    static let oldest = 30 * 86_400.0

    /// When it was made. Their clock and the age agree but for a second or two, and the clock then gives the same
    /// time however often it is told. Where they do not, as after a flight, the age is right.
    func made(received: Date, calendar: Calendar = .current) -> Date {
        let clock = Self.date(at, calendar)
        let counted = age.map { received.addingTimeInterval(-Double(max(0, $0))) }
        if let counted, received.timeIntervalSince(counted) <= Self.oldest {
            guard let clock, abs(clock.timeIntervalSince(counted)) <= 5 else { return counted }
            return min(clock, received)
        }
        guard let clock, clock <= received.addingTimeInterval(60), received.timeIntervalSince(clock) <= Self.oldest else { return received }
        return min(clock, received)
    }

    private static func date(_ seconds: Int, _ calendar: Calendar) -> Date? {
        guard let start = calendar.date(from: DateComponents(year: 2020, month: 1, day: 1)) else { return nil }
        let day = seconds / 86_400, rest = seconds % 86_400
        // By the calendar, not by counting: a day on which the clocks change is not 24 hours.
        var parts = calendar.dateComponents([.year, .month, .day], from: calendar.date(byAdding: .day, value: day, to: start) ?? start)
        (parts.hour, parts.minute, parts.second) = (rest / 3600, rest / 60 % 60, rest % 60)
        return calendar.date(from: parts)
    }
}
