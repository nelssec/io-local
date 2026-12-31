import SwiftUI

/// The form of an app the owner has put into Lens.
struct HostedSetupView: View {
    let app: HostedApps.App
    @State private var store = HostedApps.shared

    var body: some View {
        // Read here, so that what the app fills in while the form is open shows at once.
        let _ = store.formChange
        let lists = store.lists(app.id), id = app.id, now = store.apps.first { $0.id == app.id } ?? app
        HostedForm(package: app.package, typed: app.settings.typed, desk: .init(
            items: { lists.items($0) }, status: { lists.status($0) },
            errand: { await HostedApps.shared.errand(id, $0, $1) }, save: { try HostedApps.shared.fill(id, $0) },
            saved: now.settings.typed, homes: Set(now.allowed.home.keys), hosts: now.allowed.hosts,
            allow: { HostedApps.shared.allowHome(id, $0, $1) }, says: { store.homeSays[id + " " + $0.origin] }
        ))
        .asksForCertificate(store)
    }
}

/// What the form needs from Lens.
struct HostedDesk {
    var items: (String) -> [HostedItem]
    var status: (String) -> HostedStatus?
    var errand: @MainActor (HostedErrand.What, String) async -> HostedErrand.Outcome
    var save: @MainActor ([String: HostedValue]) throws -> Void
    /// What is saved now, and the addresses and hosts switched on.
    var saved: [String: String] = [:]
    var homes: Set<String> = []
    var hosts: Set<String> = []
    var allow: @MainActor (HostedHome, Bool) -> Void = { _, _ in }
    /// What came of trying an address.
    var says: (HostedHome) -> String? = { _ in nil }
    var tailscaleIsOn: () -> Bool = HostedIP.tailscaleIsOn
}

/// The form an app declares in its manifest, drawn by Lens from data alone: the app has no say in how
/// it looks beyond titles, a few icons of Lens's own and the entries of its lists. The app gets what
/// is saved here, and nothing while it is being typed.
struct HostedForm: View {
    let package: HostedPackage
    let desk: HostedDesk
    @Environment(\.dismiss) private var dismiss
    @State private var typed: [String: String]
    @State private var wrong: [String: String] = [:]
    @State private var shown: Set<String> = []
    @State private var problem: String?
    /// What came of the last errand, by field.
    @State private var says: [String: HostedErrand.Outcome] = [:]
    @State private var busy: String?
    @State private var errand: Task<Void, Never>?
    /// Rows with a box to tick stay where they are until the form is left, so that a slip can be undone.
    @State private var rows: [String: [String]] = [:]
    /// The list loads by itself once, as soon as it can.
    @State private var loaded = false

    init(package: HostedPackage, typed: [String: String], desk: HostedDesk) {
        (self.package, self.desk) = (package, desk)
        _typed = State(initialValue: typed)
    }

    /// The cards of the manifest, then one for each field that is in none.
    private var cards: [(section: HostedSection?, fields: [HostedField])] {
        let placed = Set(package.sections.flatMap(\.fields))
        let named: [(section: HostedSection?, fields: [HostedField])] = package.sections.map { section in
            (section, section.fields.compactMap { key in package.fields.first { $0.key == key } })
        }
        return named + package.fields.filter { !placed.contains($0.key) }.map { (nil, [$0]) }
    }

