import AVFoundation
import Foundation
import os
import Speech

/// Apple's speech recognition, on the phone and never on Apple's servers: `SpeechTranscriber`, made for
/// conversation and for speakers further off, and `DictationTranscriber` for a phone or a language it does
/// not have. Both are from iOS 26, so Lens without a relay needs that; Lens itself does not.
///
/// Nothing here asks for the permission to recognise speech: `PhoneBrain.askForSpeech` does, after the page
/// that says what listening does. iOS shows `NSSpeechRecognitionUsageDescription` from project.yml with it.
/// `NSMicrophoneUsageDescription` must stay out: the microphone is never opened.
enum OnPhoneSpeech {
    enum State: String, Sendable {
        case ready
        /// Apple has a language model for it that is not on the phone yet: see `download`.
        case needsDownload
    }

    struct Language: Sendable, Equatable {
        /// "en-US"
        let id: String
        let state: State
        /// Only the dictation model knows it.
        let dictation: Bool
    }

    /// Every language this phone can turn into text by itself, now or after a download. Empty before iOS 26.
    static func languages() async -> [Language] {
        guard #available(iOS 26, macOS 26, *) else { return [] }
        var found: [String: Language] = [:]
        for model in AppleRecogniser.Model.allCases.reversed() {
            let installed = Set(await model.installed.map { $0.identifier(.bcp47) })
            for id in await model.supported.map({ $0.identifier(.bcp47) }) where installed.contains(id) || found[id]?.state != .ready {
                found[id] = Language(id: id, state: installed.contains(id) ? .ready : .needsDownload, dictation: model == .dictation)
            }
        }
        return found.values.sorted { $0.id < $1.id }
    }

    /// Fetches the language model from Apple if it is not on the phone. Only when the wearer asked for it.
    static func download(_ language: String, progress: @Sendable (Progress) -> Void = { _ in }) async throws {
        guard #available(iOS 26, macOS 26, *), let (model, locale) = await AppleRecogniser.best(for: language) else {
            throw SpeechFailure.notOnDevice(language)
        }
        try await AppleRecogniser.makeRoom(for: locale)
        guard let request = try await AssetInventory.assetInstallationRequest(supporting: [model.module(locale).module]) else { return }
        progress(request.progress)
        try await request.downloadAndInstall()
    }

    /// The engine for a language, or why there is none. Nothing is downloaded and nobody is asked anything.
    static func engine(for language: String) async throws -> SpeechChain {
        SpeechChain(try await recogniser(for: language))
    }

    /// The words of one sentence already cut (`PhoneMind`). `SpeechChain` is quicker, as it listens
    /// while the sentence is still being said.
    static func hear(_ sentence: HeardSentence, by recogniser: any Recogniser, language: String, vocabulary: [String], within limit: Duration = .seconds(20)) async throws -> HeardLine {
        let session = try await recogniser.session(language: language, vocabulary: vocabulary)
        session.feed(sentence.samples)
        session.end()
        // Cut off, the results end as if nothing had been said: that it was cut off has to be known here.
        let cutOff = OSAllocatedUnfairLock(initialState: false)
        let late = Task {
            try await Task.sleep(for: limit)
            cutOff.withLock { $0 = true }
            session.cancel()
        }
        defer { late.cancel() }
        var words: [HeardWord] = []
        try await withTaskCancellationHandler {
            for try await piece in session.results { if case .settled(let more) = piece { words += more } }
        } onCancel: { session.cancel() }
        try Task.checkCancellation()
        if cutOff.withLock({ $0 }) { throw SpeechFailure.recogniser("no answer") }
        return HeardLine(words: words)
    }

    /// What listens for a language, or why nothing can. Nothing is downloaded and nobody is asked anything.
    /// `quick`: words come as soon as they can be made out, and are changed more often afterwards.
    static func recogniser(for language: String, quick: Bool = false) async throws -> any Recogniser {
        guard #available(iOS 26, macOS 26, *), let (model, locale) = await AppleRecogniser.best(for: language) else {
            throw SpeechFailure.notOnDevice(language)
        }
        guard await model.has(locale) else { throw SpeechFailure.needsDownload(language) }
        return AppleRecogniser(model: model, quick: quick)
    }
}

@available(iOS 26, macOS 26, *)
struct AppleRecogniser: Recogniser {
    /// In the order they are wanted.
    enum Model: CaseIterable, Sendable {
        case conversation, dictation

        var supported: [Locale] {
            get async {
                switch self {
                case .conversation: SpeechTranscriber.isAvailable ? await SpeechTranscriber.supportedLocales : []
                case .dictation: await DictationTranscriber.supportedLocales
                }
            }
        }

        var installed: [Locale] {
            get async {
                switch self {
                case .conversation: SpeechTranscriber.isAvailable ? await SpeechTranscriber.installedLocales : []
                case .dictation: await DictationTranscriber.installedLocales
                }
            }
        }

        func has(_ locale: Locale) async -> Bool { await installed.contains { $0.identifier(.bcp47) == locale.identifier(.bcp47) } }

        func locale(for language: String) async -> Locale? {
            let wanted = Locale(identifier: language)
            return switch self {
            case .conversation: SpeechTranscriber.isAvailable ? await SpeechTranscriber.supportedLocale(equivalentTo: wanted) : nil
            case .dictation: await DictationTranscriber.supportedLocale(equivalentTo: wanted)
            }
        }

        func module(_ locale: Locale, quick: Bool = false) -> Module {
            switch self {
            case .conversation:
                .conversation(SpeechTranscriber(locale: locale, transcriptionOptions: [], reportingOptions: quick ? [.volatileResults, .fastResults] : [.volatileResults], attributeOptions: [.audioTimeRange, .transcriptionConfidence]))
            case .dictation:
                .dictation(DictationTranscriber(locale: locale, contentHints: [.farField], transcriptionOptions: [.punctuation],
                                                reportingOptions: [.volatileResults], attributeOptions: [.audioTimeRange, .transcriptionConfidence]))
            }
        }
    }

