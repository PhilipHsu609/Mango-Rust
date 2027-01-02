import Foundation

enum ServerError: LocalizedError {
    case loggedOut
    case refused(String)

    var errorDescription: String? {
        switch self {
        case .loggedOut: "You are logged out."
        case .refused(let reason): reason
        }
    }
}

/// Talks to one Mango server. The login is a cookie, which iOS keeps for the app;
/// the password is never stored.
struct Server: Sendable {
    /// Always ends in a slash, so that paths are added to it.
    let address: URL

    private static let session: URLSession = {
        let configuration = URLSessionConfiguration.default
        // Pages and covers. The server says how long each may be kept.
        configuration.urlCache = URLCache(memoryCapacity: 32 << 20, diskCapacity: 2 << 30)
        return URLSession(configuration: configuration)
    }()

    private static let decoder: JSONDecoder = {
        let decoder = JSONDecoder()
        decoder.keyDecodingStrategy = .convertFromSnakeCase
        return decoder
    }()

    /// Accepts what people type: `mango.example.com`, `http://192.168.1.2:9000/`.
    init?(typed: String) {
        var text = typed.trimmingCharacters(in: .whitespacesAndNewlines)
        if !text.contains("://") { text = "https://" + text }
        if !text.hasSuffix("/") { text += "/" }
        guard let url = URL(string: text), url.host() != nil, ["http", "https"].contains(url.scheme) else { return nil }
        address = url
    }

    func url(_ path: String) -> URL? { URL(string: path, relativeTo: address)?.absoluteURL }

    /// `preview` asks for a small picture of the page.
    func pageURL(_ entry: Entry, _ page: Int, preview: Bool = false) -> URL? {
        url("api/page/\(entry.titleId)/\(entry.id)/\(page)\(preview ? "?preview" : "")")
    }

    // MARK: Login

    func logIn(username: String, password: String) async throws {
        do {
            try await send("POST", "api/login", json: ["username": username, "password": password])
        } catch let failure as Failure {
            switch failure.status {
            case 403: throw ServerError.refused("Wrong username or password.")
            case 429: throw ServerError.refused(failure.reason ?? "Too many wrong passwords. Try again later.")
            default: throw ServerError.refused("This does not look like a Mango server.")
            }
        }
    }

    func logOut() {
        HTTPCookieStorage.shared.cookies(for: address)?.forEach(HTTPCookieStorage.shared.deleteCookie)
    }

    /// Unknown without a connection.
    func isAdmin() async -> Bool? {
        do {
            try await send("GET", "api/admin/scan_progress")
            return true
        } catch let failure as Failure where failure.status == 403 {
            return false
        } catch {
            return nil
        }
    }

    func changePassword(from current: String, to new: String) async throws {
        try await send("POST", "api/user/change-password", json: ["current_password": current, "new_password": new])
    }

    func logOutOtherDevices() async throws { try await send("POST", "api/user/logout-other-devices") }

    // MARK: Library

    /// Undecoded, to be stored for the next start.
    func library() async throws -> Data { try await send("GET", "api/library?percentage=1") }

    /// A title with its contents in the user's order for this title.
    func title(_ id: Title.ID) async throws -> Title { try await get("api/book/\(id)?percentage=1") }

    func tagTitles() async throws -> [String: [Title.ID]] {
        // Not with the usual decoder: it would change tags with an underscore.
        struct Answer: Decodable { let tags: [String: [Title.ID]] }
        return try JSONDecoder().decode(Answer.self, from: await send("GET", "api/tag_titles")).tags
    }

    func lastRead() async throws -> [Entry.ID: Int] {
        struct Answer: Decodable { let lastRead: [Entry.ID: Int] }
        let answer: Answer = try await get("api/library/last_read")
        return answer.lastRead
    }

    func recentlyAdded() async throws -> [Recent] {
        struct Answer: Decodable { let items: [Recent] }
        let answer: Answer = try await get("api/library/recently_added")
        return answer.items
    }

    func sortOrder(of title: Title.ID?) async throws -> SortOrder {
        try await get("api/sort_opt" + Self.query(["tid": title]))
    }

    func setSortOrder(_ order: SortOrder, of title: Title.ID?) async throws {
        struct Update: Encodable { let tid: String?, sort: String, ascend: Bool }
        try await send("PUT", "api/sort_opt", json: Update(tid: title, sort: order.method, ascend: order.ascend))
    }

    // MARK: Reading

    func pageSizes(_ entry: Entry) async throws -> [PageSize] {
        struct Answer: Decodable { let dimensions: [PageSize] }
        let answer: Answer = try await get("api/dimensions/\(entry.titleId)/\(entry.id)")
        return answer.dimensions
    }