    var body: some View {
        NavigationStack {
            Screen {
                if !package.subtitle.isEmpty { Text(verbatim: package.subtitle).font(.subheadline).foregroundStyle(Theme.dim).padding(.leading, 6) }
                if let problem { Panel { Text(verbatim: problem).foregroundStyle(Theme.alarm) } }
                ForEach(Array(cards.enumerated()), id: \.offset) { _, card in
                    Panel {
                        if let section = card.section { heading(section).padding(.bottom, 16) }
                        ForEach(Array(card.fields.enumerated()), id: \.element.key) { at, field in
                            if at > 0 { Color.clear.frame(height: 16) }
                            row(field, card.fields)
                            footer(field)
                        }
                    }
                }
                Text(verbatim: "These questions were written by whoever made \(package.name). The answers stay on this iPhone, and the app gets them when it runs.")
                    .font(.footnote).foregroundStyle(Theme.dim).padding(.horizontal, 6)
            }
            .navigationTitle(package.name)
            .navigationBarTitleDisplayMode(package.sections.isEmpty ? .inline : .large)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) { Button("Save") { if save() { dismiss() } } }
            }
        }
        .onDisappear { errand?.cancel() }
        .onChange(of: canLoad, initial: true) { _, can in
            guard can, !loaded, busy == nil, let first = package.fields.first(where: { $0.fromApp && $0.list == nil }), desk.items(first.key).isEmpty else { return }
            loaded = true
            run(.offer, first.key)
        }
    }

    private func heading(_ section: HostedSection) -> some View {
        HStack(spacing: 12) {
            Image(systemName: HostedIcon.symbol(section.icon)).font(.title3.weight(.medium)).foregroundStyle(Theme.signal).frame(width: 28).accessibilityHidden(true)
            Text(verbatim: section.title).font(Theme.heading).accessibilityAddTraits(.isHeader)
            Spacer(minLength: 8)
            if let status = desk.status(section.key) {
                HStack(spacing: 6) {
                    Circle().frame(width: 8, height: 8).accessibilityHidden(true)
                    Text(verbatim: status.text).font(.footnote).lineLimit(2).multilineTextAlignment(.trailing)
                }
                .foregroundStyle(status.tone == .ok ? Theme.signal : status.tone == .warn ? .orange : Theme.dim)
            }
        }
    }

    private func text(_ field: HostedField) -> Binding<String> {
        Binding(get: { typed[field.key] ?? "" }, set: { typed[field.key] = $0; wrong[field.key] = nil })
    }

    private func items(_ field: HostedField) -> [HostedItem] {
        if let options = field.options { return options }
        let all = desk.items(field.source)
        return field.group.isEmpty ? all : all.filter { $0.group == field.group }
    }

    private func next(_ typed: [String: String]) -> String? {
        HostedSteps.next(package.fields, typed, named: Set(package.homes), hosts: package.hosts, allowed: { desk.homes.contains($0.origin) }, allowedHosts: desk.hosts)
    }

    /// By what is saved, and not by what is half typed.
    private var canLoad: Bool { package.fields.contains(where: \.fromApp) && next(desk.saved) == nil }

    /// An address is switched on where it is typed. What was typed is saved first.
    @ViewBuilder
    private func reach(_ field: HostedField) -> some View {
        if let home = try? HostedHome.read(typed[field.key] ?? "") {
            Toggle(isOn: Binding(get: { desk.homes.contains(home.origin) && desk.saved[field.key] == home.origin }, set: { on in
                if save() { desk.allow(home, on) }
            })) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(verbatim: "Talk to \(home.origin)\(home.overTailscale ? " over Tailscale" : "")").font(.callout)
                    if let says = desk.says(home) { Text(verbatim: says).font(.footnote).foregroundStyle(Theme.dim) }
                }
            }
            .tint(Theme.signal).padding(.top, 10)
        }
    }

    private func picked(_ field: HostedField) -> [String] { HostedPicked.list(typed[field.key]) }

    // MARK: A field

    @ViewBuilder
    private func row(_ field: HostedField, _ card: [HostedField]) -> some View {
        switch field.kind {
        case .text:
            boxed(field) { TextField(field.label, text: text(field), axis: .vertical).lineLimit(1...4) }
        case .address:
            boxed(field) {
                TextField("http://192.168.1.20:8123", text: text(field)).keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled()
                    .accessibilityLabel(Text(verbatim: field.label))
            }
            reach(field)
        case .secret:
            boxed(field) {
                HStack {
                    Group {
                        if shown.contains(field.key) { TextField(field.label, text: text(field)) } else { SecureField(field.label, text: text(field)) }
                    }
                    .textInputAutocapitalization(.never).autocorrectionDisabled().privacySensitive()
                    Button(shown.contains(field.key) ? "Hide" : "Show", systemImage: shown.contains(field.key) ? "eye.slash" : "eye") { shown.formSymmetricDifference([field.key]) }
                        .labelStyle(.iconOnly).buttonStyle(.borderless).foregroundStyle(Theme.dim)
                }
            }
        case .toggle:
            Toggle(isOn: Binding(get: { typed[field.key] == "true" }, set: { typed[field.key] = $0 ? "true" : "false" })) { name(field) }.tint(Theme.signal)
        case .number(let min, let max, let step):
            boxed(field) {
                Stepper {
                    TextField(field.label, text: text(field)).keyboardType(.numbersAndPunctuation)
                } onIncrement: { nudge(field, step ?? 1, min, max) } onDecrement: { nudge(field, -(step ?? 1), min, max) }
            }
        case .choice(let options):
            if field.segments {
                VStack(alignment: .leading, spacing: 8) {
                    name(field)
                    Picker(field.label, selection: text(field)) { ForEach(options, id: \.value) { Text(verbatim: $0.label).tag($0.value) } }.pickerStyle(.segmented)
                }
            } else {
                HStack {
                    name(field)
                    Spacer(minLength: 8)
                    Picker(field.label, selection: text(field)) {
                        if !options.contains(where: { $0.value == typed[field.key] }) { Text("Choose").tag(typed[field.key] ?? "") }
                        ForEach(options, id: \.value) { Text(verbatim: $0.label).tag($0.value) }
                    }
                    .labelsHidden()
                }
            }
        case .offered:
            leads(field.label, chosenLabel(field)) {
                HostedChoicePage(field: field, items: items(field), chosen: text(field), refresh: refresh([field]))
            }
        case .pick:
            let folders = field.inline ? card.first { if case .groups = $0.kind { true } else { false } } : nil
            if field.inline { ticks(field) }
            leads(field.inline ? "Edit \(field.label)\(folders.map { " and \($0.label)" } ?? "")" : field.label, field.inline ? "" : count(picked(field).count, "chosen"), symbol: field.inline ? "pencil" : nil) { edit(field, folders) }
        case .groups:
            // With picks shown in the same card, one row leads to both.
            if card.contains(where: { $0.inline }) {
                if !folders(field).isEmpty { Text(verbatim: "\(field.label): \(folders(field).map(\.name).joined(separator: ", "))").font(.footnote).foregroundStyle(Theme.dim) }
            } else {
                leads(field.label, count(folders(field).count, folders(field).count == 1 ? "folder" : "folders")) { edit(nil, field) }
            }
        case .action:
            Button { run(.action, field.key) } label: {
                HStack {
                    Text(verbatim: field.label).foregroundStyle(Theme.signal)
                    Spacer()
                    if busy == field.key { ProgressView() }
                }
                .frame(minHeight: 32).contentShape(Rectangle())
            }
            .buttonStyle(.plain).disabled(busy != nil)
        }
    }

    private func folders(_ field: HostedField) -> [HostedFolder] { HostedPicked.folders(typed[field.key]) }
    private func count(_ count: Int, _ what: String) -> String { count == 0 ? "None" : "\(count) \(what)" }

    private func chosenLabel(_ field: HostedField) -> String {
        guard let one = typed[field.key], !one.isEmpty else { return "Choose" }
        return items(field).first { $0.value == one }?.label ?? one + ", no longer found"
    }

    private func name(_ field: HostedField) -> some View { Text(verbatim: field.required ? "\(field.label) (needed)" : field.label) }

    private func boxed(_ field: HostedField, @ViewBuilder _ content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            name(field).font(.subheadline).foregroundStyle(Theme.dim)
            content()
                .padding(.horizontal, 12).padding(.vertical, 10)
                .background(Theme.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).strokeBorder(Theme.line))
        }
    }

    private func leads(_ title: String, _ detail: String, symbol: String? = nil, @ViewBuilder _ to: @escaping () -> some View) -> some View {
        NavigationLink(destination: to) { RowLabel(symbol: symbol, title: title, detail: detail) }.buttonStyle(.plain)
    }

    private func edit(_ pick: HostedField?, _ groups: HostedField?) -> some View {
        let both = [pick, groups].compactMap { $0 }
        return HostedPickPage(
            title: pick?.label ?? groups?.label ?? "", items: both.first.map(items) ?? [], pick: pick, groups: groups,
            picked: Binding(get: { pick.map(picked) ?? [] }, set: { new in
                guard let pick else { return }
                (typed[pick.key], rows[pick.key], wrong[pick.key]) = (HostedValue.json(new), nil, nil)
            }),
            folders: Binding(get: { groups.map { folders($0) } ?? [] }, set: { new in
                guard let groups else { return }
                (typed[groups.key], wrong[groups.key]) = (HostedValue.json(new), nil)
            }),
            refresh: refresh(both)
        )
    }

    /// What is chosen, each with a box.
    @ViewBuilder
    private func ticks(_ field: HostedField) -> some View {
        let now = picked(field), all = rows[field.key] ?? now
        let known = Dictionary(items(field).map { ($0.value, $0) }, uniquingKeysWith: { first, _ in first })
        if all.isEmpty { Text("Nothing chosen yet.").font(.callout).foregroundStyle(Theme.dim).padding(.bottom, 14) }
        ForEach(all, id: \.self) { value in
            Button {
                rows[field.key] = all
                let on = now.contains(value) ? now.filter { $0 != value } : all.filter { $0 == value || now.contains($0) }
                typed[field.key] = HostedValue.json(on)
            } label: { HostedItemRow(item: known[value] ?? .lost(value), on: now.contains(value)) }
                .buttonStyle(.plain)
            Rule()
        }
    }

    @ViewBuilder
    private func footer(_ field: HostedField) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            if let wrong = wrong[field.key] { Text(verbatim: wrong).foregroundStyle(Theme.alarm) }
            if let said = says[field.key], !said.text.isEmpty || !said.went {
                Text(verbatim: said.text.isEmpty ? "It did not work." : said.text).foregroundStyle(said.went ? Theme.signal : Theme.alarm)
            }
            if !field.help.isEmpty { Text(verbatim: field.help) }
            if field.fromApp, field.list == nil, desk.items(field.key).isEmpty {
                if busy == field.key { HStack(spacing: 8) { ProgressView(); Text("Loading the list") } } else if let next = next(typed) { Text(verbatim: next).foregroundStyle(.orange) }
            }
            switch field.kind {
            case .secret: Text("Kept in this iPhone's keychain. It is in no backup.")
            case .address:
                if let home = try? HostedHome.read(typed[field.key] ?? ""), home.overTailscale, !desk.tailscaleIsOn() {
                    Text("Tailscale is off on this iPhone, and this address works only while it is on.").foregroundStyle(.orange)
                }
                if (typed[field.key] ?? "").isEmpty { Text("Like http://192.168.1.20:8123, or by its name: https://ha.home.arpa.") }
                if (try? HostedHome.read(typed[field.key] ?? "")).map({ desk.homes.contains($0.origin) }) != true { Text("The app cannot reach it until you switch it on here.") }
            case .number(let min?, let max?, _): Text("From \(HostedValue.words(min)) to \(HostedValue.words(max)).")
            default: EmptyView()
            }
        }
        .font(.footnote).foregroundStyle(Theme.dim)
        .padding(.top, 6)
    }

    private func nudge(_ field: HostedField, _ by: Double, _ min: Double?, _ max: Double?) {
        let now = Double((typed[field.key] ?? "").replacingOccurrences(of: ",", with: ".")) ?? (min ?? 0) - Swift.max(by, 0)
        let next = Swift.min(Swift.max(now + by, min ?? -1e12), max ?? 1e12)
        typed[field.key] = (try? field.accept(HostedValue.words(next)))??.typed ?? HostedValue.words(next)
        wrong[field.key] = nil
    }

    // MARK: Saving, and asking the app

    private func save() -> Bool {
        let (values, wrong) = HostedField.accept(typed, package.fields)
        self.wrong = wrong
        guard wrong.isEmpty else { return false }
        do {
            try desk.save(values)
            problem = nil
            return true
        } catch {
            problem = "Not saved: \(error.localizedDescription)"
            return false
        }
    }

    /// The app works with what is saved, so what was typed is saved first.
    private func run(_ what: HostedErrand.What, _ key: String) {
        guard busy == nil else { return }
        guard save() else {
            says[key] = .init(text: "Something in the form is not right yet.", went: false)
            return
        }
        busy = key
        says[key] = nil
        errand = Task {
            let came = await desk.errand(what, key)
            says[key] = came
            busy = nil
        }
    }

    /// For the pages with a list; nothing when the list is the manifest's own.
    private func refresh(_ fields: [HostedField]) -> HostedRefresh? {
        guard let first = fields.first(where: \.fromApp) else { return nil }
        return .init(app: package.name, busy: busy == first.source, says: says[first.source], next: next(typed)) { run(.offer, first.source) }
    }
}

