import SwiftUI

@main
struct MangoApp: App {
    @Environment(\.scenePhase) private var phase
    @State private var model = AppModel()
    @State private var settings = Settings.shared
    @State private var update = Update()

    var body: some Scene {
        WindowGroup {
            Group {
                if model.server == nil { LoginView() } else { MainView() }
            }
            .environment(model)
            .environment(update)
            .tint(Color.accent)
            .foregroundStyle(Color.ink)
            .preferredColorScheme(settings.brightness.scheme)
        }
        .onChange(of: phase, initial: true) {
            if phase == .active { Task { await update.check() } }
            // Progress read without a connection, and downloads that were cut off.
            if phase == .active, model.offline || model.downloads.problem != nil {
                Task { await model.loadLibrary() }
            }
        }
    }
}

struct MainView: View {
    @Environment(AppModel.self) private var model
    @Environment(Update.self) private var update

    var body: some View {
        TabView {
            Tab("Home", systemImage: "house") { HomeView() }
            Tab("Library", systemImage: "books.vertical") { LibraryView() }
            Tab("Downloads", systemImage: "arrow.down.circle") { DownloadsView() }
            Tab("Settings", systemImage: "gearshape") { SettingsView() }
                .badge(update.available == nil ? 0 : 1)
            Tab(role: .search) { SearchView() }
        }
        .tabBarMinimizeBehavior(.onScrollDown)
        .task { await model.loadLibrary() }
    }
}

/// Shown above the content when the library may be out of date.
struct ConnectionNotice: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        if model.offline {
            Label("No connection to your server. Downloaded books can be read.", systemImage: "wifi.slash")
                .font(.footnote)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal)
                .padding(.vertical, 6)
        } else if let problem = model.problem {
            Label(problem, systemImage: "exclamationmark.triangle")
                .font(.footnote)
                .foregroundStyle(Color.problem)
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.horizontal)
                .padding(.vertical, 6)
        }
    }
}

extension View {
    /// For scroll views. An empty one has no width, and its background then has none either.
    func themedBackground() -> some View {
        frame(maxWidth: .infinity, maxHeight: .infinity).background(Color.base)
    }

    /// Shows why something failed.
    func alert(for problem: Binding<String?>) -> some View {
        alert("That did not work", isPresented: Binding { problem.wrappedValue != nil } set: { if !$0 { problem.wrappedValue = nil } }) {
            Button("OK") {}
        } message: {
            Text(problem.wrappedValue ?? "")
        }
    }
}

/// Runs a change started by a button.
@MainActor
func attempt(_ problem: Binding<String?>, _ work: @escaping @MainActor () async throws -> Void) {
    Task {
        do { try await work() } catch is CancellationError {} catch { problem.wrappedValue = error.localizedDescription }
    }
}

struct ThemedForm<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        Form { content.listRowBackground(Color.raised) }
            .scrollContentBackground(.hidden)
            .background(Color.base)
    }
}
