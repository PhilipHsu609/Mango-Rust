import SwiftUI

/// An entry being read, and the card it was opened from, which the reader grows out of.
struct Opening: Identifiable {
    let entry: Entry
    let title: Title
    let source: String
    var id: String { source }
}

struct LibraryView: View {
    @Environment(AppModel.self) private var model
    @Namespace private var namespace
    @State private var query = ""
    @State private var found = Found()
    @State private var sheet: Title?
    @State private var opening: Opening?

    var body: some View {
        NavigationStack {
            ScrollView {
                if let problem = model.problem {
                    Label(problem, systemImage: "exclamationmark.triangle")
                        .font(.callout)
                        .foregroundStyle(.red)
                        .padding()
                }
                if query.isEmpty {
                    if !model.continueReading.isEmpty { continueRow }
                    CardGrid { titleCards(model.titles) }
                } else {
                    CardGrid { titleCards(found.titles) }
                    if !found.entries.isEmpty {
                        header("Entries")
                        CardGrid {
                            ForEach(found.entries) { entry in entryCard(entry, source: "found-\(entry.id)") }
                        }
                    }
                }
            }
            .background(Color.base)
            .overlay {
                if model.titles.isEmpty && model.loading { ProgressView() }
                if !query.isEmpty && found.isEmpty && found.query == query { ContentUnavailableView.search(text: query) }
            }
            .navigationTitle("Library")
            .searchable(text: $query, prompt: "Titles and entries")
            .autocorrectionDisabled()
            .refreshable { await model.loadLibrary() }
            .toolbar {
                Menu("Account", systemImage: "person.crop.circle") {
                    Button("Log out", systemImage: "rectangle.portrait.and.arrow.right", action: model.logOut)
                }
            }
        }
        .task { await model.loadLibrary() }
        .task(id: query) {
            guard !query.isEmpty, (try? await Task.sleep(for: .milliseconds(150))) != nil else { return }
            let result = await Found.search(query, in: model.titles)
            if !Task.isCancelled { found = result }
        }
        .sheet(item: $sheet) { title in
            NavigationStack { TitleView(title: title) }
                .presentationDetents([.fraction(0.75), .large])
                .presentationDragIndicator(.visible)
                .presentationBackground(Color.base)
        }
        .fullScreenCover(item: $opening) { opening in
            ReaderView(opening: opening).navigationTransition(.zoom(sourceID: opening.source, in: namespace))
        }
    }

    private var continueRow: some View {
        VStack(alignment: .leading, spacing: 0) {
            header("Continue reading")
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: 12) {
                    ForEach(model.continueReading) { entry in
                        entryCard(entry, source: "continue-\(entry.id)").frame(width: 120)
                    }
                }
                .padding(.horizontal)
            }
            header("All titles")
        }
    }

    private func header(_ text: String) -> some View {
        Text(text)
            .font(.title3.bold())
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal)
            .padding(.vertical, 10)
    }

    private func titleCards(_ titles: [Title]) -> some View {
        ForEach(titles) { title in
            let source = "title-\(title.id)"
            Button {
                if let entry = title.onlyEntry, entry.errMsg == nil {
                    opening = Opening(entry: entry, title: title, source: source)
                } else {
                    sheet = title
                }
            } label: {
                TitleCard(title: title)
            }
            .buttonStyle(.plain)
            .matchedTransitionSource(id: source, in: namespace)
        }
    }

    @ViewBuilder private func entryCard(_ entry: Entry, source: String) -> some View {
        if let title = model.titlesByID[entry.titleId] {
            Button { opening = Opening(entry: entry, title: title, source: source) } label: {
                EntryCard(entry: entry, detail: title.displayName)
            }
            .buttonStyle(.plain)
            .disabled(entry.errMsg != nil)
            .matchedTransitionSource(id: source, in: namespace)
        }
    }
}

struct Found: Sendable {
    var query = ""
    var titles: [Title] = []
    var entries: [Entry] = []
    var isEmpty: Bool { titles.isEmpty && entries.isEmpty }