/// Lists as the form keeps them, which is as text.
enum HostedPicked {
    static func list(_ typed: String?) -> [String] { typed.flatMap { try? JSONDecoder().decode([String].self, from: Data($0.utf8)) } ?? [] }
    static func folders(_ typed: String?) -> [HostedFolder] { typed.flatMap { try? JSONDecoder().decode([HostedFolder].self, from: Data($0.utf8)) } ?? [] }
}

/// One entry of an app's list, with a box to tick or without.
struct HostedItemRow: View {
    let item: HostedItem
    var on: Bool?

    var body: some View {
        HStack(spacing: 12) {
            if let on { Image(systemName: on ? "checkmark.square.fill" : "square").font(.title3).foregroundStyle(on ? Theme.signal : Theme.dim).accessibilityHidden(true) }
            Image(systemName: HostedIcon.symbol(item.icon)).frame(width: 34, height: 34).background(Theme.surface, in: RoundedRectangle(cornerRadius: 9, style: .continuous)).accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 2) {
                Text(verbatim: item.label).foregroundStyle(.white).lineLimit(2)
                if !item.detail.isEmpty { Text(verbatim: item.detail).font(.footnote).foregroundStyle(Theme.dim).lineLimit(1) }
            }
            Spacer(minLength: 0)
        }
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(on == true ? .isSelected : [])
    }
}

