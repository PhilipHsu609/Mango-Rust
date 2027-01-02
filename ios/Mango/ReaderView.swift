import SwiftUI

@MainActor @Observable
final class ReaderModel {
    let entry: Entry
    private let app: AppModel
    private(set) var view: PagesView?
    /// The pages on the screen.
    private(set) var pages: ClosedRange<Int>
    private(set) var problem: String?
    private(set) var saveProblem: String?
    private(set) var atEnd = false
    var showsControls = false
    private var progress: ReadingProgress
    private var sizes: [PageSize] = []

    init(entry: Entry, fromStart: Bool, app: AppModel) {
        self.entry = entry
        self.app = app
        let progress = ReadingProgress(total: entry.pages, fraction: app.progress[entry.id] ?? 0)
        self.progress = progress
        let page = fromStart ? 1 : progress.start
        pages = page...page
    }

    var position: String {
        (pages.count == 1 ? "\(pages.lowerBound)" : "\(pages.lowerBound)–\(pages.upperBound)") + " / \(entry.pages)"
    }

    func load() async {
        guard let server = app.server, view == nil else { return }
        problem = nil
        do {
            let sizes = if let kept = app.downloads.sizes(of: entry) { kept } else { try await server.pageSizes(entry) }
            guard sizes.count == entry.pages, !sizes.isEmpty else {
                throw ServerError.refused("The book has changed. Refresh the library and open it again.")
            }
            let ratios = sizes.map { $0.width > 0 ? $0.height / $0.width : 1 }
            progress.longPages = ratios.reduce(0, +) / Double(ratios.count) > 2
            self.sizes = sizes
            arrange()
            save(exact: false)
        } catch is CancellationError {
        } catch let error as URLError where error.code == .cancelled {
        } catch {
            problem = error.localizedDescription
        }
    }

    /// The image of a page, from the phone if it is there.
    func image(_ page: Int, width: Double, preview: Bool = false) async throws -> UIImage {
        guard let server = app.server,
              let url = app.downloads.file(entry.id, page: page) ?? server.pageURL(entry, page, preview: preview)
        else { throw URLError(.badURL) }
        return try await Images.load(url, from: server, width: width)
    }

    /// On opening, and when the reading settings change.
    func arrange() {
        guard !sizes.isEmpty else { return }
        let settings = Settings.shared
        let load: PageLoader.Load = { [weak self] page, width in
            guard let self else { throw CancellationError() }
            return try await image(page, width: width)
        }
        view?.loader.stop()
        let view = settings.arrangement.paged
            ? TurnedPages(sizes: sizes, page: pages.lowerBound, gap: settings.gap, arrangement: settings.arrangement, load: load)
            : ScrolledPages(sizes: sizes, page: pages.lowerBound, gap: settings.gap, load: load)
        view.onPages = { [weak self] pages in
            self?.pages = pages
            self?.save(exact: false)
        }
        view.onEnd = { [weak self] atEnd in withAnimation { self?.atEnd = atEnd } }
        view.onTap = { [weak self] in withAnimation(.snappy) { self?.showsControls.toggle() } }
        view.onDrag = { [weak self] in withAnimation(.snappy) { self?.showsControls = false } }
        view.turnsPages = { [weak self] in self?.showsControls == false }
        atEnd = false
        self.view = view
    }

    func close() {
        save(exact: true)
        view?.loader.stop()
    }

    func save(exact: Bool) {
        // Nothing has been read before the pages are there.
        guard view != nil, let page = progress.pageToSave(showing: pages, exact: exact) else { return }
        Task {
            do {
                try await app.saveProgress(entry, page: page)
                saveProblem = nil
            } catch {
                saveProblem = error.localizedDescription
            }
        }
    }
}

/// Shows an entry, and others of the same title after it.
struct ReaderView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    private let title: Title?
    private let entries: [Entry]
    /// Wants the page of the title, after the reader.
    private let openTitle: (Title) -> Void
    @State private var entry: Entry
    @State private var fromStart: Bool

    init(opening: Opening, openTitle: @escaping (Title) -> Void) {
        title = opening.title
        self.openTitle = openTitle
        entries = (opening.title?.entries ?? [opening.entry]).filter { $0.errMsg == nil }
        _entry = State(initialValue: opening.entry)
        _fromStart = State(initialValue: opening.fromStart)
    }

    var body: some View {
        EntryReader(entry: entry, fromStart: fromStart, app: app, title: title, entries: entries) {
            fromStart = false
            entry = $0
        } openTitle: {
            if let title { openTitle(title) }
            dismiss()
        } close: {
            dismiss()
        }
        .id(entry.id)
        // Always dark, in the chosen colors.
        .environment(\.colorScheme, .dark)
        .onDisappear { app.updateRows() }
    }
}