    /// Not on the main thread: there are thousands of names.
    static func search(_ query: String, in titles: [Title]) async -> Found {
        let all = titles.flatMap(\.tree)
        return Found(
            query: query,
            titles: all.filter { $0.displayName.localizedStandardContains(query) },
            entries: Array(all.lazy.flatMap(\.entries).filter { $0.displayName.localizedStandardContains(query) }.prefix(60))
        )
    }
}

/// The titles and entries inside a title, as a sheet over the library.
struct TitleView: View {
    @Environment(AppModel.self) private var model
    @Namespace private var namespace
    let title: Title
    @State private var opening: Opening?

    var body: some View {
        ScrollView {
            CardGrid {
                ForEach(title.titles) { inner in
                    NavigationLink { TitleView(title: inner) } label: { TitleCard(title: inner) }
                        .buttonStyle(.plain)
                }
                ForEach(title.entries) { entry in
                    Button { opening = Opening(entry: entry, title: title, source: entry.id) } label: {
                        EntryCard(entry: entry, detail: entry.name.labels.first)
                    }
                    .buttonStyle(.plain)
                    .disabled(entry.errMsg != nil)
                    .matchedTransitionSource(id: entry.id, in: namespace)
                }
            }
            .padding(.top, 8)
        }
        .background(Color.base)
        .navigationTitle(title.displayName)
        .navigationSubtitle(summary)
        .navigationBarTitleDisplayMode(.inline)
        .fullScreenCover(item: $opening) { opening in
            ReaderView(opening: opening).navigationTransition(.zoom(sourceID: opening.source, in: namespace))
        }
    }

    private var summary: String {
        let read = title.entries.count { model.progress[$0.id] ?? 0 >= 1 }
        return "\(title.entries.count) entries" + (read > 0 ? " · \(read) read" : "")
    }
}

struct CardGrid<Cards: View>: View {
    @ViewBuilder let cards: Cards

    var body: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 104), spacing: 10, alignment: .top)], spacing: 16) { cards }
            .padding(.horizontal, 12)
    }
}

struct TitleCard: View {
    @Environment(AppModel.self) private var model
    let title: Title

    var body: some View {
        if let entry = title.onlyEntry {
            Card(cover: title.coverUrl, name: title.displayName, progress: model.progress[entry.id] ?? 0)
        } else {
            Card(cover: title.coverUrl, name: title.displayName, count: title.entries.count + title.titles.count)
        }
    }
}

struct EntryCard: View {
    @Environment(AppModel.self) private var model
    let entry: Entry
    let detail: String?

    var body: some View {
        Card(
            cover: entry.coverUrl, name: entry.name.name,
            detail: entry.errMsg == nil ? detail : "Cannot be read",
            progress: model.progress[entry.id] ?? 0
        )
    }
}

private struct Card: View {
    let cover: String
    let name: String
    var detail: String?
    var progress = 0.0
    var count: Int?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Cover(path: cover)
                .overlay(alignment: .bottomTrailing) {
                    if let count {
                        Text("\(count)")
                            .font(.caption2.bold())
                            .padding(.horizontal, 7).padding(.vertical, 2)
                            .background(.black.opacity(0.7), in: .capsule)
                            .padding(6)
                    }
                }
                .overlay(alignment: .topTrailing) {
                    if progress >= 1 {
                        Image(systemName: "checkmark.circle.fill")
                            .foregroundStyle(Color.base, Color.accent)
                            .padding(6)
                    }
                }
                .overlay(alignment: .bottom) {
                    if progress > 0 && progress < 1 {
                        GeometryReader { space in
                            Color.black.opacity(0.6)
                            Color.accent.frame(width: space.size.width * progress)
                        }
                        .frame(height: 4)
                    }
                }
                .clipShape(.rect(cornerRadius: 8))
            Text(name).font(.footnote).lineLimit(2)
            if let detail { Text(detail).font(.caption2).foregroundStyle(.secondary).lineLimit(1) }
        }
        .contentShape(.rect)
        .accessibilityElement(children: .combine)
        .accessibilityValue(progress >= 1 ? "Read" : progress > 0 ? "\(Int(progress * 100)) percent read" : "")
    }
}
