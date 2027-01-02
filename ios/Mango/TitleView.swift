import SwiftUI

/// A title over the screen it was opened from. Pulled up, it fills the screen.
struct TitleSheet: View {
    let title: Title

    var body: some View {
        NavigationStack { TitleView(title: title) }
            .presentationDetents([.fraction(0.75), .large])
            .presentationDragIndicator(.visible)
            .presentationBackground(Color.base)
    }
}

/// The titles and entries inside a title.
struct TitleView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    private let id: Title.ID
    /// In the order chosen for this title, which only the server knows.
    @State private var title: Title
    /// The chosen entries, while choosing.
    @State private var chosen: Set<Entry.ID>?
    @State private var problem: String?

    init(title: Title) {
        id = title.id
        _title = State(initialValue: title)
    }

    var body: some View {
        ScrollView {
            ConnectionNotice()
            tags
            CardGrid {
                ForEach(title.titles) { inner in
                    NavigationLink { TitleView(title: inner) } label: { TitleCard(title: inner) }
                        .buttonStyle(.plain)
                        .disabled(chosen != nil)
                }
                ForEach(title.entries) { entry in
                    if chosen == nil {
                        EntryButton(entry: entry, title: title, detail: entry.detail)
                    } else {
                        choice(entry)
                    }
                }
            }
            .padding(.vertical, 8)
        }
        .background(Color.base)
        .navigationTitle(title.displayName)
        .navigationSubtitle(summary)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { toolbar }
        .task(id: model.version) {
            if let current = try? await model.server?.title(id) {
                title = current
            } else if let known = model.titlesByID[id] {
                if !model.offline { title = known }
            } else if !model.titles.isEmpty {
                // Its last entry was deleted.
                dismiss()
            }
        }
        .alert(for: $problem)
        .browsing(title: id)
    }

    private var summary: String {
        let read = title.entries.count { model.progress[$0.id] ?? 0 >= 1 }
        return title.summary + (read > 0 ? " · \(read) read" : "")
    }

    @ViewBuilder private var tags: some View {
        let tags = model.tags(of: id)
        if !tags.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack {
                    ForEach(tags, id: \.self) { tag in
                        NavigationLink { TagView(tag: tag) } label: { TagLabel(tag: tag) }.buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 12)
            }
        }
    }

    private func choice(_ entry: Entry) -> some View {
        let isChosen = chosen?.contains(entry.id) == true
        return Button {
            if isChosen { chosen?.remove(entry.id) } else { chosen?.insert(entry.id) }
        } label: {
            EntryCard(entry: entry, detail: entry.detail)
                .opacity(isChosen ? 1 : 0.5)
                .overlay(alignment: .topLeading) {
                    Image(systemName: isChosen ? "checkmark.circle.fill" : "circle")
                        .font(.title2)
                        .foregroundStyle(Color.accent)
                        .padding(6)
                }
        }
        .buttonStyle(.plain)
        .disabled(entry.errMsg != nil)
        .accessibilityAddTraits(isChosen ? .isSelected : [])
    }

    @ToolbarContentBuilder private var toolbar: some ToolbarContent {
        if let chosen {
            ToolbarItem(placement: .cancellationAction) { Button("Done") { self.chosen = nil } }
            ToolbarItemGroup(placement: .bottomBar) {
                Button("All") {
                    let all = Set(title.entries.filter { $0.errMsg == nil }.map(\.id))
                    self.chosen = chosen == all ? [] : all
                }
                Spacer()
                Button("Read") { mark(chosen, read: true) }.disabled(chosen.isEmpty)
                Button("Unread") { mark(chosen, read: false) }.disabled(chosen.isEmpty)
                Button("Download", systemImage: "arrow.down.circle") {
                    model.downloads.add(title.entries.filter { chosen.contains($0.id) }, of: title.displayName, from: model.server)
                    self.chosen = nil
                }
                .disabled(chosen.isEmpty)
            }
        } else {
            ToolbarItemGroup {
                SortMenu(title: id)
                Menu("More", systemImage: "ellipsis") {
                    if !title.entries.isEmpty {
                        Button("Select entries", systemImage: "checkmark.circle.badge.questionmark") { self.chosen = [] }
                    }
                    TitleActions(title: title)
                }
            }
        }
    }

    private func mark(_ entries: Set<Entry.ID>, read: Bool) {
        attempt($problem) {
            try await model.change { try await $0.mark(Array(entries), of: id, read: read) }
            chosen = nil
        }
    }
}

struct TagLabel: View {
    let tag: String
    var count: Int?

    var body: some View {
        HStack(spacing: 6) {
            Text(tag).lineLimit(1)
            if let count { Text("\(count)").foregroundStyle(.secondary) }
        }
        .font(.subheadline)
        .padding(.horizontal, 14)
        .frame(minHeight: 36)
        .background(Color.surface, in: .capsule)
    }
}

/// The titles with a tag.
struct TagView: View {
    @Environment(AppModel.self) private var model
    let tag: String

    var body: some View {
        ScrollView {
            CardGrid {
                ForEach(titles) { TitleButton(title: $0) }
            }
            .padding(.vertical, 8)
        }
        .background(Color.base)
        .navigationTitle(tag)
        .navigationSubtitle(counted(titles.count, "title", "titles"))
        .browsing()
    }

    private var titles: [Title] {
        (model.tags[tag] ?? []).compactMap { model.titlesByID[$0] }
            .sorted { $0.sortTitle.localizedStandardCompare($1.sortTitle) == .orderedAscending }
    }
}

/// The entries with a keyword in their file name.
private struct KeywordView: View {
    @Environment(AppModel.self) private var model
    let keyword: String

