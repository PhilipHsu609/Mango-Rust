import SwiftUI

/// An entry being read, and the card it was opened from, which the reader grows out of.
struct Opening: Identifiable {
    let entry: Entry
    /// Unknown for downloads whose title has left the library.
    let title: Title?
    let source: String
    var fromStart = false
    var id: String { source }
}

/// What cards open and their menus do, on one screen.
@MainActor @Observable
final class Browsing {
    /// The title this screen shows.
    let title: Title.ID?
    var opening: Opening?
    var sheet: Title?
    /// Shown once the reader has closed.
    var next: Title?
    var editing: Editing?
    var tagging: Title?
    var moving: Moving?
    var deleting: (entry: Entry, preview: DeletePreview)?
    var problem: String?

    init(title: Title.ID? = nil) { self.title = title }
}

private struct CardSpaceKey: EnvironmentKey { static let defaultValue: Namespace.ID? = nil }

extension EnvironmentValues {
    /// Connects cards with the reader they open.
    var cardSpace: Namespace.ID? {
        get { self[CardSpaceKey.self] }
        set { self[CardSpaceKey.self] = newValue }
    }
}

extension View {
    /// Needed around cards: gives them the reader, sheets and menus.
    func browsing(title: Title.ID? = nil) -> some View { modifier(BrowsingScreen(browsing: Browsing(title: title))) }

    @ViewBuilder fileprivate func growsReader(_ source: String, in space: Namespace.ID?) -> some View {
        if let space { matchedTransitionSource(id: source, in: space) } else { self }
    }
}

private struct BrowsingScreen: ViewModifier {
    @Environment(AppModel.self) private var model
    @Namespace private var space
    @State var browsing: Browsing

    func body(content: Content) -> some View {
        content
            .environment(browsing)
            .environment(\.cardSpace, space)
            .fullScreenCover(item: $browsing.opening) {
                if let next = browsing.next { browsing.sheet = next }
                browsing.next = nil
            } content: { opening in
                ReaderView(opening: opening) { title in
                    // Closing is enough where the title is on the screen already.
                    if browsing.title != title.id { browsing.next = title }
                }
                .navigationTransition(.zoom(sourceID: opening.source, in: space))
            }
            .sheet(item: $browsing.sheet) { title in
                TitleSheet(title: title)
            }
            .sheet(item: $browsing.editing) { EditView(target: $0) }
            .sheet(item: $browsing.tagging) { TagEditor(title: $0) }
            .sheet(item: $browsing.moving) { MoveView(moving: $0) }
            .alert(
                "Delete this file?", isPresented: Binding { browsing.deleting != nil } set: { if !$0 { browsing.deleting = nil } },
                presenting: browsing.deleting
            ) { item in
                Button("Delete file", role: .destructive) { delete(item.entry, item.preview) }
                Button("Keep", role: .cancel) {}
            } message: { item in
                Text("“\(item.entry.name)” (\(item.preview.sizeLabel)) is deleted from the server for good. Reading progress of all users is lost."
                    + (item.preview.removesTitle ? " It is the last entry, so the title disappears too." : ""))
            }
            .alert(for: $browsing.problem)
    }

    private func delete(_ entry: Entry, _ preview: DeletePreview) {
        attempt($browsing.problem) {
            do {
                try await model.change { server in
                    let warnings = try await server.delete(entry, confirming: preview)
                    if !warnings.isEmpty { browsing.problem = warnings.joined(separator: "\n") }
                }
                model.downloads.remove(entry.id, server: model.server)
            } catch is URLError {
                throw ServerError.refused("The request did not finish. The file may have been deleted. Refresh the library to check.")
            }
        }
    }
}

// MARK: Buttons

struct EntryButton: View {
    @Environment(AppModel.self) private var model
    @Environment(Browsing.self) private var browsing
    @Environment(\.cardSpace) private var space
    let entry: Entry
    /// The title in its own order, for the next entry.
    var title: Title?
    /// Tells apart cards of the same entry on one screen.
    var place = "entry"
    let detail: String?

    private var source: String { "\(place)-\(entry.id)" }
    private var parent: Title? { title ?? model.titlesByID[entry.titleId] }

    var body: some View {
        Button {
            if let error = entry.errMsg { browsing.problem = "This entry cannot be opened. \(error)" } else { open() }
        } label: {
            EntryCard(entry: entry, detail: detail)
        }
        .buttonStyle(.plain)
        .contextMenu { menu }
        .growsReader(source, in: space)
    }

    private func open(fromStart: Bool = false) {
        browsing.opening = Opening(entry: entry, title: parent, source: source, fromStart: fromStart)
    }

