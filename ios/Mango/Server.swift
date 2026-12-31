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
        configuration.timeoutIntervalForRequest = 30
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

    func url(_ path: String) -> URL? { URL(string: path, relativeTo: address) }

    func pageURL(_ entry: Entry, _ page: Int) -> URL? { url("api/page/\(entry.titleId)/\(entry.id)/\(page)") }

    func data(_ url: URL) async throws -> Data {
        try await Self.send(URLRequest(url: url))
    }

    func logIn(username: String, password: String) async throws {
        var request = URLRequest(url: address.appending(path: "api/login"))
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = try JSONEncoder().encode(["username": username, "password": password])
        let (data, response) = try await Self.session.data(for: request)
        switch (response as? HTTPURLResponse)?.statusCode {
        case 200: return
        case 403: throw ServerError.refused("Wrong username or password.")
        default: throw ServerError.refused(Self.reason(data) ?? "This does not look like a Mango server.")
        }
    }

    func logOut() {
        HTTPCookieStorage.shared.cookies(for: address)?.forEach(HTTPCookieStorage.shared.deleteCookie)
    }

    func library() async throws -> Data { try await get("api/library?percentage=1") }

    static func decode<T: Decodable>(_ type: T.Type, from data: Data) async throws -> T {
        try decoder.decode(type, from: data)
    }

    func continueReading() async throws -> [Entry] {
        try await Self.decode(ContinueReading.self, from: get("api/library/continue_reading")).entries
    }

    func pageSizes(_ entry: Entry) async throws -> [PageSize] {
        try await Self.decode(Dimensions.self, from: get("api/dimensions/\(entry.titleId)/\(entry.id)")).dimensions
    }

    func saveProgress(_ entry: Entry, page: Int) async throws {
        var request = URLRequest(url: address.appending(path: "api/progress/\(entry.titleId)/\(page)")
            .appending(queryItems: [URLQueryItem(name: "eid", value: entry.id)]))
        request.httpMethod = "PUT"
        try Self.check(try await Self.send(request))
    }

    private func get(_ path: String) async throws -> Data {
        guard let url = url(path) else { throw URLError(.badURL) }
        let data = try await Self.send(URLRequest(url: url))
        try Self.check(data)
        return data
    }

    private static func send(_ request: URLRequest) async throws -> Data {
        let (data, response) = try await session.data(for: request)
        switch (response as? HTTPURLResponse)?.statusCode ?? 0 {
        case 200..<300: return data
        case 401: throw ServerError.loggedOut
        case let status: throw ServerError.refused(reason(data) ?? "The server answered with error \(status).")
        }
    }

    private struct Outcome: Decodable {
        let success: Bool?
        let error: String?
    }

    /// Mango reports most failures as `{"success": false}` with status 200.
    private static func check(_ data: Data) throws {
        let outcome = try decoder.decode(Outcome.self, from: data)
        if outcome.success == false { throw ServerError.refused(outcome.error ?? "The server refused.") }
    }

    private static func reason(_ data: Data) -> String? { try? decoder.decode(Outcome.self, from: data).error }
}
