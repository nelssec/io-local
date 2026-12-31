import SwiftUI

/// Start and stop driving directions for the glasses.
struct NavigateView: View {
    @State private var navigator = Navigator.shared
    @State private var link = GlassesLink.shared
    @State private var query = ""
    @State private var places = PlaceSearch()
    @State private var map = StreetMap.shared
    @State private var travel = Travel.shared
    @FocusState private var typing: Bool

    var body: some View {
        FoldSplit {
            // Open: the route under way, or what Drive does, on the near side of the fold;
            // choosing where to go is across it.
            NavigationStack {
                Screen {
                    status
                    if navigator.state == .idle { intro }
                }
                .navigationTitle("Drive")
            }
        } main: { open in
            NavigationStack {
                Screen {
                    field
                    byFootOrCar
                    if !open { status }
                    choices(open: open)
                    idleMap
                }
                .navigationTitle(open ? "Where to" : "Drive")
            }
        }
        .onAppear {
            places.refresh()
            navigator.warm()
        }
        .onChange(of: navigator.running) { _, _ in places.refresh() }
    }

    /// Kept for the next route; with one under way it is asked for again.
    private var byFootOrCar: some View {
        Picker("How you travel", selection: Binding(get: { navigator.running ? travel.mode : travel.forRoutes }, set: { travel.choose($0) })) {
            ForEach([TravelMode.driving, .walking], id: \.self) { Text($0.label).tag($0) }
        }
        .pickerStyle(.segmented)
    }