/// Has the app fill its list again.
struct HostedRefresh: View {
    let app: String
    let busy: Bool
    let says: HostedErrand.Outcome?
    var next: String?
    let run: () -> Void

    var body: some View {
        Section {
            Button(action: run) {
                HStack {
                    Label("Refresh the list", systemImage: "arrow.clockwise")
                    Spacer()
                    if busy { ProgressView() }
                }
            }
            .disabled(busy || next != nil)
            if let next { Text(verbatim: next).font(.footnote).foregroundStyle(.orange) } else if let says, !says.text.isEmpty || !says.went {
                Text(verbatim: says.text.isEmpty ? "The app could not fill the list." : says.text).font(.footnote).foregroundStyle(says.went ? Theme.dim : Theme.alarm)
            }
        } footer: { Text(verbatim: "Lens saves the form and asks \(app) for its list.") }
    }
}

/// The entries, by group in the order the app gave them.
private struct HostedEntries<Row: View>: View {
    let items: [HostedItem]
    let search: String
    @ViewBuilder let row: (HostedItem) -> Row

    private var groups: [(name: String, items: [HostedItem])] {
        var names: [String] = [], all: [String: [HostedItem]] = [:]
        for item in items where item.matches(search) {
            if all[item.group] == nil { names.append(item.group) }
            all[item.group, default: []].append(item)
        }
        return names.map { ($0, all[$0] ?? []) }
    }