    func saveProgress(_ entry: Entry, page: Int) async throws {
        try await send("PUT", "api/progress/\(entry.titleId)/\(page)" + Self.query(["eid": entry.id]))
    }

    /// Marks these entries of a title, or all of them.
    func mark(_ entries: [Entry.ID]?, of title: Title.ID, read: Bool) async throws {
        if let entries {
            try await send("PUT", "api/bulk_progress/\(read ? "read" : "unread")/\(title)", json: ["ids": entries])
        } else {
            try await send("PUT", "api/progress/\(title)/\(read ? 1 : 0)")
        }
    }

    // MARK: Editing

    func addTag(_ tag: String, to title: Title.ID) async throws {
        try await send("PUT", "api/admin/tags/\(title)/\(Self.escape(tag))")
    }

    func removeTag(_ tag: String, from title: Title.ID) async throws {
        try await send("DELETE", "api/admin/tags/\(title)/\(Self.escape(tag))")
    }

    func rename(title: Title.ID, entry: Entry.ID?, to name: String) async throws {
        try await send("PUT", "api/admin/display_name/\(title)/\(Self.escape(name))" + Self.query(["eid": entry]))
    }

    /// Without a name, the file name is used for sorting again.
    func setSortName(title: Title.ID, entry: Entry.ID?, to name: String?) async throws {
        try await send("PUT", "api/admin/sort_title/\(title)" + Self.query(["eid": entry, "name": name]))
    }

    func setCover(title: Title.ID, entry: Entry.ID?, jpeg: Data) async throws {
        let boundary = UUID().uuidString
        var body = Data("--\(boundary)\r\nContent-Disposition: form-data; name=\"file\"; filename=\"cover.jpg\"\r\nContent-Type: image/jpeg\r\n\r\n".utf8)
        body += jpeg
        body += Data("\r\n--\(boundary)--\r\n".utf8)
        try await send(
            "POST", "api/admin/upload/cover" + Self.query(["tid": title, "eid": entry]),
            body: body, type: "multipart/form-data; boundary=\(boundary)"
        )
    }

    func deletePreview(_ entry: Entry) async throws -> DeletePreview {
        try await get("api/admin/entry-delete/\(entry.titleId)/\(entry.id)")
    }

    /// Returns what went wrong after the file was deleted.
    func delete(_ entry: Entry, confirming preview: DeletePreview) async throws -> [String] {
        struct Answer: Decodable { let warnings: [String] }
        let answer: Answer = try await get(
            "api/admin/entry-delete/\(entry.titleId)/\(entry.id)"
                + Self.query(["size": "\(preview.sizeBytes)", "mtime_ns": preview.mtimeNs]),
            method: "DELETE", timeout: 600
        )
        return answer.warnings
    }

    /// Without entries, where all of the title belongs.
    func moveSuggestions(_ entries: [Entry]?, of title: Title.ID) async throws -> MoveSuggestions {
        try await get("api/admin/move/\(title)" + Self.query(["entries": entries?.map(\.id).joined(separator: ",")]))
    }

    /// Without entries, all of the title is moved. `folder` is created if it does not exist.
    func move(_ entries: [Entry]?, of title: Title.ID, to destination: Destination) async throws -> MoveResult {
        struct Body: Encodable {
            let entries: [Entry.ID]?
            var title: Title.ID?
            var newFolder: String?
            enum CodingKeys: String, CodingKey { case entries, title, newFolder = "new_folder" }
        }
        var body = Body(entries: entries?.map(\.id))
        switch destination {
        case .title(let id, _): body.title = id
        case .newFolder(let name): body.newFolder = name
        }
        let answer = try await send(
            "POST", "api/admin/move/\(title)", body: JSONEncoder().encode(body), type: "application/json", timeout: 600
        )
        return try await Self.decode(MoveResult.self, from: answer)
    }

    // MARK: Administration

    struct ScanProgress: Decodable { let scanning: Bool, completed: Int, total: Int }
    struct ScanResult: Decodable { let titles: Int, milliseconds: Double }
    struct ThumbnailProgress: Decodable { let running: Bool, progress: Double }

    /// A first scan reads every file, which takes minutes.
    func scan() async throws -> ScanResult { try await get("api/admin/scan", method: "POST", timeout: 3600) }
    func scanProgress() async throws -> ScanProgress { try await get("api/admin/scan_progress") }
    func generateThumbnails() async throws { try await send("POST", "api/admin/generate_thumbnails") }
    func thumbnailProgress() async throws -> ThumbnailProgress { try await get("api/admin/thumbnail_progress") }
    func storage() async throws -> StorageReport? { try await get("api/admin/storage") }