private struct EntryReader: View {
    @Environment(AppModel.self) private var app
    @Environment(\.scenePhase) private var phase
    @State private var model: ReaderModel
    @State private var sheet: Sheet?
    @State private var settings = Settings.shared
    let title: Title?
    let entries: [Entry]
    let open: (Entry) -> Void
    let openTitle: () -> Void
    let close: () -> Void

    private enum Sheet: Identifiable {
        case entries, settings
        var id: Self { self }
    }

    init(
        entry: Entry, fromStart: Bool, app: AppModel, title: Title?, entries: [Entry],
        open: @escaping (Entry) -> Void, openTitle: @escaping () -> Void, close: @escaping () -> Void
    ) {
        _model = State(initialValue: ReaderModel(entry: entry, fromStart: fromStart, app: app))
        self.title = title
        self.entries = entries
        self.open = open
        self.openTitle = openTitle
        self.close = close
    }

    var body: some View {
        ZStack {
            Color.black
            if let view = model.view {
                Pages(view: view).id(ObjectIdentifier(view))
            } else if let problem = model.problem {
                VStack(spacing: 16) {
                    Text(problem).multilineTextAlignment(.center)
                    Button("Try again") { Task { await model.load() } }
                        .buttonStyle(.glassProminent)
                        .foregroundStyle(Color.base)
                    Button("Close", action: close).buttonStyle(.glass)
                }
                .padding()
            } else {
                Cover(entry: model.entry).opacity(0.4)
                ProgressView()
            }
        }
        .foregroundStyle(Color.ink)
        .ignoresSafeArea()
        .overlay(alignment: .bottom) {
            if model.showsControls { controls } else if model.atEnd { end }
        }
        .overlay(alignment: .top) {
            if let problem = model.saveProblem {
                Label("Your progress could not be saved. \(problem)", systemImage: "exclamationmark.triangle")
                    .font(.footnote).padding(10).glassEffect()
            }
        }
        .statusBarHidden(!model.showsControls)
        .persistentSystemOverlays(model.showsControls ? .automatic : .hidden)
        .task { await model.load() }
        .onDisappear { model.close() }
        .onChange(of: phase) { if phase != .active { model.save(exact: true) } }
        .onChange(of: settings.arrangement) { model.arrange() }
        .onChange(of: settings.gap) { model.view?.gap = settings.gap }
        .sheet(item: $sheet) { sheet in
            NavigationStack {
                Group {
                    switch sheet {
                    case .entries: entryList
                    case .settings: ThemedForm { ReadingSettings() }.navigationTitle("Reading settings")
                    }
                }
                .navigationBarTitleDisplayMode(.inline)
            }
            .presentationDetents([.medium, .large])
            .environment(\.colorScheme, .dark)
        }
    }

    private var controls: some View {
        VStack(spacing: 10) {
            HStack(spacing: 4) {
                control("Close", "xmark", close)
                VStack(alignment: .leading) {
                    Text(model.entry.name).font(.subheadline.bold()).lineLimit(1)
                    Text(model.position)
                        .font(.caption).foregroundStyle(.secondary).monospacedDigit()
                        .accessibilityIdentifier("page-number")
                }
                Spacer(minLength: 0)
                control("Entries", "list.bullet") { sheet = .entries }
                control("Reading settings", "slider.horizontal.3") { sheet = .settings }
            }
            if model.entry.pages > 1 {
                PageStrip(model: model)
                Slider(
                    value: Binding(get: { Double(model.pages.lowerBound) }, set: { model.view?.go(to: Int($0.rounded())) }),
                    in: 1...Double(model.entry.pages)
                )
                .accessibilityLabel("Page")
                .padding(.horizontal, 8)
            }
        }
        .padding(12)
        .glassEffect(in: .rect(cornerRadius: 28))
        .padding(.horizontal, 12)
        .frame(maxWidth: 700)
        .transition(.move(edge: .bottom).combined(with: .opacity))
    }

