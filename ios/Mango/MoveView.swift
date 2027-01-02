import SwiftUI

/// Entries to be moved to another title.
struct Moving: Identifiable {
    let title: Title
    /// All of the title if `nil`.
    let entries: [Entry]?
    var id: String { entries?.first?.id ?? title.id }

    var what: String {
        let entries = entries ?? title.entries
        return entries.count == 1 ? "“\(entries[0].name)”" : counted(entries.count, "entry", "entries")
    }
}

/// Chooses the title or new folder for entries, and moves them there.
struct MoveView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let moving: Moving
    @State private var suggestions: MoveSuggestions?
    @State private var name = ""
    @State private var destination: Destination?
    @State private var working = false
    /// Moved, but with problems to read first.
    @State private var moved = false
    @State private var problem: String?

    var body: some View {
        NavigationStack {
            ThemedForm {
                if let suggestions {
                    if !suggestions.destinations.isEmpty {
                        Section("Recommended") {
                            ForEach(suggestions.destinations) { title in
                                row(title.name, detail: title.reason) { destination = .title(title.id, name: title.name) }
                            }
                        }
                    }
                } else {
                    ProgressView().frame(maxWidth: .infinity)
                }
                Section(suggestions?.destinations.isEmpty == false ? "Another folder" : "Folder") {
                    TextField("Find or create a folder", text: $name).accessibilityIdentifier("folder")
                    if !folder.isEmpty {
                        ForEach(found) { title in
                            row(title.displayName, detail: title.summary) { destination = .title(title.id, name: title.displayName) }
                        }
                        if !found.contains(where: { $0.title == folder }) {
                            Button("New folder “\(folder)”", systemImage: "folder.badge.plus") { destination = .newFolder(folder) }
                        }
                    }
                }
            }
            .autocorrectionDisabled()
            .textInputAutocapitalization(.never)
            .disabled(working)
            .navigationTitle("Move \(moving.what)")
            .navigationSubtitle("From \(moving.title.displayName)")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() }.disabled(working) }
                if working { ToolbarItem(placement: .confirmationAction) { ProgressView() } }
            }
        }
        .interactiveDismissDisabled(working)
        .task {
            suggestions = try? await model.server?.moveSuggestions(moving.entries, of: moving.title.id)
            // Without recommendations, all folders can still be found.
            if suggestions == nil { suggestions = MoveSuggestions(destinations: [], newFolder: nil) }
            if name.isEmpty { name = suggestions?.newFolder ?? "" }
        }
        .alert(
            "Move \(moving.what)?", isPresented: Binding { destination != nil } set: { if !$0 { destination = nil } },
            presenting: destination
        ) { destination in
            Button("Move") { move(to: destination) }
            Button("Cancel", role: .cancel) {}
        } message: { destination in
            switch destination {
            case .title(_, let name): Text("To “\(name)”.")
            case .newFolder(let name): Text("To the new folder “\(name)”.")
            }
        }
        .alert(for: $problem)
        .onChange(of: problem) { if problem == nil && moved { dismiss() } }
    }

    private var folder: String { name.trimmingCharacters(in: .whitespaces) }

    /// An exact match first, then the shortest names.
    private var found: [Title] {
        Array(
            model.titlesByID.values
                .filter { $0.id != moving.title.id && ($0.title.localizedStandardContains(folder) || $0.displayName.localizedStandardContains(folder)) }
                .sorted { ($0.title.count, $0.title) < ($1.title.count, $1.title) }
                .prefix(20)
        )
    }

    private func row(_ name: String, detail: String, choose: @escaping () -> Void) -> some View {
        Button(action: choose) {
            VStack(alignment: .leading, spacing: 2) {
                Text(name)
                Text(detail).font(.footnote).foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
    }

    private func move(to destination: Destination) {
        working = true
        attempt($problem) {
            defer { working = false }
            do {
                var problems = ""
                try await model.change { server in
                    let result = try await server.move(moving.entries, of: moving.title.id, to: destination)
                    guard result.moved > 0 else { throw ServerError.refused("Nothing was moved. \(result.problems)") }
                    problems = result.problems
                }
                moved = true
                if problems.isEmpty { dismiss() } else { problem = problems }
            } catch is URLError {
                throw ServerError.refused("The request did not finish. The files may have been moved. Refresh the library to check.")
            }
        }
    }
}