    enum Module: Sendable {
        case conversation(SpeechTranscriber), dictation(DictationTranscriber)

        var module: any SpeechModule {
            switch self {
            case .conversation(let one): one
            case .dictation(let one): one
            }
        }

        /// Everything it hears, until it is finished.
        func read(_ give: (Recognised) -> Void) async throws {
            switch self {
            case .conversation(let one):
                for try await result in one.results { give(Self.piece(result.text, result.range, result.isFinal)) }
            case .dictation(let one):
                for try await result in one.results { give(Self.piece(result.text, result.range, result.isFinal)) }
            }
        }

        private static func piece(_ text: AttributedString, _ range: CMTimeRange, _ settled: Bool) -> Recognised {
            var last = range.start.seconds
            let words = text.runs.map { run in
                let time = run.audioTimeRange
                let start = time?.start.seconds ?? last
                last = max(time?.end.seconds ?? start, start)
                return HeardWord(text: String(text[run.range].characters), start: start, end: last, sureness: run.transcriptionConfidence)
            }
            return settled ? .settled(words) : .volatile(words)
        }
    }

    var model = Model.conversation
    /// Apple names no limit. A fresh start now and then keeps one stretch of talk from growing for ever.
    var longest = 300.0
    var quick = false

    /// The model to use for a language: one that is on the phone before one that would have to be fetched.
    static func best(for language: String) async -> (Model, Locale)? {
        var first: (Model, Locale)?
        for model in Model.allCases {
            guard let locale = await model.locale(for: language) else { continue }
            if await model.has(locale) { return (model, locale) }
            first = first ?? (model, locale)
        }
        return first
    }

    /// An app may hold on to a few languages at a time. The one held longest makes room for this one.
    static func makeRoom(for locale: Locale) async throws {
        let held = await AssetInventory.reservedLocales
        guard !held.contains(where: { $0.identifier(.bcp47) == locale.identifier(.bcp47) }) else { return }
        if held.count >= AssetInventory.maximumReservedLocales, let oldest = held.first { await AssetInventory.release(reservedLocale: oldest) }
        try await AssetInventory.reserve(locale: locale)
    }

    func session(language: String, vocabulary: [String]) async throws -> any RecogniserSession {
        guard let locale = await model.locale(for: language) else { throw SpeechFailure.notOnDevice(language) }
        guard await model.has(locale) else { throw SpeechFailure.needsDownload(language) }
        try await Self.makeRoom(for: locale)
        let module = model.module(locale, quick: quick)
        guard let format = await module.module.availableCompatibleAudioFormats.first(where: {
            $0.sampleRate == Double(SilenceGate.rate) && $0.channelCount == 1 && [.pcmFormatInt16, .pcmFormatFloat32].contains($0.commonFormat)
        }) else { throw SpeechFailure.recogniser("no 16 kHz format") }
        // Kept in memory for a while after a sentence, so that the next one starts at once.
        let analyzer = SpeechAnalyzer(modules: [module.module], options: .init(priority: .userInitiated, modelRetention: .lingering))
        if !vocabulary.isEmpty {
            let context = AnalysisContext()
            context.contextualStrings[.general] = Array(vocabulary.prefix(100))
            try await analyzer.setContext(context)
        }
        return try await Session(analyzer, module, format)
    }

    private final class Session: RecogniserSession, @unchecked Sendable {
        let results: AsyncThrowingStream<Recognised, any Error>
        private let analyzer: SpeechAnalyzer
        private let format: AVAudioFormat
        private let input: AsyncStream<AnalyzerInput>.Continuation

        init(_ analyzer: SpeechAnalyzer, _ module: Module, _ format: AVAudioFormat) async throws {
            self.analyzer = analyzer
            self.format = format
            let (sound, input) = AsyncStream<AnalyzerInput>.makeStream()
            self.input = input
            let (results, out) = AsyncThrowingStream<Recognised, any Error>.makeStream()
            self.results = results
            do { try await analyzer.start(inputSequence: sound) } catch { throw Self.failure(error) }
            Task {
                do {
                    try await module.read { out.yield($0) }
                    out.finish()
                } catch {
                    out.finish(throwing: Self.failure(error))
                }
            }
        }

        func feed(_ pcm: [Int16]) {
            guard let buffer = Self.buffer(pcm, format) else { return }
            input.yield(AnalyzerInput(buffer: buffer))
        }

        func end() {
            input.finish()
            Task { [analyzer] in
                do { try await analyzer.finalizeAndFinishThroughEndOfInput() } catch { await analyzer.cancelAndFinishNow() }
            }
        }

        func cancel() {
            input.finish()
            Task { [analyzer] in await analyzer.cancelAndFinishNow() }
        }

        private static func failure(_ error: any Error) -> SpeechFailure {
            let error = error as NSError
            return .recogniser("\(error.domain) \(error.code)")
        }

        private static func buffer(_ pcm: [Int16], _ format: AVAudioFormat) -> AVAudioPCMBuffer? {
            guard !pcm.isEmpty, let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: AVAudioFrameCount(pcm.count)) else { return nil }
            buffer.frameLength = buffer.frameCapacity
            if let to = buffer.int16ChannelData?[0] {
                pcm.withUnsafeBufferPointer { to.update(from: $0.baseAddress!, count: pcm.count) }
            } else if let to = buffer.floatChannelData?[0] {
                for (at, sample) in pcm.enumerated() { to[at] = Float(sample) / 32768 }
            }
            return buffer
        }
    }
}
