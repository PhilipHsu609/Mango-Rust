import SwiftUI

/// Finds out whether a newer version of this app was released. LiveContainer lists
/// versions but does not say when there is a new one.
@MainActor @Observable
final class Update {
    struct Version: Decodable, Sendable {
        let version: String
        let localizedDescription: String?
    }

    static let releases = URL(string: "https://github.com/PhilipHsu609/Mango-Rust/releases/latest")!
    static let installed = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? ""

    private(set) var available: Version?

    /// Without a connection, the next start tries again.
    func check() async {
        // The tests bring their own source.
        let source = UserDefaults.standard.string(forKey: "updateSource").flatMap(URL.init)
            ?? Self.releases.appending(path: "download/source.json")
        let request = URLRequest(url: source, cachePolicy: .reloadIgnoringLocalCacheData)
        guard let (data, _) = try? await URLSession.shared.data(for: request) else { return }
        available = Self.newer(in: data, than: Self.installed)
    }

    /// `source` is the file that `source.sh` makes for each release.
    nonisolated static func newer(in source: Data, than installed: String) -> Version? {
        struct Source: Decodable {
            struct App: Decodable { let versions: [Version] }
            let apps: [App]
        }
        guard let latest = try? JSONDecoder().decode(Source.self, from: source).apps.first?.versions.first,
              latest.version.compare(installed, options: .numeric) == .orderedDescending else { return nil }
        return latest
    }
}

struct UpdateNotice: View {
    @Environment(Update.self) private var update

    var body: some View {
        if let version = update.available {
            Section {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Version \(version.version) is available").font(.headline)
                    if let news = version.localizedDescription { Text(news).font(.footnote).foregroundStyle(.secondary) }
                }
                Button("Open LiveContainer") {
                    Task {
                        // Its own screen, where the sources are. An app inside it cannot install.
                        let container = URL(string: "livecontainer://livecontainer-launch?bundle-name=ui")!
                        if await !UIApplication.shared.open(container) { await UIApplication.shared.open(Update.releases) }
                    }
                }
            } footer: {
                Text("Then install Mango from Sources, and choose to replace this version. Your login and downloads stay.")
            }
        }
    }
}
