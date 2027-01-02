import SwiftUI

/// The server, the login and the library, shared by all screens.
@MainActor @Observable
final class AppModel {
    private(set) var server: Server?
    private(set) var isAdmin = false
    /// The server could not be reached the last time.
    private(set) var offline = false
    private(set) var loading = false
    private(set) var problem: String?
    let downloads = Downloads()

    private(set) var titles: [Title] = []
    /// Every title and entry, also those inside other titles.
    private(set) var titlesByID: [Title.ID: Title] = [:]
    private(set) var entriesByID: [Entry.ID: Entry] = [:]
    private(set) var tags: [String: [Title.ID]] = [:]
    /// How far each entry has been read, 0 to 1.
    private(set) var progress: [Entry.ID: Double] = [:]
    private var lastRead: [Entry.ID: Int] = [:]
    /// Changes when the library was loaded again.
    private(set) var version = 0

    // The rows of the Home screen.
    private(set) var continueReading: [Entry] = []
    private(set) var recentlyAdded: [Recent] = []
    private(set) var notStarted: [Entry] = []

    /// Progress the server does not have yet, for example read without a connection.
    private var unsaved: [Entry.ID: Unsaved] {
        didSet { UserDefaults.standard.set(try? JSONEncoder().encode(unsaved), forKey: Self.unsavedKey) }
    }

    /// Entries whose progress is on its way.
    @ObservationIgnored private var sending: Set<Entry.ID> = []

    private struct Unsaved: Codable {
        let page: Int
        /// What the server had before.
        let base: Int
    }

    private static let addressKey = "server"
    private static let unsavedKey = "unsaved"
    /// The last library, shown at once while the current one loads.
    private static let stored = URL.cachesDirectory.appending(path: "library.json")
    @ObservationIgnored private var running: Task<Void, Never>?

    var lastAddress: String { UserDefaults.standard.string(forKey: Self.addressKey) ?? "" }

    init() {
        unsaved = UserDefaults.standard.data(forKey: Self.unsavedKey)
            .flatMap { try? JSONDecoder().decode([Entry.ID: Unsaved].self, from: $0) } ?? [:]
        guard !lastAddress.isEmpty, let known = Server(typed: lastAddress),
              HTTPCookieStorage.shared.cookies(for: known.address)?.isEmpty == false else { return }
        server = known
    }

    // MARK: Login

    func logIn(address: String, username: String, password: String) async throws {
        guard let server = Server(typed: address) else { throw ServerError.refused("This is not a valid address.") }
        try await server.logIn(username: username, password: password)
        UserDefaults.standard.set(server.address.absoluteString, forKey: Self.addressKey)
        self.server = server
    }

    /// Someone else may log in next, so nothing stays.
    func logOut() {
        forget()
        downloads.removeAll()
        unsaved = [:]
    }

    /// The login has ended. Downloads and unsaved progress wait for the next one.
    private func forget() {
        server?.logOut()
        server = nil
        isAdmin = false
        (titles, titlesByID, entriesByID, tags, progress, lastRead) = ([], [:], [:], [:], [:], [:])
        (continueReading, recentlyAdded, notStarted) = ([], [], [])
        try? FileManager.default.removeItem(at: Self.stored)
    }

    /// Runs a change that needs the server, and shows its result.
    func change(_ work: (Server) async throws -> Void) async throws {
        guard let server else { throw ServerError.loggedOut }
        try await work(server)
        await loadLibrary()
    }

    // MARK: Library

    /// Not cancelled with the view that asked for it. `reshuffle` picks other titles
    /// for "Not started yet".
    func loadLibrary(reshuffle: Bool = false) async {
        await running?.value
        let task = Task { await load(reshuffle: reshuffle) }
        running = task
        await task.value
    }

    private func load(reshuffle: Bool) async {
        guard let server else { return }
        loading = true
        defer { loading = false }
        if titles.isEmpty, let data = try? Data(contentsOf: Self.stored) {
            try? await show(data)
            for (id, item) in unsaved { overlay(id, page: item.page) }
            updateRows()
        }
        async let library = server.library()
        async let times = try? server.lastRead()
        async let tagged = try? server.tagTitles()
        async let recent = try? server.recentlyAdded()
        async let admin = server.isAdmin()
        do {
            let data = try await library
            try await show(data)
            try? data.write(to: Self.stored)
            lastRead = await times ?? lastRead
            tags = await tagged ?? tags
            recentlyAdded = await recent ?? recentlyAdded
            isAdmin = await admin ?? isAdmin
            offline = false
            problem = nil
            await saveUnsaved(to: server)
            if reshuffle { notStarted = [] }
            updateRows()
            version += 1
            downloads.start(from: server)
        } catch ServerError.loggedOut {
            forget()
        } catch is URLError {
            offline = true
            problem = nil
        } catch {
            problem = error.localizedDescription
        }
    }

