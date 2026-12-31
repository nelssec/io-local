import SwiftUI

/// The things done rarely and with care: updating the glasses, backing them up, and what they
/// keep and save; last, a first install and the tests still to be run.
struct MaintenanceView: View {
    @Environment(GlassesLink.self) private var link
    @AppStorage(GlassesEars.slowClockKey) private var slowClock = false
    @AppStorage(GlassesEars.deeperRestKey) private var deeperRest = false
    @AppStorage(GlassesEars.deepSleepKey) private var deepSleep = false
    @State private var offer: Relay.IoLocalUpdate?
    /// Set when the offer is not the relay's: the io-local in this Lens, or a newer release on GitHub.
    @State private var published: PublishedRelease?
    /// The newest release on GitHub, once GitHub was asked.
    @State private var online: PublishedRelease?
    @State private var sourceNote: String?
    @State private var lookingOnline = false
    @State private var update = Update.unknown
    @State private var backup = BackupRun.shared
    @State private var storageBusy = false
    @State private var storageNote: String?
    @State private var confirmForget = false
    @State private var keepsSound = false
    @State private var confirmStopKeeping = false
    @State private var confirmArea = false
    @State private var confirmStore = false
    /// Whether the glasses may save things on their storage; nil until they say.
    @State private var storageTaken: Bool?
    @State private var ears = GlassesEars.shared
    @State private var memory: ExtraMemory.State?
    @State private var memoryOff = ExtraMemory.OffTime.halfMinute
    @State private var memoryNote: String?
    @State private var memoryBusy = false
    @State private var held: HeldRecord.State?
    @State private var heldSeen: HeldRecord.Seen?
    @State private var heldNote: String?
    @State private var recordArea: RecordArea.Seen?
    @State private var recordAreaNote: String?
    @State private var recordAreaBusy = false
    @State private var ownVoice: WearerMark.State?
    @State private var ownVoiceNote: String?
    @State private var ownVoiceBusy = false
    @State private var micBlocks: MicBlocks.State?
    @State private var micBlocksNote: String?
    @State private var micBlocksBusy = false
    @State private var compass = CompassKeeper.shared
    @State private var confirmCompass = false
    @State private var settingUpCompass = false

    /// Where an update from this phone has got to.
    enum Update: Equatable {
        case unknown, checking, current, ready
        /// The glasses run something newer than what there is to offer.
        case ahead(String)
        case sending(Double)
        case restarting
        case done
        case failed(String)
    }