    private func control(_ name: String, _ image: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Label(name, systemImage: image).labelStyle(.iconOnly).frame(width: 44, height: 44).contentShape(.rect)
        }
    }

    private var end: some View {
        HStack(spacing: 12) {
            Button(action: close) { Text("Close").frame(maxWidth: .infinity) }.buttonStyle(.glass)
            if let index = entries.firstIndex(where: { $0.id == model.entry.id }), index + 1 < entries.count {
                let next = entries[index + 1]
                Button { open(next) } label: { Text("Next: \(next.name)").lineLimit(1).frame(maxWidth: .infinity) }
                    .buttonStyle(.glassProminent)
                    .foregroundStyle(Color.base)
            }
        }
        .controlSize(.extraLarge)
        .padding()
        .frame(maxWidth: 700)
        .transition(.opacity)
    }

    private var entryList: some View {
        ScrollViewReader { reader in
            List(entries) { entry in
                Button {
                    sheet = nil
                    if entry.id != model.entry.id { open(entry) }
                } label: {
                    HStack(spacing: 12) {
                        Cover(entry: entry).frame(width: 44).clipShape(.rect(cornerRadius: 4))
                        VStack(alignment: .leading, spacing: 2) {
                            Text(entry.name).lineLimit(2)
                            Text(entry.id == model.entry.id ? "Reading now" : app.status(of: entry))
                                .font(.subheadline).foregroundStyle(.secondary)
                        }
                    }
                }
                .foregroundStyle(Color.ink)
                .listRowBackground(entry.id == model.entry.id ? Color.surface : Color.base)
                .listRowSeparator(.hidden)
            }
            .scrollContentBackground(.hidden)
            .background(Color.base)
            .listStyle(.plain)
            .navigationTitle(title?.displayName ?? model.entry.titleTitle)
            .navigationSubtitle(counted(entries.count, "entry", "entries"))
            .toolbar { if title != nil { Button("Open page", action: openTitle) } }
            .onAppear { reader.scrollTo(model.entry.id, anchor: .center) }
        }
    }
}

private struct Pages: UIViewRepresentable {
    let view: PagesView
    func makeUIView(context: Context) -> PagesView { view }
    func updateUIView(_ view: PagesView, context: Context) {}
}

/// Small pictures of all pages, to find one again.
private struct PageStrip: View {
    let model: ReaderModel

    var body: some View {
        ScrollViewReader { reader in
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(spacing: 6) {
                    ForEach(1...model.entry.pages, id: \.self) { page in
                        Button { model.view?.go(to: page) } label: {
                            PagePreview(model: model, page: page, current: model.pages.contains(page))
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            .frame(height: 76)
            .onAppear { reader.scrollTo(model.pages.lowerBound, anchor: .center) }
            .onChange(of: model.pages.lowerBound) { reader.scrollTo(model.pages.lowerBound, anchor: .center) }
        }
    }
}

private struct PagePreview: View {
    let model: ReaderModel
    let page: Int
    let current: Bool
    @State private var image: UIImage?

    var body: some View {
        Color.surface
            .frame(width: 52, height: 76)
            .overlay { if let image { Image(uiImage: image).resizable().scaledToFill() } }
            .clipShape(.rect(cornerRadius: 6))
            .overlay { RoundedRectangle(cornerRadius: 6).strokeBorder(current ? Color.accent : .clear, lineWidth: 2) }
            .accessibilityLabel("Preview of page \(page)")
            .task {
                // Only where the strip rests, to spare the server's disk.
                guard image == nil, (try? await Task.sleep(for: .milliseconds(200))) != nil else { return }
                image = try? await model.image(page, width: 160, preview: true)
            }
    }
}

/// Used in the reader and in the app's settings.
struct ReadingSettings: View {
    @State private var settings = Settings.shared

    var body: some View {
        Section {
            Picker("Mode", selection: $settings.arrangement.paged) {
                Text("Scroll").tag(false)
                Text("Page by page").tag(true)
            }
            .pickerStyle(.segmented)
            LabeledContent("Space between pages") {
                HStack {
                    Slider(value: $settings.gap, in: 0...50, step: 1).frame(width: 120)
                    Text("\(Int(settings.gap))").monospacedDigit().frame(width: 26, alignment: .trailing)
                }
            }
        }
        if settings.arrangement.paged {
            Section {
                Toggle(isOn: $settings.arrangement.doublePages) {
                    Text("Double pages")
                    Text("When the phone is turned sideways")
                }
                if settings.arrangement.doublePages {
                    Toggle(isOn: $settings.arrangement.coverAlone) {
                        Text("First page alone")
                        Text("Switch this if pages are paired wrongly")
                    }
                }
                Toggle("Right to left", isOn: $settings.arrangement.rightToLeft)
            }
        }
    }
}
