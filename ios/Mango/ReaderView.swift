import SwiftUI

@MainActor @Observable
final class ReaderModel {
    let entry: Entry
    private let app: AppModel
    private(set) var pages: PageScrollView?
    private(set) var page: Int
    private(set) var problem: String?
    private(set) var saveFailed = false
    private(set) var atEnd = false
    var showsControls = false
    private var progress: ReadingProgress

    init(entry: Entry, app: AppModel) {
        self.entry = entry
        self.app = app
        let progress = ReadingProgress(total: entry.pages, fraction: app.progress[entry.id] ?? 0)
        self.progress = progress
        page = progress.start
    }

    func load() async {
        guard let server = app.server, pages == nil else { return }
        problem = nil
        do {
            let sizes = try await server.pageSizes(entry)
            guard sizes.count == entry.pages, !sizes.isEmpty else {
                throw ServerError.refused("The book has changed. Refresh the library and open it again.")
            }
            let ratios = sizes.map { $0.width > 0 ? $0.height / $0.width : 1 }
            progress.longPages = ratios.reduce(0, +) / Double(ratios.count) > 2

            let view = PageScrollView(sizes: sizes, page: page) { [entry] page, width in
                guard let url = server.pageURL(entry, page) else { throw URLError(.badURL) }
                return try await Images.load(url, from: server, width: width)
            }
            view.onPage = { [weak self] page in
                self?.page = page
                self?.save(exact: false)
            }
            view.onEnd = { [weak self] atEnd in withAnimation { self?.atEnd = atEnd } }
            view.onTap = { [weak self] in withAnimation(.snappy) { self?.showsControls.toggle() } }
            view.onDrag = { [weak self] in withAnimation(.snappy) { self?.showsControls = false } }
            pages = view
            save(exact: false)
        } catch is CancellationError {
        } catch let error as URLError where error.code == .cancelled {
        } catch {
            problem = error.localizedDescription
        }
    }

    func close() {
        save(exact: true)
        pages?.stop()
    }

    func save(exact: Bool) {
        // Nothing has been read before the pages are there.
        guard pages != nil, let server = app.server else { return }
        let previous = progress.saved
        guard let saving = progress.pageToSave(current: page, exact: exact) else { return }
        app.setProgress(entry, page: saving)
        // Finishes also when the app is left at this moment.
        let background = UIApplication.shared.beginBackgroundTask()
        Task {
            do {
                try await server.saveProgress(entry, page: saving)
                saveFailed = false
            } catch {
                progress.restore(previous)
                saveFailed = true
            }
            UIApplication.shared.endBackgroundTask(background)
        }
    }
}

/// Shows an entry, and the next one of the same title after it.
struct ReaderView: View {
    @Environment(AppModel.self) private var app
    @Environment(\.dismiss) private var dismiss
    let title: Title
    @State private var entry: Entry

    init(opening: Opening) {
        title = opening.title
        _entry = State(initialValue: opening.entry)
    }

    var body: some View {
        EntryReader(entry: entry, app: app, next: next, open: { entry = $0 }, close: { dismiss() })
            .id(entry.id)
            .onDisappear { Task { await app.refreshContinueReading() } }
    }

    private var next: Entry? {
        let readable = title.entries.filter { $0.errMsg == nil }
        guard let index = readable.firstIndex(of: entry), index + 1 < readable.count else { return nil }
        return readable[index + 1]
    }
}

private struct EntryReader: View {
    @Environment(\.scenePhase) private var phase
    @State private var model: ReaderModel
    let next: Entry?
    let open: (Entry) -> Void
    let close: () -> Void

    init(entry: Entry, app: AppModel, next: Entry?, open: @escaping (Entry) -> Void, close: @escaping () -> Void) {
        _model = State(initialValue: ReaderModel(entry: entry, app: app))
        self.next = next
        self.open = open
        self.close = close
    }

    var body: some View {
        ZStack {
            Color.black
            if let pages = model.pages {
                Pages(view: pages)
            } else if let problem = model.problem {
                VStack(spacing: 16) {
                    Text(problem).multilineTextAlignment(.center)
                    Button("Try again") { Task { await model.load() } }.buttonStyle(.glassProminent)
                    Button("Close", action: close).buttonStyle(.glass)
                }
                .padding()
            } else {
                Cover(path: model.entry.coverUrl).opacity(0.4)
                ProgressView()
            }
        }
        .ignoresSafeArea()
        .overlay(alignment: .bottom) {
            if model.showsControls { controls } else if model.atEnd { end }
        }
        .overlay(alignment: .top) {
            if model.saveFailed {
                Label("Your progress could not be saved.", systemImage: "exclamationmark.triangle")
                    .font(.footnote).padding(10).glassEffect()
            }
        }
        .statusBarHidden(!model.showsControls)
        .persistentSystemOverlays(model.showsControls ? .automatic : .hidden)
        .task { await model.load() }
        .onDisappear { model.close() }
        .onChange(of: phase) { if phase != .active { model.save(exact: true) } }
    }

    private var controls: some View {
        VStack(spacing: 10) {
            HStack(spacing: 12) {
                Button("Close", systemImage: "xmark", action: close)
                    .labelStyle(.iconOnly)
                    .frame(width: 44, height: 44)
                    .contentShape(.rect)
                VStack(alignment: .leading) {
                    Text(model.entry.name.name).font(.subheadline.bold()).lineLimit(1)
                    Text("\(model.page) / \(model.entry.pages)")
                        .font(.caption).foregroundStyle(.secondary).monospacedDigit()
                        .accessibilityIdentifier("page-number")
                }
                Spacer(minLength: 0)
            }
            if model.entry.pages > 1 {
                Slider(
                    value: Binding(get: { Double(model.page) }, set: { model.pages?.go(to: Int($0.rounded())) }),
                    in: 1...Double(model.entry.pages)
                )
                .accessibilityLabel("Page")
                .padding(.horizontal, 8)
            }
        }
        .padding(12)
        .glassEffect(in: .rect(cornerRadius: 28))
        .padding(.horizontal, 12)
        .transition(.move(edge: .bottom).combined(with: .opacity))
    }

    private var end: some View {
        HStack(spacing: 12) {
            Button(action: close) { Text("Close").frame(maxWidth: .infinity) }.buttonStyle(.glass)
            if let next {
                Button { open(next) } label: { Text("Next: \(next.name.name)").lineLimit(1).frame(maxWidth: .infinity) }
                    .buttonStyle(.glassProminent)
                    .foregroundStyle(Color.base)
            }
        }
        .controlSize(.extraLarge)
        .padding()
        .transition(.opacity)
    }
}

private struct Pages: UIViewRepresentable {
    let view: PageScrollView
    func makeUIView(context: Context) -> PageScrollView { view }
    func updateUIView(_ view: PageScrollView, context: Context) {}
}