    func missingItems() async throws -> (titles: [MissingItem], entries: [MissingItem]) {
        struct Titles: Decodable { let titles: [MissingItem]? }
        struct Entries: Decodable { let entries: [MissingItem]? }
        let titles: Titles = try await get("api/admin/titles/missing")
        let entries: Entries = try await get("api/admin/entries/missing")
        return (titles.titles ?? [], entries.entries ?? [])
    }

    /// `kind` is `titles` or `entries`. Without an ID, all of them.
    func removeMissing(_ kind: String, id: String? = nil) async throws {
        try await send("DELETE", "api/admin/\(kind)/missing" + (id.map { "/" + Self.escape($0) } ?? ""))
    }

    func users() async throws -> [User] { try await get("api/admin/users") }

    private struct Account: Encodable {
        var username: String?
        let password: String?
        let isAdmin: Bool
        enum CodingKeys: String, CodingKey { case username, password, isAdmin = "is_admin" }
    }

    func createUser(_ name: String, password: String, isAdmin: Bool) async throws {
        try await send("POST", "api/admin/users", json: Account(username: name, password: password, isAdmin: isAdmin))
    }

    /// Without a password, the current one stays.
    func updateUser(_ name: String, password: String?, isAdmin: Bool) async throws {
        try await send("PATCH", "api/admin/users/\(Self.escape(name))", json: Account(password: password, isAdmin: isAdmin))
    }

    func deleteUser(_ name: String) async throws { try await send("DELETE", "api/admin/users/\(Self.escape(name))") }

    // MARK: Requests

    /// A page or cover, from the server, the cache, or a downloaded file.
    func data(_ url: URL) async throws -> Data {
        if url.isFileURL { return try Data(contentsOf: url) }
        let (data, response) = try await Self.session.data(from: url)
        try Self.check(response, data)
        return data
    }

    /// Straight to a temporary file, without keeping a second copy in the cache.
    func download(_ url: URL) async throws -> URL {
        let (file, response) = try await Self.session.download(from: url)
        try Self.check(response, Data())
        return file
    }

    static func decode<T: Decodable>(_ type: T.Type, from data: Data) async throws -> T {
        try decoder.decode(type, from: data)
    }

    private func get<T: Decodable>(_ path: String, method: String = "GET", timeout: TimeInterval = 30) async throws -> T {
        try await Self.decode(T.self, from: send(method, path, timeout: timeout))
    }

    @discardableResult
    private func send(_ method: String, _ path: String, json: some Encodable) async throws -> Data {
        try await send(method, path, body: JSONEncoder().encode(json), type: "application/json")
    }

    @discardableResult
    private func send(
        _ method: String, _ path: String, body: Data? = nil, type: String? = nil, timeout: TimeInterval = 30
    ) async throws -> Data {
        guard let url = url(path) else { throw URLError(.badURL) }
        var request = URLRequest(url: url, timeoutInterval: timeout)
        request.httpMethod = method
        request.httpBody = body
        if let type { request.setValue(type, forHTTPHeaderField: "Content-Type") }
        // What was read or changed elsewhere has to show.
        request.cachePolicy = .reloadIgnoringLocalCacheData
        let (data, response) = try await Self.session.data(for: request)
        try Self.check(response, data)
        // Mango reports most failures as `{"success": false}` with status 200.
        if let outcome = try? Self.decoder.decode(Outcome.self, from: data), outcome.success == false {
            throw ServerError.refused(outcome.error ?? "The server refused.")
        }
        return data
    }

    private struct Outcome: Decodable {
        let success: Bool?
        let error: String?
    }

    /// An answer with an error status.
    private struct Failure: LocalizedError {
        let status: Int
        let reason: String?
        var errorDescription: String? { reason ?? "The server answered with error \(status)." }
    }

    private static func check(_ response: URLResponse, _ data: Data) throws {
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        if status == 401 { throw ServerError.loggedOut }
        guard !(200..<300).contains(status) else { return }
        var reason = (try? decoder.decode(Outcome.self, from: data))?.error
        // Some answers are plain text; proxies answer with a page.
        if reason == nil, status < 500, data.count < 200, let text = String(data: data, encoding: .utf8), !text.isEmpty, !text.hasPrefix("<") {
            reason = text
        }
        throw Failure(status: status, reason: reason)
    }

    private static let plain = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-._~")

    /// For one part of a path or query, also when it contains a slash.
    static func escape(_ text: String) -> String { text.addingPercentEncoding(withAllowedCharacters: plain) ?? "" }

    private static func query(_ values: KeyValuePairs<String, String?>) -> String {
        let set = values.compactMap { name, value in value.map { "\(name)=\(escape($0))" } }
        return set.isEmpty ? "" : "?" + set.joined(separator: "&")
    }
}