    @ViewBuilder private var menu: some View {
        let progress = model.progress[entry.id] ?? 0
        if entry.errMsg == nil {
            if progress > 0 && progress < 1 {
                Button("Read from the beginning", systemImage: "arrow.counterclockwise") { open(fromStart: true) }
            }
            if progress < 1 {
                Button("Mark as read", systemImage: "checkmark.circle") { mark(read: true) }
            }
            if progress > 0 {
                Button("Mark as unread", systemImage: "circle") { mark(read: false) }
            }
            if model.downloads.contains(entry.id) {
                Button("Remove download", systemImage: "arrow.down.circle.dotted") {
                    model.downloads.remove(entry.id, server: model.server)
                }
            } else {
                Button("Download", systemImage: "arrow.down.circle") {
                    model.downloads.add([entry], of: parent?.displayName ?? entry.titleTitle, from: model.server)
                }
            }
        }
        if let parent, browsing.title != parent.id {
            Button("All in \(parent.displayName)", systemImage: "square.grid.2x2") { browsing.sheet = parent }
        }
        if model.isAdmin {
            Section {
                Button("Name and cover", systemImage: "pencil") { browsing.editing = Editing(entry) }
                if let parent {
                    Button("Move to…", systemImage: "folder") { browsing.moving = Moving(title: parent, entries: [entry]) }
                }
                Button("Delete file…", systemImage: "trash", role: .destructive) {
                    attempt(Bindable(browsing).problem) {
                        guard let server = model.server else { return }
                        browsing.deleting = (entry, try await server.deletePreview(entry))
                    }
                }
            }
        }
    }

    private func mark(read: Bool) { attempt(Bindable(browsing).problem) { try await model.mark(entry, read: read) } }
}

struct TitleButton: View {
    @Environment(AppModel.self) private var model
    @Environment(Browsing.self) private var browsing
    @Environment(\.cardSpace) private var space
    let title: Title
    var place = "title"
    /// Replaces the number of entries.
    var detail: String?

    private var source: String { "\(place)-\(title.id)" }

    var body: some View {
        Button {
            if let entry = title.onlyEntry, entry.errMsg == nil {
                browsing.opening = Opening(entry: entry, title: title, source: source)
            } else {
                browsing.sheet = title
            }
        } label: {
            TitleCard(title: title, detail: detail)
        }
        .buttonStyle(.plain)
        .contextMenu {
            // A single entry opens directly, so its own menu is reached from here.
            Button("Show entries", systemImage: "square.grid.2x2") { browsing.sheet = title }
            TitleActions(title: title)
        }
        .growsReader(source, in: space)
    }
}

/// Actions on a whole title, in menus.
struct TitleActions: View {
    @Environment(AppModel.self) private var model
    @Environment(Browsing.self) private var browsing
    let title: Title

    var body: some View {
        Button("Mark all as read", systemImage: "checkmark.circle") { mark(read: true) }
        Button("Mark all as unread", systemImage: "circle") { mark(read: false) }
        Button("Download all", systemImage: "arrow.down.circle") {
            for title in title.tree { model.downloads.add(title.entries, of: title.displayName, from: model.server) }
        }
        if model.isAdmin {
            Section {
                Button("Edit tags", systemImage: "tag") { browsing.tagging = title }
                Button("Name and cover", systemImage: "pencil") { browsing.editing = Editing(title) }
                if !title.entries.isEmpty {
                    Button("Move all entries to…", systemImage: "folder") { browsing.moving = Moving(title: title, entries: nil) }
                }
            }
        }
    }

    private func mark(read: Bool) {
        attempt(Bindable(browsing).problem) {
            try await model.change { try await $0.mark(nil, of: title.id, read: read) }
        }
    }
}

// MARK: Cards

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
    var detail: String?

    var body: some View {
        if let entry = title.onlyEntry {
            Card(cover: Cover(title: title), name: title.displayName, detail: detail,
                 progress: model.progress[entry.id] ?? 0, downloaded: model.downloads.contains(entry.id))
        } else {
            Card(cover: Cover(title: title), name: title.displayName, detail: detail, count: title.entries.count + title.titles.count)
        }
    }
}

struct EntryCard: View {
    @Environment(AppModel.self) private var model
    let entry: Entry
    let detail: String?

    var body: some View {
        Card(
            cover: Cover(entry: entry), name: entry.name,
            detail: entry.errMsg == nil ? detail : "Cannot be read",
            progress: model.progress[entry.id] ?? 0, downloaded: model.downloads.contains(entry.id)
        )
    }
}

private struct Card: View {
    let cover: Cover
    let name: String
    var detail: String?
    var progress = 0.0
    var downloaded = false
    var count: Int?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            cover
                .overlay(alignment: .bottomTrailing) {
                    if let count {
                        Text("\(count)")
                            .font(.caption2.bold())
                            .foregroundStyle(.white)
                            .padding(.horizontal, 7).padding(.vertical, 2)
                            .background(.black.opacity(0.7), in: .capsule)
                            .padding(6)
                    }
                }
                .overlay(alignment: .topLeading) {
                    if downloaded { badge("arrow.down.circle.fill") }
                }
                .overlay(alignment: .topTrailing) {
                    if progress >= 1 { badge("checkmark.circle.fill") }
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

    private func badge(_ image: String) -> some View {
        Image(systemName: image).foregroundStyle(Color.base, Color.accent).padding(6)
    }
}
