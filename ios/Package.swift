// swift-tools-version:6.0
// Builds the glasses link code from Lens as a Mac command-line tool, so it can be tested against the
// firmware's own responder without a phone or glasses. The app itself is built from project.yml.
import PackageDescription

let package = Package(
    name: "LensLink",
    platforms: [.macOS(.v14)],
    targets: [
        // libopus 1.5.2's CELT layer and the few calls into it (see Vendor/opus-celt/LICENSE-opus.txt).
        .target(
            name: "IoLocalCelt", path: "Vendor/opus-celt", exclude: ["LICENSE-opus.txt", "AUTHORS-opus.txt"],
            publicHeadersPath: "include",
            cSettings: [
                .define("HAVE_CONFIG_H"), .headerSearchPath("."), .headerSearchPath("opus/celt"),
                .headerSearchPath("opus/include"), .unsafeFlags(["-w"]),
            ]
        ),
        .executableTarget(name: "LinkHarness", dependencies: ["IoLocalCelt"], path: ".", exclude: ["Lens/Resources", "LensShare"],
                          // The first install is tried here whole, with the made-up stock file of the install tests.
                          sources: ["Lens/Link", "Lens/Model/LiveMicrophone.swift", "LinkHarness", "Lens/OnPhone/Install", "Lens/OnPhone/Day", "InstallHarness/MadeUp.swift", "InstallHarness/StandIn.swift"]),
    ]
)