    private var field: some View {
        HStack(spacing: 12) {
            Image(systemName: "magnifyingglass").foregroundStyle(typing ? Theme.signal : Theme.dim)
                .accessibilityHidden(true)
            TextField("Where to?", text: $query, prompt: Text("Where to? A place or an address").foregroundStyle(Theme.dim))
                .textInputAutocapitalization(.words)
                .autocorrectionDisabled()
                .submitLabel(.go)
                .focused($typing)
                .onSubmit(go)
                .onChange(of: query) { _, text in places.type(text, near: navigator.lastKnown) }
            if !query.isEmpty {
                Button {
                    query = ""
                } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(Theme.dim)
                }
                .accessibilityLabel("Clear")
            }
        }
        .padding(.horizontal, 18)
        .frame(minHeight: 58)
        .background(Theme.surface, in: Capsule())
        .overlay(Capsule().strokeBorder(typing ? Theme.signal.opacity(0.7) : Theme.line))
    }

    /// Whether the glasses will see it, and the route or what became of asking for one.
    @ViewBuilder
    private var status: some View {
        if !link.connected {
            Label("The glasses are not connected. Directions show here and reach them when they connect.", systemImage: "eyeglasses.slash")
                .font(.footnote).foregroundStyle(Theme.dim).padding(.horizontal, 6)
        }

        switch navigator.state {
        case .idle:
            EmptyView()
        case .working(let what):
            Panel { HStack(spacing: 12) { ProgressView(); Text(what) } }
        case .failed(let why):
            Panel { ProblemBanner(text: why) }
        case .driving, .arrived:
            route
        }
    }

    /// Where to go: what Maps suggests for what is typed, or the calendar and the recent places.
    @ViewBuilder
    private func choices(open: Bool) -> some View {
        // Apple Maps' suggestions for what is typed so far; a tap starts the drive.
        if !query.trimmingCharacters(in: .whitespaces).isEmpty {
            Panel {
                ForEach(places.matches, id: \.self) { match in
                    Button {
                        typing = false
                        query = ""
                        Task { await navigator.start(match) }
                    } label: {
                        RowLabel(symbol: "mappin.and.ellipse", title: match.title, detail: match.subtitle, leads: false)
                    }
                    .buttonStyle(.plain)
                    .disabled(isWorking)
                    Rule()
                }
                Button(action: go) {
                    RowLabel(symbol: "magnifyingglass", title: "Search for \u{201C}\(query.trimmingCharacters(in: .whitespaces))\u{201D}", leads: false)
                }
                .buttonStyle(.plain)
                .disabled(isWorking)
            }
        } else if !navigator.running {
            if !places.upcoming.isEmpty {
                GroupName("From your calendar")
                Panel {
                    ForEach(Array(places.upcoming.enumerated()), id: \.element.id) { at, entry in
                        if at > 0 { Rule() }
                        Button {
                            Task { await navigator.start(entry.query) }
                        } label: {
                            RowLabel(symbol: "calendar", title: entry.title, detail: entry.detail, leads: false)
                        }
                        .buttonStyle(.plain)
                        .disabled(isWorking)
                    }
                }
            }
            if !places.recent.isEmpty {
                GroupName("Recent")
                Panel {
                    ForEach(Array(places.recent.enumerated()), id: \.element) { at, place in
                        if at > 0 { Rule() }
                        Button {
                            Task { await navigator.start(place) }
                        } label: {
                            RowLabel(symbol: "clock.arrow.circlepath", title: place, leads: false)
                        }
                        .buttonStyle(.plain)
                        .disabled(isWorking)
                        .contextMenu { Button("Remove", role: .destructive) { places.forget(place) } }
                    }
                }
            }
            // Open, this is said beside the route instead.
            if !open, places.upcoming.isEmpty, places.recent.isEmpty, navigator.state == .idle { intro }
        }
    }

    /// The share extension is left out of the build for the public link (project-public.yml).
    static let sharing = Bundle.main.builtInPlugInsURL
        .map { FileManager.default.fileExists(atPath: $0.appendingPathComponent("LensShare.appex").path) } ?? false

    private var intro: some View {
        Panel {
            Text("Turn by turn, on the glasses").font(Theme.heading)
            Text("Type a place\(Self.sharing ? ", or share one from Maps to \u{201C}Send to Lens\u{201D}" : ""). The next turn and a map of the streets ahead show on the glasses.")
                .font(.callout).foregroundStyle(Theme.dim).padding(.top, 6)
        }
    }

    /// The map on the glasses' Navigation page while there is no route, and where the position goes for it.
    private var idleMap: some View {
        Panel {
            Toggle("Show the map with no route", isOn: Binding(get: { map.on }, set: { map.on = $0 }))
            Text("Open Navigation on the glasses to see the streets around you. It works while Lens is open on this phone, and only then uses your position. "
                + (BrainMode.isPhone
                    ? "Apple gets it for the streets and their names. Not every street is shown."
                    : "Your relay gets it for the streets, and Apple for the name of the one you are on. Off, your relay gets it only during a route."))
                .font(.footnote).foregroundStyle(Theme.dim).padding(.top, 6)
            Text("On that page the crown brings the map closer, and a press opens a menu: a place found by voice, and in a car the speed and the bends ahead without a map. What you say there is looked up in Apple Maps.")
                .font(.footnote).foregroundStyle(Theme.dim).padding(.top, 6)
            Picker("Speed while driving", selection: $travel.unit) {
                Text("As your region").tag(SpeedUnit.region)
                Text("mph").tag(SpeedUnit.mph)
                Text("km/h").tag(SpeedUnit.kmh)
            }
            .padding(.top, 10)
        }
    }

    /// The route under way: the next turn large, the way the glasses show it.
    private var route: some View {
        VStack(alignment: .leading, spacing: 0) {
            Label(navigator.state == .arrived ? "Arrived" : "To \(navigator.destination)", systemImage: "location.north.line.fill")
                .font(Theme.label)
                .lineLimit(1)
            Text(navigator.toTurn)
                .font(.system(size: 60, weight: .light, design: .monospaced))
                .minimumScaleFactor(0.5)
                .lineLimit(1)
                .padding(.top, 10)
            Text(navigator.instruction).font(.title3.weight(.semibold)).foregroundStyle(.white).padding(.top, 2)
            Text(navigator.totals).font(Theme.readout(.footnote)).opacity(0.8).padding(.top, 10)
            if !navigator.unchanged.isEmpty {
                Text(navigator.unchanged).font(.footnote).foregroundStyle(Theme.dim).padding(.top, 6)
            }
            if !navigator.streets {
                Text("No street lines from your relay: the glasses show the route only.")
                    .font(.footnote).foregroundStyle(Theme.dim).padding(.top, 6)
            }
            Button("End route") { navigator.stop() }
                .buttonStyle(QuietButton(colour: Theme.alarm))
                .padding(.top, 18)
        }
        .foregroundStyle(Theme.signal)
        .padding(20)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.black, in: RoundedRectangle(cornerRadius: 24, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 24, style: .continuous).strokeBorder(Theme.signal.opacity(0.45)))
        .shadow(color: Theme.signal.opacity(0.25), radius: 28, y: 6)
    }

    private var isWorking: Bool {
        if case .working = navigator.state { return true }
        return false
    }

    private func go() {
        let wanted = query.trimmingCharacters(in: .whitespaces)
        guard !wanted.isEmpty else { return }
        typing = false
        Task { await navigator.start(wanted) }
    }
}