    var body: some View {
        let groups = groups
        if groups.isEmpty {
            Section { Text(items.isEmpty ? "The list is empty. Refresh it." : "Nothing found.").foregroundStyle(Theme.dim) }
        }
        ForEach(groups, id: \.name) { group in
            Section { ForEach(group.items) { row($0) } } header: { if !group.name.isEmpty { Text(verbatim: group.name) } }
        }
    }
}

/// The groups of a list, to see one at a time.
private struct HostedChips: View {
    let items: [HostedItem]
    @Binding var group: String?

    static func shown(_ items: [HostedItem], _ group: String?) -> [HostedItem] {
        // Refreshed, the list may not have that group any more.
        guard let group, items.contains(where: { $0.group == group }) else { return items }
        return items.filter { $0.group == group }
    }

    var body: some View {
        let names = items.reduce(into: [String]()) { if !$1.group.isEmpty, !$0.contains($1.group) { $0.append($1.group) } }
        if names.count > 1 {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    chip("All", group == nil) { group = nil }
                    ForEach(names, id: \.self) { name in chip(name, group == name) { group = group == name ? nil : name } }
                }
            }
            .listRowInsets(EdgeInsets()).listRowBackground(Color.clear)
        }
    }

    private func chip(_ name: String, _ on: Bool, _ tap: @escaping () -> Void) -> some View {
        Button(action: tap) {
            Text(verbatim: name).font(.subheadline).foregroundStyle(on ? .black : .white).padding(.horizontal, 14).padding(.vertical, 8)
                .background(on ? Theme.signal : Theme.surface, in: Capsule())
        }
        .buttonStyle(.plain).accessibilityAddTraits(on ? .isSelected : [])
    }
}

