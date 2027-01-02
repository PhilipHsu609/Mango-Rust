import SwiftUI

/// Entries kept on the phone, one folder each, with one file per page.
@MainActor @Observable
final class Downloads {
    struct Book: Codable, Identifiable {
        let entry: Entry
        let titleName: String
        /// Empty until the server was asked.
        var sizes: [PageSize] = []
        var id: Entry.ID { entry.id }
        /// All pages and the cover.
        var files: Int { entry.pages + 1 }
    }

    private(set) var books: [Book] = []
    /// How many files of each book are there.
    private(set) var done: [Entry.ID: Int] = [:]
    /// Why downloading stopped. Tried again when the library loads.
    private(set) var problem: String?
    @ObservationIgnored private var running: Task<Void, Never>?

    private let root: URL

    init(root: URL = .applicationSupportDirectory.appending(path: "Downloads")) {
        self.root = root
        let files = FileManager.default
        for folder in (try? files.contentsOfDirectory(at: root, includingPropertiesForKeys: nil)) ?? [] {
            guard let data = try? Data(contentsOf: folder.appending(path: "book.json")),
                  let book = try? JSONDecoder().decode(Book.self, from: data) else { continue }
            books.append(book)
            done[book.id] = ((try? files.contentsOfDirectory(atPath: folder.path(percentEncoded: false)))?.count ?? 1) - 1
        }
        books.sort { ($0.titleName, $0.entry.sortTitle) < ($1.titleName, $1.entry.sortTitle) }
    }

    func contains(_ id: Entry.ID) -> Bool { done[id] != nil }
    func isComplete(_ book: Book) -> Bool { done[book.id] ?? 0 >= book.files }

    /// The page sizes, if the entry is here and still the same as in the library.
    func sizes(of entry: Entry) -> [PageSize]? {
        books.first { $0.id == entry.id && $0.sizes.count == entry.pages && !$0.sizes.isEmpty }?.sizes
    }

    /// Page 0 is the cover.
    func file(_ id: Entry.ID, page: Int) -> URL? {
        guard contains(id) else { return nil }
        let file = root.appending(path: "\(id)/\(page)")
        return FileManager.default.fileExists(atPath: file.path(percentEncoded: false)) ? file : nil
    }

    func add(_ entries: [Entry], of titleName: String, from server: Server?) {
        for entry in entries where !contains(entry.id) && entry.errMsg == nil {
            let book = Book(entry: entry, titleName: titleName)
            guard store(book) else { return }
            books.append(book)
            done[entry.id] = 0
        }
        if let server { start(from: server) }
    }

    func remove(_ id: Entry.ID, server: Server?) {
        stop()
        books.removeAll { $0.id == id }
        done[id] = nil
        try? FileManager.default.removeItem(at: root.appending(path: id))
        if let server { start(from: server) }
    }

    func removeAll() {
        stop()
        books = []
        done = [:]
        try? FileManager.default.removeItem(at: root)
    }

    private func stop() {
        running?.cancel()
        running = nil
    }

    private func store(_ book: Book) -> Bool {
        do {
            let folder = root.appending(path: book.id)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            // The server has these files, so they need no backup.
            var values = URLResourceValues()
            values.isExcludedFromBackup = true
            var root = root
            try root.setResourceValues(values)
            try JSONEncoder().encode(book).write(to: folder.appending(path: "book.json"), options: .atomic)
            return true
        } catch {
            problem = error.localizedDescription
            return false
        }
    }

    /// Continues with whatever is missing. iOS gives the app about half a minute to go
    /// on after it was left; the rest follows the next time it is opened.
    func start(from server: Server) {
        guard running == nil, books.contains(where: { !isComplete($0) }) else { return }
        problem = nil
        running = Task {
            let background = UIApplication.shared.beginBackgroundTask()
            defer { UIApplication.shared.endBackgroundTask(background) }
            do {
                while let book = books.first(where: { !isComplete($0) }) { try await load(book, from: server) }
            } catch {
                // Stopped on purpose: a new round may be running already.
                if Task.isCancelled { return }
                problem = error.localizedDescription
            }
            running = nil
        }
    }

    private func load(_ book: Book, from server: Server) async throws {
        if book.sizes.isEmpty, let index = books.firstIndex(where: { $0.id == book.id }) {
            let sizes = try await server.pageSizes(book.entry)
            try Task.checkCancellation()
            guard sizes.count == book.entry.pages else {
                throw ServerError.refused("“\(book.entry.name)” has changed on the server. Remove it and download it again.")
            }
            books[index].sizes = sizes
            guard store(books[index]) else { throw CocoaError(.fileWriteUnknown) }
        }
        let folder = root.appending(path: book.id)
        var missing = (0...book.entry.pages).filter { file(book.id, page: $0) == nil }.makeIterator()
        try await withThrowingTaskGroup(of: Void.self) { group in
            func next() {
                guard let page = missing.next() else { return }
                let url = page == 0 ? server.url(book.entry.coverUrl) : server.pageURL(book.entry, page)
                group.addTask {
                    guard let url else { throw URLError(.badURL) }
                    let file = try await server.download(url)
                    try Task.checkCancellation()
                    try FileManager.default.moveItem(at: file, to: folder.appending(path: "\(page)"))
                }
            }
            for _ in 0..<4 { next() }
            while try await group.next() != nil {
                try Task.checkCancellation()
                done[book.id, default: 0] += 1
                next()
            }
        }
        // Nothing is missing now, whatever was counted before.
        done[book.id] = book.files
    }

    func size() async -> Int64 { await Self.size(of: root) }

    private nonisolated static func size(of folder: URL) async -> Int64 {
        let files = FileManager.default.enumerator(at: folder, includingPropertiesForKeys: [.fileSizeKey])
        var total: Int64 = 0
        while let file = files?.nextObject() as? URL {
            total += Int64((try? file.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0)
        }
        return total
    }
}