    var body: some View {
        Form {
            Section {
                if link.connected, let version = link.firmware {
                    LabeledContent("On the glasses", value: version)
                }
                if let offer {
                    LabeledContent(published == nil ? "On your relay" : published?.source == .lens ? "Available" : "Newest release", value: offer.version)
                }
                if let published { Text(published.source.words).font(.footnote).foregroundStyle(.secondary) }
                if let sourceNote { Text(sourceNote).font(.footnote).foregroundStyle(.secondary) }
                switch update {
                case .unknown, .checking:
                    HStack { ProgressView(); Text(Relay.current != nil ? "Asking your relay" : lookingOnline || !BundledFirmware().present ? "Looking for a release" : "Checking") }
                case .current:
                    Label("The glasses are up to date", systemImage: "checkmark.circle.fill").foregroundStyle(Theme.signal)
                case .ahead(let words):
                    Label(words, systemImage: "checkmark.circle.fill")
                case .ready:
                    Button {
                        send()
                    } label: {
                        Label("Update the glasses", systemImage: "arrow.down.circle.fill").font(.headline)
                    }
                    .disabled(!link.connected)
                case .sending(let part):
                    ProgressView(value: part) { Text("Sending, \(Int(part * 100))%") }
                case .restarting:
                    HStack { ProgressView(); Text("The glasses are writing it and will restart") }
                case .done:
                    Label("Updated", systemImage: "checkmark.circle.fill").foregroundStyle(Theme.signal)
                case .failed(let why):
                    ProblemBanner(text: why) { Task { await check() } }
                }
                if canLookOnline {
                    Button("Look for a newer release") { Task { await check(online: true) } }
                }
                if let online {
                    NavigationLink("Other versions") { PublishedVersionsView(newest: online) }
                }
            } header: {
                Text("Firmware")
            } footer: {
                switch update {
                case .ready where !link.connected:
                    Text("Connect the glasses to update them.")
                case .ready, .sending:
                    Text("Takes a minute or two. Keep Lens open and the glasses nearby. The glasses check every byte before writing anything, and the stock firmware beside it is not touched.")
                case .restarting:
                    Text("The display goes dark for up to a minute. Lens finds the glasses again by itself.")
                default:
                    if canLookOnline {
                        Text("This version of Lens brings its own io-local. \"Look for a newer release\" asks the project's page on GitHub, which then sees your internet address. Lens checks the signature of what it gets there.")
                    } else {
                        Text(Relay.current == nil ? "Lens gets io-local from the project's page on GitHub and checks its signature. No Roll Back is needed."
                            : "The build on your relay is sent straight to the glasses. No Roll Back is needed.")
                    }
                }
            }

            Section {
                switch backup.state {
                case .running(let progress):
                    ProgressView(value: progress.fraction) {
                        Text(progress.waiting ? "Waiting for the glasses and your relay" : progress.line)
                    } currentValueLabel: {
                        Text(["\(Int(progress.fraction * 100))%", BackupRun.remaining(progress.eta)].compactMap { $0 }.joined(separator: ", "))
                    }
                    Button("Stop", role: .cancel) { backup.stop() }
                case .idle where Relay.current == nil, .failed where Relay.current == nil:
                    if BrainMode.isPhone { NavigationLink("Backup on this phone") { LensBackupView() } }
                case .idle, .done, .failed:
                    Button {
                        backup.start(link: link)
                    } label: {
                        Label("Back up the glasses", systemImage: "externaldrive.badge.checkmark")
                    }
                    .disabled(!link.connected)
                    if case .done(let complete, _) = backup.state {
                        Label(complete ? "Backed up and checked" : "Finished, with gaps",
                              systemImage: complete ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                            .foregroundStyle(complete ? Theme.signal : .orange)
                    }
                    if case .failed(let why) = backup.state {
                        ProblemBanner(text: why)
                    }
                }
            } footer: {
                switch backup.state {
                case .running:
                    Text("Keep Lens open and the glasses nearby. If the link drops or you stop, what was copied is kept on your computer and it carries on from there.")
                case .done(let complete, _):
                    Text(complete
                        ? "The copy is on your computer, in glasses-relay/backup. It holds the glasses' pairing keys, so it stays there."
                        : "Something could not be read. On your computer, run relay/tools/verify-backup.mjs to see what.")
                case .idle where Relay.current == nil, .failed where Relay.current == nil:
                    Text(BrainMode.isPhone
                        ? "A full copy of the storage of the glasses needs your own relay. The backup on this phone can hold the part that only these glasses have. It is also in Settings, under This phone."
                        : "A copy of the storage of the glasses goes to your own relay. Type its address in Settings first.")
                default:
                    Text(link.connected
                        ? "Copies what only these glasses have to your computer (their Bluetooth address, calibration and keys in the first couple of minutes, then the boot code and the font) and checks the rest. It only reads: nothing on the glasses is changed. Half an hour to an hour in all; you can keep using the glasses."
                        : "Connect the glasses to back them up.")
                }
            }

            Section {
                Text(compass.statusWords)
                if compass.setUp {
                    Text(compass.walkWords).font(.footnote).foregroundStyle(Theme.dim)
                    if !compass.walk.done {
                        Button {
                            compass.checkingUntil == nil ? compass.checkWhileWalking() : compass.stopChecking()
                        } label: {
                            Label(compass.checkingUntil == nil ? "Check while I walk, for 15 minutes" : "Stop checking",
                                  systemImage: "figure.walk")
                        }
                        .disabled(!link.connected)
                    }
                }
                if let problem = compass.problem {
                    Text(problem).font(.footnote).foregroundStyle(.orange)
                }
                Button(role: .destructive) {
                    confirmCompass = true
                } label: {
                    Label(compass.setUp ? "Set up again" : "Set up", systemImage: "location.north.line")
                }
                .disabled(!link.connected)
                .confirmationDialog(
                    compass.setUp ? "Set up the compass again?" : "Set up the compass?", isPresented: $confirmCompass, titleVisibility: .visible
                ) {
                    Button(compass.setUp ? "Forget it and set up again" : "Set up", role: compass.setUp ? .destructive : nil) {
                        Task {
                            if compass.setUp { try? await compass.forget() }
                            settingUpCompass = true
                        }
                    }
                } message: {
                    Text(compass.setUp
                        ? "The glasses and Lens forget which way your head faces, the walks checked so far and the correction. The set-up takes about two minutes, with the phone's Compass app beside you."
                        : "About two minutes, with the phone's Compass app beside you.")
                }
            } header: {
                Text("Compass")
            } footer: {
                Text("The glasses save their compass set-up and keep it through a restart; Lens holds a copy and gives it back if they lose it. Lens tells them how far magnetic north is from true north here, and while you walk a route it checks their heading against the way you are going: sums of angles only, never where you are.")
            }
            .task(id: link.connected) { await compass.sync() }

            Section {
                if storageBusy {
                    HStack { ProgressView(); Text("Working on the glasses' storage") }
                }
                if storageTaken == false {
                    Button { confirmStore = true } label: {
                        Label("Save dashboards and settings on the glasses", systemImage: "square.and.arrow.down")
                    }
                    .disabled(storageBusy || !link.connected)
                }
                Toggle(isOn: Binding(
                    get: { keepsSound },
                    set: { on in
                        if !on { confirmStopKeeping = true } else if GlassesStorage.mayTakeArea() { keepSound(true) } else { confirmArea = true }
                    }
                )) {
                    Label("Keep sound on the glasses while the phone is away", systemImage: "waveform.badge.plus")
                }
                .disabled(storageBusy || !link.connected)
                Button(role: .destructive) {
                    confirmForget = true
                } label: {
                    Label("Forget what the glasses are holding", systemImage: "trash")
                }
                .disabled(storageBusy || !link.connected)
                if let storageNote {
                    Text(storageNote).font(.footnote).foregroundStyle(.secondary)
                }
            } footer: {
                Text("Lens asks once, when glasses that never did this first connect, and the glasses remember it. Sound heard while the phone is away is kept on the glasses' own storage, for hours, and fetched when the phone is back; their dashboards, settings and compass are saved there too, and that does not need sound to be kept. Off means sound heard away from the phone is lost after a few minutes. The storage was the stock firmware's: its saved data is erased the first time anything is saved there, after the glasses have tested one block.")
            }
            .alert(GlassesStorage.storeTitle, isPresented: $confirmStore) {
                Button("Yes") { takeStorage() }
                Button("Not now", role: .cancel) {}
            } message: {
                Text(GlassesStorage.storeWords)
            }
            .alert(AreaQuestion.title, isPresented: $confirmArea) {
                Button("Yes") {
                    GlassesStorage.answerArea(true)
                    keepSound(true)
                }
                Button("Not now", role: .cancel) {}
            } message: {
                Text(AreaQuestion.words)
            }
            .confirmationDialog("Erase the sound the glasses are holding? What the phone has not fetched is lost.", isPresented: $confirmForget, titleVisibility: .visible) {
                Button("Forget it", role: .destructive) { forgetStored() }
            }
            .confirmationDialog("Stop keeping sound on the glasses? Sound heard while the phone is away will then be lost after a few minutes, and what the glasses hold now and the phone has not fetched is erased. Lens will not switch this back on by itself.", isPresented: $confirmStopKeeping, titleVisibility: .visible) {
                Button("Stop and erase", role: .destructive) { keepSound(false) }
            }
            .task(id: link.connected) {
                guard link.connected else { return }
                if let keeps = try? await link.keepsSound() { keepsSound = keeps }
                storageTaken = try? await link.storageStanding().area
            }

            Section {
                Toggle("Slower processor while the display is off", isOn: $slowClock)
                Text("What can go wrong: listening may stutter or lose a little sound. The glasses notice and go back to full speed by themselves.")
                    .font(.footnote).foregroundStyle(Theme.dim)
                Toggle("Deeper rest while folded", isOn: $deeperRest)
                Text("Folded for twenty seconds, the radio sleeps between its events, the processor goes at half pace and the phone is asked to wait up to a second and a half for the glasses. What can go wrong: the link may drop while they are folded; opening them puts everything back.")
                    .font(.footnote).foregroundStyle(Theme.dim)
                Toggle("Deep sleep after \(LensDefaults.deepSleepMinutes) minutes folded", isOn: $deepSleep)
                Text("The glasses end the link and stop advertising, as the maker's firmware does, until they are opened or put on a charger; Lens finds them again a few seconds after. Nothing reaches them meanwhile.")
                    .font(.footnote).foregroundStyle(Theme.dim)
                if let power = ears.status?.power {
                    if slowClock {
                        Text(power & 4 != 0 ? "The glasses went back to full pace: half was too slow for what they were doing."
                            : power & 2 != 0 ? "At half pace now." : power & 1 != 0 ? "Allowed; at full pace now." : "Not taken up yet.")
                            .font(.footnote).foregroundStyle(Theme.dim)
                    }
                    if deeperRest || deepSleep {
                        Text(power & 256 != 0 ? "The glasses restarted while resting folded in one of these ways."
                            : power & 96 != 0 ? "Resting folded in these ways is allowed." : "Resting folded in these ways is not taken up yet.")
                            .font(.footnote).foregroundStyle(Theme.dim)
                    }
                } else if (slowClock || deeperRest || deepSleep) && link.connected {
                    Text("These glasses' firmware does not have these, or has not answered yet.")
                        .font(.footnote).foregroundStyle(Theme.dim)
                }
                if let note = ears.trialNote {
                    ProblemBanner(text: note)
                }
            } header: {
                Text("Battery")
            } footer: {
                Text("Ways to make the batteries last longer. All are off whenever the glasses start, and are taken up within ten seconds while Lens is listening. If the glasses restart, Lens switches all of them off here.")
            }

            Section {
                if let held {
                    if let heldSeen { Text(heldSeen.words) }
                    Text(held.words).foregroundStyle(held.standing == .differs ? .orange : .primary)
                    if let advice = held.advice {
                        Text(advice).font(.footnote).foregroundStyle(Theme.dim)
                    }
                } else {
                    Text(heldNote ?? (link.connected ? "Asking the glasses" : "Connect the glasses to see this.")).foregroundStyle(Theme.dim)
                }
            } header: {
                Text("Settings the batteries keep")
            } footer: {
                Text("Some chips in the glasses hold their settings, such as how the batteries charge, only while a battery feeds them. The glasses keep a copy and compare it at each start. This page only shows the result: it changes nothing.")
            }
            .task(id: link.connected) {
                (held, heldSeen, heldNote) = (nil, nil, nil)
                while link.connected, !Task.isCancelled {
                    do {
                        let now = try await link.heldRecord()
                        (held, heldSeen, heldNote) = (now, HeldRecord.seen(now), nil)
                    } catch is CancellationError {
                        return
                    } catch {
                        if held == nil { heldNote = error.localizedDescription }
                        return
                    }
                    // The glasses look a minute and a half after their start, and keep a first record after three.
                    guard held?.standing == .notYet else { return }
                    try? await Task.sleep(for: .seconds(20))
                }
            }

            Section {
                Toggle("Mark my own voice", isOn: Binding(get: { ownVoice?.on ?? false }, set: { markOwnVoice($0) }))
                    .disabled(ownVoiceBusy || !link.connected)
                Text((ownVoice ?? WearerMark.State(on: false, open: false, why: nil)).about)
                    .font(.footnote).foregroundStyle(ownVoice?.only == true && ownVoice?.on == true ? .orange : Theme.dim)
                if let words = ownVoiceNote ?? ownVoice?.words {
                    Text(words).font(.footnote).foregroundStyle(.orange)
                }
            } header: {
                Text("Your voice")
            } footer: {
                Text("A trial. The glasses keep this switch themselves. What the pickup hears never leaves them, only a mark beside the sound.")
            }
            .task(id: link.connected) {
                ownVoiceNote = nil
                if !ownVoiceBusy { ownVoice = link.connected ? try? await link.wearerMark() : nil }
                // A measurement ends by itself in the glasses: shown when it has.
                while link.connected, !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(10))
                    guard !Task.isCancelled, !ownVoiceBusy, ownVoice?.only == true, ownVoice?.on == true else { continue }
                    if let now = try? await link.wearerMark(), !ownVoiceBusy { ownVoice = now }
                }
            }

            Section {
                Toggle("Collect sound in blocks", isOn: Binding(get: { micBlocks?.on ?? false }, set: { collectInBlocks($0) }))
                    .disabled(micBlocksBusy || !link.connected)
                Text("Lets the glasses' processor sleep more while they listen.")
                    .font(.footnote).foregroundStyle(Theme.dim)
                if let words = micBlocksNote ?? micBlocks?.words {
                    Text(words).font(.footnote).foregroundStyle(.orange)
                }
            } header: {
                Text("Microphone")
            } footer: {
                Text("A trial. Off whenever the glasses start.")
            }
            .task(id: link.connected) {
                micBlocksNote = nil
                if !micBlocksBusy { micBlocks = link.connected ? try? await link.micBlocks() : nil }
            }

            Section {
                NavigationLink {
                    FirmwareUpdateView()
                } label: {
                    Label("Install from the stock firmware", systemImage: "arrow.uturn.backward.circle")
                }
            } footer: {
                Text("Only for a first install, or after a Roll Back: sends the whole package to glasses that are on the stock firmware.")
            }

            Section {
                NavigationLink {
                    OnPhoneSpeechTrial()
                } label: {
                    Label("Speech trial", systemImage: "waveform.and.mic")
                }
            } footer: {
                Text("Tests whether this iPhone can turn what the glasses hear into text by itself, also while it is locked.")
            }

            Section {
                Picker("Clock off for", selection: $memoryOff) {
                    ForEach(ExtraMemory.OffTime.allCases, id: \.self) { Text($0.title).tag($0) }
                }
                .disabled(memoryBusy)
                Button(ExtraMemory.title) { runMemory { try await link.testMemory(off: memoryOff) } }
                    .disabled(memoryBusy || !link.connected || memory?.outcome == .going)
                Text(ExtraMemory.explained).font(.footnote).foregroundStyle(Theme.dim)
                if let memory, let words = ExtraMemory.words(memory) {
                    Text(words).font(.footnote).foregroundStyle(.secondary)
                }
                Button("Check the pattern now") { runMemory { try await link.checkMemoryPattern() } }
                    .disabled(memoryBusy || !link.connected || memory?.waiting != true)
                if let memoryNote {
                    Text(memoryNote).font(.footnote).foregroundStyle(.orange)
                }
            } header: {
                Text("Extra memory")
            } footer: {
                Text("A test of memory the glasses have and do not use yet. It needs the Extra memory switch, under On the glasses, to be on and ready.\(Relay.current == nil ? "" : " After the test a copy of the glasses' log goes to your relay.")")
            }
            .task(id: link.connected) {
                if !memoryBusy { memory = link.connected ? try? await link.memoryState() : nil }
                // The test goes on by itself in the glasses: how far it is.
                while link.connected, !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(10))
                    guard !Task.isCancelled, !memoryBusy, memory?.waiting == true else { continue }
                    if let now = try? await link.memoryState(), !memoryBusy {
                        memory = now
                        if !now.waiting, now.outcome != .going { try? await link.sendLog() }
                    }
                }
            }