    private func show(_ data: Data) async throws {
        let library = try await Server.decode(Library.self, from: data)
        let all = library.titles.flatMap(\.tree)
        titlesByID = Dictionary(all.map { ($0.id, $0) }) { first, _ in first }
        entriesByID = Dictionary(all.flatMap(\.entries).map { ($0.id, $0) }) { first, _ in first }
        progress = Dictionary(all.flatMap { title in
            zip(title.entries, title.entryPercentages ?? []).map { ($0.id, $1 ?? 0) }
        }) { first, _ in first }
        titles = library.titles
    }

    /// After loading, and when the reader closes.
    func updateRows() {
        // Entries in the middle, the most recently read first.
        continueReading = Array(
            progress.filter { $0.value > 0 && $0.value < 1 }.keys
                .sorted { (lastRead[$0] ?? 0, $0) > (lastRead[$1] ?? 0, $1) }
                .compactMap { entriesByID[$0] }.prefix(12)
        )
        notStarted = notStarted.compactMap { entriesByID[$0.id] }.filter { progress[$0.id] ?? 0 == 0 }
        guard notStarted.isEmpty else { return }
        for title in titles.shuffled() where notStarted.count < 24 {
            let opened = title.tree.contains { $0.entries.contains { progress[$0.id] ?? 0 > 0 } }
            if !opened, let first = title.entries.first(where: { $0.errMsg == nil }) { notStarted.append(first) }
        }
    }

    func tags(of title: Title.ID) -> [String] { tags.filter { $0.value.contains(title) }.keys.sorted() }

    // MARK: Progress

    private func page(of id: Entry.ID) -> Int {
        Int(((progress[id] ?? 0) * Double(entriesByID[id]?.pages ?? 0)).rounded())
    }

    /// As in the lists of the website.
    func status(of entry: Entry) -> String {
        let page = page(of: entry.id)
        if entry.errMsg != nil { return "Cannot be read" }
        if page > 0 && page >= entry.pages { return "Read" }
        return page > 0 ? "Page \(page) of \(entry.pages)" : counted(entry.pages, "page", "pages")
    }

    private func overlay(_ id: Entry.ID, page: Int) {
        guard let pages = entriesByID[id]?.pages, pages > 0 else { return }
        progress[id] = min(Double(page) / Double(pages), 1)
    }

    /// Shows at once, and reaches the server now or with the next connection.
    func saveProgress(_ entry: Entry, page: Int) async throws {
        unsaved[entry.id] = Unsaved(page: page, base: unsaved[entry.id]?.base ?? self.page(of: entry.id))
        progress[entry.id] = Double(page) / Double(max(entry.pages, 1))
        lastRead[entry.id] = Int(Date.now.timeIntervalSince1970)
        // One at a time: of two on their way, the older one could arrive last and stay.
        guard let server, sending.insert(entry.id).inserted else { return }
        defer { sending.remove(entry.id) }
        // Finishes also when the app is left at this moment.
        let background = UIApplication.shared.beginBackgroundTask()
        defer { UIApplication.shared.endBackgroundTask(background) }
        while let item = unsaved[entry.id] {
            do {
                try await server.saveProgress(entry, page: item.page)
            } catch let error where error is URLError || error is CancellationError {
                return
            } catch {
                unsaved[entry.id] = nil
                throw error
            }
            // Read on meanwhile, so there is a newer page to send.
            let newer = unsaved[entry.id].flatMap { $0.page == item.page ? nil : $0.page }
            unsaved[entry.id] = newer.map { Unsaved(page: $0, base: item.page) }
        }
    }

    /// `progress` holds what the server has now.
    private func saveUnsaved(to server: Server) async {
        for (id, item) in unsaved {
            guard let entry = entriesByID[id] else {
                unsaved[id] = nil
                continue
            }
            // Read further on another device meanwhile: that wins.
            let known = page(of: id)
            guard known == item.base || item.page > known else {
                unsaved[id] = nil
                continue
            }
            try? await saveProgress(entry, page: item.page)
        }
    }

    func mark(_ entry: Entry, read: Bool) async throws {
        try await saveProgress(entry, page: read ? entry.pages : 0)
        updateRows()
    }
}
