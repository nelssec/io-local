import SwiftUI
import WebKit

/// Design a home page for the glasses. The page itself is `creator.html`, made by
/// creator/build.mjs; here it is given a place, its files and today's data.
struct DashboardCreatorView: View {
    @State private var library = DashboardLibrary.shared
    @State private var page: CreatorPage?
    @State private var problem: String?
    @State private var glasses = GlassesDashboards.shared
    @Environment(\.scenePhase) private var scene

    var body: some View {
        Group {
            if let page {
                WebPane(web: page.web)
            } else if let problem {
                ProblemBanner(text: problem) { Task { await start() } }.padding()
            } else {
                ProgressView()
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Theme.ink)
        .navigationTitle("Dashboards")
        .navigationBarTitleDisplayMode(.inline)
        // The page needs the height, and has its own row of tools at the bottom.
        .toolbar(.hidden, for: .tabBar)
        .task { await start() }
        .onChange(of: library.waiting) { _, _ in Task { await takeWaiting() } }
        .fileImporter(isPresented: $library.choosing, allowedContentTypes: [DashboardLibrary.fileType, .json], allowsMultipleSelection: false) { chosen in
            library.choose(chosen.flatMap { urls in urls.first.map { .success($0) } ?? .failure(CocoaError(.userCancelled)) })
        } onCancellation: { library.choose(nil) }
        .sheet(isPresented: Binding(get: { library.sharing != nil }, set: { if !$0 { library.shared() } })) {
            if let file = library.sharing { ShareFile(file: file).presentationDetents([.medium, .large]) }
        }
        .sheet(isPresented: Binding(get: { library.card != nil }, set: { if !$0 { library.card = nil } }), onDismiss: { Task { try? await page?.show(day: library.today()) } }) {
            if let card = library.card { DataCardView(number: card) }
        }
        .alert("Could not open the file", isPresented: Binding(get: { library.problem != nil }, set: { if !$0 { library.problem = nil } })) {
            Button("Close") {}
        } message: { Text(library.problem ?? "") }
        .toolbar {
            if glasses.canPreview {
                Button("On the glasses", systemImage: "eyeglasses") { glasses.listShown = true }
            }
        }
        .sheet(isPresented: $glasses.listShown, onDismiss: { glasses.closed() }) { GlassesDashboardsView() }
        // While the page is in front, what is made shows on the glasses; away from it, they have
        // their own home back.
        .onChange(of: glasses.canPreview && scene == .active) { _, on in
            Task {
                await page?.preview(on)
                if !on { await glasses.endPreview() }
            }
        }
        .onDisappear {
            library.choose(nil)
            glasses.listShown = false
            Task {
                await page?.preview(false)
                await glasses.endPreview()
            }
        }
    }

    private func start() async {
        problem = nil
        if page == nil {
            do {
                guard let file = Bundle.main.url(forResource: "creator", withExtension: "html") else { throw DashboardFiles.Problem(words: "The page is missing from this build of Lens.") }
                let html = try String(contentsOf: file, encoding: .utf8), library = library, tap = UISelectionFeedbackGenerator()
                page = try await CreatorPage(html: html) { ask in
                    if ask["do"] as? String == "tap" { tap.selectionChanged(); return nil }
                    return try await library.answer(ask)
                }
            } catch {
                problem = error.localizedDescription
                return
            }
        }
        await takeWaiting()
        // The connection may have come while the page was opening.
        await page?.preview(glasses.canPreview && scene == .active)
        // Fresh while the page is open; it is only read, never written into a dashboard.
        while !Task.isCancelled {
            try? await page?.show(day: library.today())
            try? await Task.sleep(for: .seconds(60))
        }
    }

    private func takeWaiting() async {
        guard let page, let text = library.waiting else { return }
        library.waiting = nil
        do { try await page.open(text) } catch { library.problem = error.localizedDescription }
    }
}

private struct WebPane: UIViewRepresentable {
    let web: WKWebView

    func makeUIView(context: Context) -> Holder { Holder(web) }
    func updateUIView(_ view: Holder, context: Context) {}

    /// Holds the web view still: it does not scroll or bounce, and a drag across it is never taken
    /// for the swipe that goes back.
    final class Holder: UIView {
        private weak var stopped: UIGestureRecognizer?

        init(_ web: WKWebView) {
            super.init(frame: .zero)
            web.isOpaque = false
            web.backgroundColor = .clear
            web.scrollView.isScrollEnabled = false
            web.scrollView.contentInsetAdjustmentBehavior = .never
            web.frame = bounds
            web.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            addSubview(web)
        }

        @available(*, unavailable) required init?(coder: NSCoder) { fatalError() }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            stopped?.isEnabled = true
            stopped = nil
            guard window != nil, #available(iOS 26.0, *) else { return }
            var next: UIResponder? = self
            while let now = next, !(now is UINavigationController) { next = (now as? UIViewController)?.navigationController ?? now.next }
            stopped = (next as? UINavigationController)?.interactiveContentPopGestureRecognizer
            stopped?.isEnabled = false
        }
    }
}

private struct ShareFile: UIViewControllerRepresentable {
    let file: URL
    func makeUIViewController(context: Context) -> UIActivityViewController { UIActivityViewController(activityItems: [file], applicationActivities: nil) }
    func updateUIViewController(_ controller: UIActivityViewController, context: Context) {}
}