/// One of a list.
private struct HostedChoicePage: View {
    let field: HostedField
    let items: [HostedItem]
    @Binding var chosen: String
    let refresh: HostedRefresh?
    @State private var search = ""
    @State private var group: String?

    var body: some View {
        List {
            if search.isEmpty { refresh }
            if !field.required, !chosen.isEmpty { Button("Choose none") { chosen = "" } }
            HostedChips(items: items, group: $group)
            HostedEntries(items: HostedChips.shown(items, group), search: search) { item in
                Button { chosen = item.value } label: { HostedItemRow(item: item, on: chosen == item.value) }.buttonStyle(.plain)
            }
        }
        .onBackdrop()
        .searchable(text: $search)
        .navigationTitle(Text(verbatim: field.label))
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// Choose several and put them in order; and the folders, where the form has both together.
struct HostedPickPage: View {
    let title: String
    let items: [HostedItem]
    let pick: HostedField?
    let groups: HostedField?
    @Binding var picked: [String]
    @Binding var folders: [HostedFolder]
    let refresh: HostedRefresh?
    @State private var search = ""
    @State private var group: String?
    @State private var drafts: [Draft] = []
    @State private var naming = false
    @State private var name = ""

    /// A folder while it is worked on: two may have the same name for a moment.
    struct Draft: Identifiable, Equatable {
        var id = UUID()
        var folder: HostedFolder
    }

    private var most: Int { if case .pick(_, let max) = pick?.kind { max } else { 0 } }

    var body: some View {
        List {
            if search.isEmpty {
                refresh
                if let groups { folderSection(groups) }
                if pick != nil, !picked.isEmpty { HostedChosen(title: "Chosen", items: items, picked: $picked, most: most, folders: groups == nil ? nil : $drafts) }
            }
            if pick != nil {
                HostedChips(items: items, group: $group)
                HostedTicks(items: HostedChips.shown(items, group), search: search, picked: $picked, most: most)
            }
        }
        .onBackdrop()
        .hostedSearch($search, on: pick != nil)
        .navigationTitle(Text(verbatim: title))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { EditButton() }
        .onAppear { if drafts.isEmpty { drafts = folders.map { Draft(folder: $0) } } }
        .onChange(of: drafts) { _, new in
            let all = new.map(\.folder)
            if all != folders { folders = all }
        }
        .alert("New folder", isPresented: $naming) {
            TextField("Name", text: $name)
            Button("Add") {
                let clean = HostedItem.line(name, HostedFolder.maxName)
                if !clean.isEmpty { drafts.append(Draft(folder: .init(name: clean, items: []))) }
            }
            Button("Cancel", role: .cancel) {}
        }
    }

    private func folderSection(_ field: HostedField) -> some View {
        Section {
            ForEach($drafts, editActions: [.move, .delete]) { $draft in
                NavigationLink { HostedFolderPage(folder: $draft.folder, items: items) } label: {
                    LabeledContent { Text("\(draft.folder.items.count)") } label: { Label { Text(verbatim: draft.folder.name) } icon: { Image(systemName: "folder") } }
                }
            }
            Button("Add a folder", systemImage: "folder.badge.plus") {
                name = ""
                naming = true
            }
            .disabled(drafts.count >= HostedFolder.maxFolders)
        } header: { Text(verbatim: field.label) } footer: { Text("Hold and drag to change the order. Swipe left to delete. At most \(HostedFolder.maxFolders) folders.") }
    }
}

/// One folder: its name, what is in it, and what could be.
private struct HostedFolderPage: View {
    @Binding var folder: HostedFolder
    let items: [HostedItem]
    @State private var name = ""
    @State private var search = ""
    @State private var group: String?

    var body: some View {
        List {
            if search.isEmpty {
                Section("Name") {
                    TextField("Name", text: $name).submitLabel(.done).onChange(of: name) { _, new in
                        let clean = HostedItem.line(new, HostedFolder.maxName)
                        // Empty while it is typed anew: the old one stays until there is another.
                        if !clean.isEmpty, clean != folder.name { folder.name = clean }
                    }
                }
                if !folder.items.isEmpty { HostedChosen(title: "In this folder", items: items, picked: $folder.items, most: HostedFolder.maxItems) }
            }
            HostedChips(items: items, group: $group)
            HostedTicks(items: HostedChips.shown(items, group), search: search, picked: $folder.items, most: HostedFolder.maxItems)
        }
        .onBackdrop()
        .searchable(text: $search)
        .navigationTitle(Text(verbatim: folder.name))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { EditButton() }
        .onAppear { name = folder.name }
    }
}

/// What is chosen, to drag into order and to swipe away.
private struct HostedChosen: View {
    let title: String
    let items: [HostedItem]
    @Binding var picked: [String]
    let most: Int
    /// To put one into a folder from here.
    var folders: Binding<[HostedPickPage.Draft]>?

    var body: some View {
        let known = Dictionary(items.map { ($0.value, $0) }, uniquingKeysWith: { first, _ in first })
        Section {
            ForEach(picked, id: \.self) { value in
                HStack {
                    HostedItemRow(item: known[value] ?? .lost(value))
                    if let folders, !folders.wrappedValue.isEmpty { menu(value, folders) }
                }
            }
                .onMove { picked.move(fromOffsets: $0, toOffset: $1) }
                .onDelete { picked.remove(atOffsets: $0) }
        } header: { Text(title) } footer: { Text("Hold and drag to change the order. Swipe left to take one out. \(picked.count) of at most \(most).") }
    }

    private func menu(_ value: String, _ folders: Binding<[HostedPickPage.Draft]>) -> some View {
        Menu {
            ForEach(folders) { $draft in
                let there = draft.folder.items.contains(value)
                Button {
                    if there { draft.folder.items.removeAll { $0 == value } } else { draft.folder.items.append(value) }
                } label: { if there { Label(draft.folder.name, systemImage: "checkmark") } else { Text(verbatim: draft.folder.name) } }
                    .disabled(!there && draft.folder.items.count >= HostedFolder.maxItems)
            }
        } label: { Image(systemName: folders.wrappedValue.contains { $0.folder.items.contains(value) } ? "folder.fill" : "folder.badge.plus").foregroundStyle(Theme.signal).frame(minWidth: 44, minHeight: 34) }
            .accessibilityLabel("Folders")
    }
}

private struct HostedTicks: View {
    let items: [HostedItem]
    let search: String
    @Binding var picked: [String]
    let most: Int

    var body: some View {
        let on = Set(picked)
        HostedEntries(items: items, search: search) { item in
            Button {
                if on.contains(item.value) { picked.removeAll { $0 == item.value } } else { picked.append(item.value) }
            } label: { HostedItemRow(item: item, on: on.contains(item.value)) }
                .buttonStyle(.plain)
                .disabled(!on.contains(item.value) && picked.count >= most)
        }
    }
}

private extension HostedItem {
    /// Chosen, and gone from the app's list: it stays chosen until the owner takes it out.
    static func lost(_ value: String) -> HostedItem { .init(value: value, label: value, detail: "No longer found") }
}

private extension View {
    @ViewBuilder
    func hostedSearch(_ text: Binding<String>, on: Bool) -> some View { if on { searchable(text: text) } else { self } }
}
