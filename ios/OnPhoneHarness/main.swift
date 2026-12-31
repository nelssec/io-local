import Foundation

nonisolated(unsafe) var passed = 0
nonisolated(unsafe) var failed = 0

struct Wrong: Error { let what: String }

func log(_ text: String) { FileHandle.standardError.write(Data((text + "\n").utf8)) }

func expect(_ condition: Bool, _ what: @autoclosure () -> String) throws {
    if !condition { throw Wrong(what: what()) }
}

func same<T: Equatable>(_ got: T, _ wanted: T, _ what: String = "") throws {
    if got != wanted { throw Wrong(what: "\(what)\n     got    \(got)\n     wanted \(wanted)") }
}

@MainActor func test(_ name: String, _ body: @MainActor () async throws -> Void) async {
    do {
        try await body()
        passed += 1
        log("ok   \(name)")
    } catch {
        failed += 1
        log("FAIL \(name): \((error as? Wrong)?.what ?? "\(error)")")
    }
}

// Every line of the log of all the tests, looked through at the end for what must not be in it.
let journal = Journal()
OnPhoneLog.write(to: { journal.add($0) })

final class Journal: @unchecked Sendable {
    private let lock = NSLock()
    private var lines: [String] = []
    func add(_ line: String) { lock.withLock { lines.append(line) } }
    var text: String { lock.withLock { lines.joined(separator: "\n") } }
}

await wakeTests()
await chainTests()
await followTests()
await trialTests()
await aiTests()
await freeTests()
await setupTests()
await trialWordsTests()
await mindTests()
await keptTests()
await markedTests()
await dayTests()
await mediaTests()
await aheadTests()
await anyTongueTests()
await liveHearingTests()
await streetTests()
await backupTests()
await memoryTests()
await meetingTests()
await appleSpeechTests()

await test("no key and nothing said or answered is in the log of any of this") {
    try expect(!journal.text.isEmpty, "nothing was logged at all")
    for private_ in ["sk-test", "ounces", "Paris", "marker", "plumber", "bins", "the map", "crane", "invoice"] { try expect(!journal.text.contains(private_), "\(private_) is in the log") }
}

log("\(passed) passed" + (failed > 0 ? ", \(failed) FAILED" : ""))
exit(failed > 0 ? 1 : 0)