            Section {
                Button {
                    ears.askShipTest()
                } label: {
                    Label("Test ship mode (on the charger)", systemImage: "powersleep")
                }
                .disabled(!ShipMode.mayTest)
                if !ShipMode.mayTest {
                    Text(ShipMode.whyNot).font(.footnote).foregroundStyle(.orange)
                }
                if let power = ears.status?.power, power & 7168 != 0 {
                    Text(power & 1024 != 0 ? "Refused: the glasses are not on a charger. Nothing was written."
                        : power & 2048 != 0 ? "Both batteries were asked. Take the glasses off the charger: if they go off, ship mode works; put them back on it to start them. If they are still running a minute later the glasses take the setting back out."
                        : "Over: the glasses kept running, so the setting was taken back out. Their log says what each battery answered.")
                        .font(.footnote).foregroundStyle(Theme.dim)
                }
            } header: {
                Text("Ship mode")
            } footer: {
                Text("Ship mode is each battery cutting itself off, for when the glasses are empty, so that it is not drained further; only a charger brings them back, and they then start as from cold. It is not switched on for an empty battery yet. This tries it once with the charger connected, where it cannot leave the glasses dead, and is taken up within ten seconds while Lens is listening.")
            }

            Section {
                Button(RecordArea.title) { lookAtRecordArea() }
                    .disabled(recordAreaBusy || !link.connected)
                if let recordArea {
                    Text(recordArea.meaning)
                    Text(recordArea.rows.joined(separator: "\n")).font(.footnote.monospaced()).foregroundStyle(Theme.dim)
                }
                if let recordAreaNote {
                    Text(recordAreaNote).font(.footnote).foregroundStyle(.orange)
                }
            } footer: {
                Text(RecordArea.explained)
            }
        }
        .onBackdrop()
        .navigationTitle("Maintenance")
        .navigationDestination(isPresented: $settingUpCompass) { CompassSetupView() }
        .navigationBarTitleDisplayMode(.inline)
        .task { await check() }
        .onChange(of: link.firmware) { _, _ in settle() }
    }

    private func lookAtRecordArea() {
        recordAreaBusy = true
        (recordArea, recordAreaNote) = (nil, nil)
        Task {
            defer { recordAreaBusy = false }
            do { recordArea = try await link.recordArea() } catch { recordAreaNote = error.localizedDescription }
        }
    }

    /// GitHub is asked for firmware only at this press, as long as this Lens brings its own.
    private var canLookOnline: Bool {
        guard Relay.current == nil, BundledFirmware().present else { return false }
        switch update {
        case .checking, .sending, .restarting: return false
        default: return true
        }
    }

    /// Ask the desktop what it has, or look at what came with Lens, and compare it with what the glasses say
    /// they run. `online`: the wearer pressed "Look for a newer release".
    private func check(online wanted: Bool = false) async {
        lookingOnline = wanted
        update = .checking
        sourceNote = nil
        do {
            var ask: (@Sendable () async throws -> Relay.IoLocalUpdate)?
            if let relay = Relay.current { ask = { try await relay.ioLocalUpdate() } }
            let found = try await FirmwareSources().find(relay: ask, online: wanted)
            (offer, published) = (found.desk ?? found.release.map { .init($0) }, found.release)
            (online, sourceNote) = (found.online, found.note)
            settle()
        } catch where RelayCall.calledOff(error) {
            // The page was left; coming back asks again.
        } catch {
            (offer, published, online) = (nil, nil, nil)
            update = .failed(message(error))
        }
    }

    /// Up to date or not, once both sides are known. An update under way is left alone until
    /// the glasses come back calling themselves by the new name.
    private func settle() {
        guard let offer else { return }
        let same = link.firmware == offer.version
        switch update {
        case .sending: return
        case .restarting: if same { update = .done }
        case .done: return
        default:
            guard let published, link.connected else { update = same ? .current : .ready; break }
            // A release is offered only when it is newer; an older one is under "Other versions".
            switch published.verdict(running: link.firmware) {
            case .offer: update = .ready
            case .current: update = .current
            case .ahead(let words): update = .ahead(words)
            case .wait: update = .checking
            case .notOurs: update = .failed("The glasses run RayNeo's firmware. Use \"Install from the stock firmware\" below.")
            }
        }
    }

    private func send() {
        guard let offer else { return }
        update = .sending(0)
        UIApplication.shared.isIdleTimerDisabled = true
        Task {
            defer { UIApplication.shared.isIdleTimerDisabled = false }
            do {
                try await link.install(offer, published: published) { part in
                    Task { @MainActor in
                        if case .sending = update { update = .sending(part) }
                    }
                }
                update = .restarting
                // If they have not come back as the new build in three minutes, say so.
                try? await Task.sleep(for: .seconds(180))
                if update == .restarting {
                    update = .failed("The glasses have not come back on the new build. If they show the stock firmware, the update was not written whole and they fell back safely: install from the stock firmware below.")
                }
            } catch {
                update = .failed(message(error))
            }
        }
    }

    private func keepSound(_ on: Bool) {
        storageBusy = true
        storageNote = nil
        Task {
            defer { storageBusy = false }
            do {
                try await link.keepSound(on)
                keepsSound = on
                storageTaken = try? await link.storageStanding().area
                storageNote = on
                    ? "The glasses now keep what they hear on their own storage while the phone is away."
                    : "The glasses keep no sound on their storage now. Sound heard while the phone is away is lost after a few minutes."
            } catch {
                storageNote = error.localizedDescription
                if let keeps = try? await link.keepsSound() { keepsSound = keeps }
            }
        }
    }

    private func takeStorage() {
        storageBusy = true
        storageNote = nil
        Task {
            defer { storageBusy = false }
            do {
                try await link.takeStorage()
                storageNote = "The glasses can now save dashboards and settings."
            } catch { storageNote = error.localizedDescription }
            storageTaken = try? await link.storageStanding().area
        }
    }

    private func forgetStored() {
        storageBusy = true
        storageNote = nil
        Task {
            defer { storageBusy = false }
            do {
                try await link.forgetStoredSound()
                storageNote = "The glasses hold no sound now."
            } catch {
                storageNote = error.localizedDescription
            }
        }
    }

    private func markOwnVoice(_ on: Bool) {
        ownVoiceBusy = true
        ownVoiceNote = nil
        Task {
            defer { ownVoiceBusy = false }
            do {
                ownVoice = try await link.wearerMark(on: on)
            } catch {
                ownVoiceNote = error.localizedDescription
            }
        }
    }

    private func collectInBlocks(_ on: Bool) {
        micBlocksBusy = true
        micBlocksNote = nil
        Task {
            defer { micBlocksBusy = false }
            do {
                micBlocks = try await link.micBlocks(on: on)
                // The microphone is opened again for it, which takes a second or two.
                try await Task.sleep(for: .seconds(4))
                micBlocks = try await link.micBlocks()
            } catch {
                micBlocksNote = error.localizedDescription
            }
        }
    }

    /// The memory's test, or the check of its pattern: how it stands after.
    private func runMemory(_ work: @escaping () async throws -> ExtraMemory.State) {
        memoryBusy = true
        memoryNote = nil
        UIApplication.shared.isIdleTimerDisabled = true
        Task {
            defer {
                memoryBusy = false
                UIApplication.shared.isIdleTimerDisabled = false
            }
            do {
                memory = try await work()
                try? await link.sendLog()
            } catch {
                memoryNote = error.localizedDescription
            }
        }
    }

    private func message(_ error: Error) -> String {
        RelayCall.words(error)
    }
}
