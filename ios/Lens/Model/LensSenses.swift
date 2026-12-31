import CoreLocation
import Foundation

/// Where Lens gets what an app may be told of the wearer's surroundings (`HostedSense`): the position from the navigator's own
/// location manager, the heading from the glasses' compass, and words from the glasses' microphone the way Ask hears them.
@MainActor
enum LensSenses {
    static func sources(_ app: String) -> HostedSources {
        HostedSources(
            allowed: { HostedApps.shared.may(app, $0) },
            location: { tell in
                let id = UUID()
                Navigator.shared.watch(id) { got in
                    tell(got.map { place in
                        HostedFix(latitude: place.coordinate.latitude, longitude: place.coordinate.longitude, accuracy: place.horizontalAccuracy,
                                  speed: place.speed < 0 ? nil : place.speed, course: place.course < 0 ? nil : place.course, at: place.timestamp)
                    })
                }
                return { Navigator.shared.unwatch(id) }
            },
            heading: { tell in
                let work = Task { await face(tell) }
                return { work.cancel() }
            },
            listen: { try PhoneMicrophone.shared.hear(told: $0) }
        )
    }

    /// The compass of the glasses is asked once a second, which is how often they read it while their display is on. Not set up,
    /// it is the way the phone moves, as on the map.
    private static func face(_ tell: @escaping HostedSources.Tell<HostedHeading>) async {
        let id = UUID()
        var following = false, unanswered = 0
        while !Task.isCancelled {
            if CompassKeeper.shared.setUp {
                if following { Navigator.shared.unwatch(id) }
                following = false
                let state = try? await GlassesLink.shared.compassSend("{}")
                if Task.isCancelled { break }
                unanswered = state == nil ? unanswered + 1 : 0
                if unanswered == 3 {
                    // Each such wait holds up everything else that is asked of the glasses.
                    tell(.failure(HostedRefusal(words: "The glasses do not answer about their compass.")))
                    break
                }
                if let state, let heading = state.heading {
                    tell(.success(HostedHeading(degrees: Double(heading), calibrated: true, trueNorth: state.trueNorth)))
                } else {
                    tell(.failure(HostedRefusal(words: "The compass of the glasses gives no heading now.")))
                }
            } else if !following {
                following = true
                Navigator.shared.watch(id) { got in
                    switch got {
                    case .success(let place) where place.course >= 0 && place.speed > 1.5 && abs(place.timestamp.timeIntervalSinceNow) < 5:
                        tell(.success(HostedHeading(degrees: place.course, calibrated: false, trueNorth: true)))
                    case .success: tell(.failure(HostedRefusal(words: "Set up the compass in Lens. Without it there is a heading only while you move.")))
                    case .failure(let why): tell(.failure(why))
                    }
                }
            }
            try? await Task.sleep(for: .seconds(1))
        }
        if following { Navigator.shared.unwatch(id) }
    }
}
