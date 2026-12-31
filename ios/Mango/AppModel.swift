import Foundation
import Observation

/// The server, the login and the library, shared by all screens.
@MainActor @Observable
final class AppModel {
    private(set) var server: Server?
    private(set) var titles: [Title] = []
    private(set) var continueReading: [Entry] = []
    /// How far each entry has been read, 0 to 1.
    private(set) var progress: [Entry.ID: Double] = [:]
    /// Every title, also those inside others.
    private(set) var titlesByID: [Title.ID: Title] = [:]
    private(set) var loading = false
    var problem: String?

    private static let addressKey = "server"
    /// The last library, shown at once while the current one loads.
    private static let stored = URL.cachesDirectory.appending(path: "library.json")

    var lastAddress: String { UserDefaults.standard.string(forKey: Self.addressKey) ?? "" }

    init() {
        guard !lastAddress.isEmpty, let known = Server(typed: lastAddress),
              HTTPCookieStorage.shared.cookies(for: known.address)?.isEmpty == false else { return }
        server = known
    }

    func logIn(address: String, username: String, password: String) async throws {
        guard let server = Server(typed: address) else {
            throw ServerError.refused("This is not a valid address.")
        }
        try await server.logIn(username: username, password: password)
        UserDefaults.standard.set(server.address.absoluteString, forKey: Self.addressKey)
        self.server = server
    }

    func logOut() {
        server?.logOut()
        server = nil
        titles = []
        continueReading = []
        progress = [:]
        titlesByID = [:]
        try? FileManager.default.removeItem(at: Self.stored)
    }

    func loadLibrary() async {
        guard let server, !loading else { return }
        loading = true
        defer { loading = false }
        if titles.isEmpty, let data = try? Data(contentsOf: Self.stored) { try? await show(data) }
        do {
            let data = try await server.library()
            try await show(data)
            try? data.write(to: Self.stored)
            continueReading = try await server.continueReading()
            problem = nil
        } catch ServerError.loggedOut {
            logOut()
        } catch is CancellationError {
        } catch let error as URLError where error.code == .cancelled {
        } catch {
            problem = error.localizedDescription
        }
    }

    /// Loads only what reading changes.
    func refreshContinueReading() async {
        if let entries = try? await server?.continueReading() { continueReading = entries }
    }

    func setProgress(_ entry: Entry, page: Int) {
        progress[entry.id] = Double(page) / Double(max(entry.pages, 1))
    }

    private func show(_ data: Data) async throws {
        let library = try await Server.decode(Library.self, from: data)
        let all = library.titles.flatMap(\.tree)
        titlesByID = Dictionary(all.map { ($0.id, $0) }) { first, _ in first }
        progress = Dictionary(all.flatMap { title in
            zip(title.entries, title.entryPercentages ?? []).map { ($0.id, $1 ?? 0) }
        }) { first, _ in first }
        titles = library.titles
    }
}
