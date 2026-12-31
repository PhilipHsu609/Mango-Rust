import SwiftUI

struct HomeView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        NavigationStack {
            ScrollView {
                ConnectionNotice()
                if !model.continueReading.isEmpty {
                    CardRow("Continue reading") {
                        ForEach(model.continueReading) { entry in
                            EntryButton(entry: entry, place: "continue", detail: model.titlesByID[entry.titleId]?.displayName)
                        }
                    }
                }
                if !model.recentlyAdded.isEmpty {
                    CardRow("Recently added") {
                        ForEach(model.recentlyAdded, id: \.item.id) { recent in
                            if recent.count > 1 {
                                if let title = model.titlesByID[recent.item.id] {
                                    TitleButton(title: title, place: "added", detail: "\(recent.count) new entries")
                                }
                            } else if let entry = model.entriesByID[recent.item.id] {
                                EntryButton(entry: entry, place: "added", detail: model.titlesByID[entry.titleId]?.displayName)
                            }
                        }
                    }
                }
                if !model.notStarted.isEmpty {
                    CardRow("Not started yet") {
                        ForEach(model.notStarted) { entry in
                            EntryButton(entry: entry, place: "new", detail: model.titlesByID[entry.titleId]?.displayName)
                        }
                    }
                }
            }
            .background(Color.base)
            .overlay {
                if model.titles.isEmpty {
                    if model.loading {
                        ProgressView()
                    } else {
                        ContentUnavailableView("Nothing here yet", systemImage: "books.vertical", description: Text("Add books to your library, then scan it in Settings."))
                    }
                }
            }
            .navigationTitle("Home")
            .refreshable { await model.loadLibrary(reshuffle: true) }
        }
        .browsing()
    }
}

private struct CardRow<Cards: View>: View {
    let name: String
    let cards: Cards

    init(_ name: String, @ViewBuilder cards: () -> Cards) {
        self.name = name
        self.cards = cards()
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(name).font(.title3.bold()).padding(.horizontal)
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(alignment: .top, spacing: 12) {
                    Group { cards }.frame(width: 120)
                }
                .padding(.horizontal)
            }
        }
        .padding(.bottom, 20)
    }
}

struct LibraryView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        NavigationStack {
            ScrollView {
                ConnectionNotice()
                CardGrid { ForEach(model.titles) { TitleButton(title: $0) } }
            }
            .background(Color.base)
            .overlay { if model.titles.isEmpty && model.loading { ProgressView() } }
            .navigationTitle("Library")
            .refreshable { await model.loadLibrary() }
            .toolbar { SortMenu(title: nil) }
        }
        .browsing()
    }
}

/// Orders the library or a title. The server keeps the choice, also for the website.
struct SortMenu: View {
    @Environment(AppModel.self) private var model
    let title: Title.ID?
    @State private var order: SortOrder?
    @State private var problem: String?

    private var methods: [(id: String, name: String)] {
        [("auto", "Automatic"), ("title", "Name"), ("time_modified", "Date modified")]
            + (title == nil ? [] : [("time_added", "Date added")]) + [("progress", "Progress")]
    }

    var body: some View {
        Menu("Sort", systemImage: "arrow.up.arrow.down") {
            ForEach(methods, id: \.id) { method in
                Button { choose(method.id) } label: {
                    if order?.method == method.id {
                        Label(method.name, systemImage: order?.ascend == true ? "chevron.up" : "chevron.down")
                    } else {
                        Text(method.name)
                    }
                }
            }
        }
        .task(id: model.version) { order = (try? await model.server?.sortOrder(of: title)) ?? order }
        .alert(for: $problem)
    }

    /// Choosing the same again turns the order around.
    private func choose(_ method: String) {
        let next = SortOrder(method: method, ascend: !(order?.method == method && order?.ascend == true))
        attempt($problem) { try await model.change { try await $0.setSortOrder(next, of: title) } }
    }
}