    var body: some View {
        ScrollView {
            CardGrid {
                ForEach(entries) { entry in
                    EntryButton(entry: entry, detail: model.titlesByID[entry.titleId]?.displayName)
                }
            }
            .padding(.vertical, 8)
        }
        .background(Color.base)
        .navigationTitle(keyword)
        .navigationSubtitle(counted(entries.count, "entry", "entries"))
        .browsing()
    }

    private var entries: [Entry] {
        model.titles.flatMap(\.tree).flatMap(\.entries).filter { $0.title.contains(keyword) }
    }
}

struct SearchView: View {
    @Environment(AppModel.self) private var model
    @State private var query = ""
    @State private var found = Found()
    @FocusState private var typing: Bool

    var body: some View {
        NavigationStack {
            ScrollView {
                if query.isEmpty {
                    if !model.tags.isEmpty {
                        header("Tags")
                        labels {
                            ForEach(tags, id: \.name) { tag in
                                NavigationLink { TagView(tag: tag.name) } label: { TagLabel(tag: tag.name, count: tag.count) }
                            }
                        }
                    }
                    header("From file names")
                    labels {
                        ForEach(Entry.keywords, id: \.self) { keyword in
                            NavigationLink { KeywordView(keyword: keyword) } label: { TagLabel(tag: keyword) }
                        }
                    }
                } else {
                    if !found.titles.isEmpty {
                        header("Titles")
                        CardGrid { ForEach(found.titles) { TitleButton(title: $0) } }
                    }
                    if !found.entries.isEmpty {
                        header("Entries")
                        CardGrid {
                            ForEach(found.entries) { entry in
                                EntryButton(entry: entry, detail: model.titlesByID[entry.titleId]?.displayName)
                            }
                        }
                    }
                }
            }
            .background(Color.base)
            .overlay {
                if !query.isEmpty && found.isEmpty && found.query == query { ContentUnavailableView.search(text: query) }
            }
            .scrollDismissesKeyboard(.interactively)
            .safeAreaInset(edge: .bottom) { field }
            .navigationTitle("Search")
        }
        .task(id: query) {
            guard !query.isEmpty, (try? await Task.sleep(for: .milliseconds(150))) != nil else { return }
            let result = await Found.search(query, in: model.titles)
            if !Task.isCancelled { found = result }
        }
        .browsing()
    }

    /// The most used first, as on the website.
    private var tags: [(name: String, count: Int)] {
        model.tags.map { ($0.key, $0.value.count) }.sorted { ($1.1, $0.0) < ($0.1, $1.0) }
    }

    /// Not `searchable`: that one rearranges the whole screen when it opens and closes.
    private var field: some View {
        HStack {
            Image(systemName: "magnifyingglass").foregroundStyle(.secondary)
            TextField("Titles and entries", text: $query)
                .focused($typing)
                .submitLabel(.search)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .accessibilityIdentifier("search")
            if typing || !query.isEmpty {
                Button("Clear search", systemImage: "xmark.circle.fill") {
                    query = ""
                    typing = false
                }
                .labelStyle(.iconOnly)
                .foregroundStyle(.secondary)
                .frame(width: 44, height: 44)
                .contentShape(.rect)
            }
        }
        .padding(.leading, 16)
        .padding(.trailing, 4)
        .frame(minHeight: 48)
        .contentShape(.capsule)
        .onTapGesture { typing = true }
        .glassEffect(in: .capsule)
        .padding(.horizontal)
        .padding(.bottom, 8)
    }

    private func labels(@ViewBuilder _ links: () -> some View) -> some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 150), spacing: 8, alignment: .leading)], alignment: .leading, spacing: 8) {
            links()
        }
        .buttonStyle(.plain)
        .padding(.horizontal, 12)
    }

    private func header(_ text: String) -> some View {
        Text(text)
            .font(.title3.bold())
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal)
            .padding(.vertical, 10)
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

struct DownloadsView: View {
    @Environment(AppModel.self) private var model
    @State private var size: Int64 = 0
    @State private var confirming = false

    var body: some View {
        let downloads = model.downloads
        NavigationStack {
            ScrollView {
                ConnectionNotice()
                if let problem = downloads.problem {
                    VStack(alignment: .leading) {
                        Label("Downloading stopped. \(problem)", systemImage: "exclamationmark.triangle").foregroundStyle(Color.problem)
                        Button("Try again") { if let server = model.server { downloads.start(from: server) } }
                    }
                    .font(.footnote)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding()
                }
                CardGrid {
                    ForEach(downloads.books) { book in
                        EntryButton(entry: book.entry, place: "download", detail: book.titleName)
                            .overlay(alignment: .top) {
                                if !downloads.isComplete(book) {
                                    ProgressView(value: Double(downloads.done[book.id] ?? 0), total: Double(book.files))
                                        .progressViewStyle(.circular)
                                        .padding(10)
                                        .background(.black.opacity(0.7), in: .circle)
                                        .padding(.top, 40)
                                }
                            }
                    }
                }
                .padding(.vertical, 8)
            }
            .background(Color.base)
            .overlay {
                if downloads.books.isEmpty {
                    ContentUnavailableView("No downloads", systemImage: "arrow.down.circle", description: Text("Hold a book and choose Download to read it without a connection."))
                }
            }
            .navigationTitle("Downloads")
            .navigationSubtitle(downloads.books.isEmpty ? "" : size.formatted(.byteCount(style: .file)))
            .toolbar {
                if !downloads.books.isEmpty {
                    Button("Remove all", systemImage: "trash") { confirming = true }
                }
            }
            .confirmationDialog("Remove all downloads from this phone?", isPresented: $confirming, titleVisibility: .visible) {
                Button("Remove all", role: .destructive, action: downloads.removeAll)
            }
            .task(id: downloads.done) { size = await downloads.size() }
        }
        .browsing()
    }
}
