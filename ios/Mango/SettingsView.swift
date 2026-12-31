import SwiftUI

struct SettingsView: View {
    @Environment(AppModel.self) private var model
    @State private var settings = Settings.shared
    @State private var leaving = false
    @State private var confirmingDevices = false
    @State private var problem: String?

    var body: some View {
        NavigationStack {
            ThemedForm {
                UpdateNotice()
                if model.isAdmin { LibraryAdmin() }
                Section("Colors") {
                    ForEach(Palette.allCases) { palette in
                        Button { settings.palette = palette } label: {
                            HStack {
                                Text(palette.name)
                                Spacer()
                                ForEach([\Shades.base, \.accent, \.ink], id: \.self) { shade in
                                    Circle().fill(palette.color(shade)).strokeBorder(.secondary, lineWidth: 0.5).frame(width: 18)
                                }
                                Image(systemName: "checkmark").opacity(settings.palette == palette ? 1 : 0)
                            }
                        }
                        .foregroundStyle(Color.ink)
                        .accessibilityAddTraits(settings.palette == palette ? .isSelected : [])
                    }
                    Picker("Brightness", selection: $settings.brightness) {
                        Text("Dark").tag(Brightness.dark)
                        Text("Light").tag(Brightness.light)
                        Text("System").tag(Brightness.system)
                    }
                    .pickerStyle(.segmented)
                }
                Section {
                    NavigationLink("Reading settings") {
                        ThemedForm { ReadingSettings() }.navigationTitle("Reading settings")
                    }
                }
                Section {
                    if model.isAdmin { NavigationLink("Users") { UsersView() } }
                    NavigationLink("Change your password") { PasswordView() }
                    Button("Log out other devices") { confirmingDevices = true }
                    Button("Log out") { leaving = true }
                } header: { Text("Account") } footer: {
                    Text("\(model.server?.address.absoluteString ?? "")\nApp version \(Update.installed)")
                }
            }
            .navigationTitle("Settings")
        }
        .alert(for: $problem)
        .confirmationDialog("Log out on all other devices?", isPresented: $confirmingDevices, titleVisibility: .visible) {
            Button("Log out other devices") {
                attempt($problem) { try await model.server?.logOutOtherDevices() }
            }
        }
        .confirmationDialog("Log out?", isPresented: $leaving, titleVisibility: .visible) {
            Button("Log out", role: .destructive, action: model.logOut)
        } message: {
            if !model.downloads.books.isEmpty { Text("Downloaded books are removed from this phone.") }
        }
    }
}

private struct PasswordView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @State private var current = ""
    @State private var new = ""
    @State private var problem: String?

    var body: some View {
        ThemedForm {
            Section {
                SecureField("Current password", text: $current).textContentType(.password)
                SecureField("New password", text: $new).textContentType(.newPassword)
            } footer: { Text("At least 6 characters. Logs out your other devices.") }
            Button("Change password") {
                attempt($problem) {
                    try await model.server?.changePassword(from: current, to: new)
                    dismiss()
                }
            }
            .disabled(current.isEmpty || new.count < 6)
        }
        .navigationTitle("Change password")
        .alert(for: $problem)
    }
}

// MARK: Administration

/// `LabeledContent` leaves buttons and links without a name for VoiceOver.
private struct ValueRow: View {
    let name: String
    let value: String

    var body: some View {
        HStack {
            Text(name)
            Spacer()
            if !value.isEmpty { Text(value).foregroundStyle(.secondary) }
        }
    }
}

private struct LibraryAdmin: View {
    @Environment(AppModel.self) private var model
    @State private var scan = ""
    @State private var scanning = false
    @State private var thumbnails = ""
    @State private var generating = false
    @State private var problem: String?

    var body: some View {
        Section("Library") {
            Button(action: startScan) { ValueRow(name: "Scan for new files", value: scan) }.disabled(scanning)
            Button {
                attempt($problem) {
                    try await model.server?.generateThumbnails()
                    generating = true
                }
            } label: { ValueRow(name: "Generate thumbnails", value: thumbnails) }
                .disabled(generating)
            NavigationLink("Storage") { StorageView() }
            NavigationLink("Missing items") { MissingView() }
        }
        .foregroundStyle(Color.ink)
        .task(id: generating) { await followThumbnails() }
        .task(id: scanning) { await followScan() }
        .alert(for: $problem)
    }

    private func startScan() {
        scanning = true
        scan = "Scanning…"
        attempt($problem) {
            defer { scanning = false }
            do {
                try await model.change { server in
                    let result = try await server.scan()
                    scan = "\(counted(result.titles, "title", "titles")) in \((result.milliseconds / 1000).formatted(.number.precision(.fractionLength(1)))) s"
                }
            } catch {
                scan = ""
                throw error
            }
        }
    }

    private func followScan() async {
        while scanning, (try? await Task.sleep(for: .milliseconds(500))) != nil {
            guard let progress = try? await model.server?.scanProgress(), scanning, progress.scanning, progress.total > 0 else { continue }
            scan = "\(progress.completed) of \(progress.total)"
        }
    }

    /// Also shows a job that the server started by itself.
    private func followThumbnails() async {
        while !Task.isCancelled {
            if let job = try? await model.server?.thumbnailProgress() {
                if job.running {
                    thumbnails = job.progress.formatted(.percent.precision(.fractionLength(1)))
                } else {
                    if generating { thumbnails = "Done" }
                    generating = false
                    return
                }
            }
            guard (try? await Task.sleep(for: .seconds(1))) != nil else { return }
        }
    }
}

private struct StorageView: View {
    @Environment(AppModel.self) private var model
    @State private var report: StorageReport?
    @State private var loaded = false
    @State private var query = ""
    @State private var byName = false
    @State private var problem: String?

    var body: some View {
        ThemedForm {
            if let report {
                Section {
                    LabeledContent("Total", value: size(report.totalBytes, complete: report.complete))
                    LabeledContent("Titles", value: report.titles.reduce(0) { $0 + $1.count }.formatted())
                    LabeledContent("Entries", value: report.titles.reduce(0) { $0 + $1.entryCount }.formatted())
                } footer: {
                    Text((report.stale ? "From an earlier scan. Scan the library to measure again. " : "") + "Counts readable archives and image folders, not covers or other files.")
                }
                if !report.issues.isEmpty {
                    Section("Problems") {
                        ForEach(report.issues, id: \.self) { issue in
                            VStack(alignment: .leading) {
                                Text(issue.path.isEmpty ? "Library" : issue.path)
                                Text(issue.message).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                }
                Section {
                    OutlineGroup(shown(report.titles), children: \.inner) { title in
                        LabeledContent {
                            Text(size(title.sizeBytes, complete: title.complete)).monospacedDigit()
                        } label: {
                            Text(title.name)
                            Text(counted(title.entryCount, "entry", "entries"))
                        }
                    }
                }
            } else if loaded {
                Text("Nothing has been measured yet. Scan the library first.")
            }
        }
        .overlay { if !loaded { ProgressView() } }
        .searchable(text: $query, prompt: "Titles")
        .navigationTitle("Storage")
        .toolbar {
            Button(byName ? "Sort by size" : "Sort by name", systemImage: byName ? "textformat.size" : "textformat.abc") { byName.toggle() }
        }
        .task {
            do { report = try await model.server?.storage() } catch { problem = error.localizedDescription }
            loaded = true
        }
        .alert(for: $problem)
    }

    private func shown(_ titles: [StorageReport.Title]) -> [StorageReport.Title] {
        titles.filter { query.isEmpty || $0.name.localizedStandardContains(query) }
            .sorted { byName ? $0.name.localizedStandardCompare($1.name) == .orderedAscending : $0.sizeBytes > $1.sizeBytes }
    }

    private func size(_ bytes: Int64, complete: Bool) -> String {
        (complete ? "" : "≥ ") + bytes.formatted(.byteCount(style: .binary))
    }
}

private struct MissingView: View {
    @Environment(AppModel.self) private var model
    @State private var titles: [MissingItem] = []
    @State private var entries: [MissingItem] = []
    @State private var loaded = false
    @State private var confirming = false
    @State private var problem: String?

    var body: some View {
        ThemedForm {
            if !titles.isEmpty || !entries.isEmpty {
                Section {
                    Button("Remove all \(titles.count + entries.count)", role: .destructive) { confirming = true }
                } footer: {
                    Text("These were in the library, but their files are gone. To keep them, put the files back and scan again. Otherwise remove them from the database; no files are touched.")
                }
            }
            items("Titles", titles, kind: "titles")
            items("Entries", entries, kind: "entries")
        }
        .overlay {
            if !loaded { ProgressView() } else if titles.isEmpty && entries.isEmpty {
                ContentUnavailableView("Nothing is missing", systemImage: "checkmark.circle")
            }
        }
        .navigationTitle("Missing items")
        .task { await load() }
        .confirmationDialog("Remove all missing items?", isPresented: $confirming, titleVisibility: .visible) {
            Button("Remove all", role: .destructive) {
                remove {
                    try await $0.removeMissing("titles")
                    try await $0.removeMissing("entries")
                }
            }
        } message: { Text("Their tags, thumbnails and other saved data are deleted from the database. Library files are not touched.") }
        .alert(for: $problem)
    }

    @ViewBuilder private func items(_ name: String, _ items: [MissingItem], kind: String) -> some View {
        if !items.isEmpty {
            Section(name) {
                ForEach(items) { item in
                    HStack {
                        Text(item.path)
                        Spacer()
                        Button("Remove", role: .destructive) { remove { try await $0.removeMissing(kind, id: item.id) } }
                            .buttonStyle(.borderless)
                    }
                }
            }
        }
    }

    private func load() async {
        do {
            if let missing = try await model.server?.missingItems() { (titles, entries) = missing }
        } catch {
            problem = error.localizedDescription
        }
        loaded = true
    }

    private func remove(_ work: @escaping (Server) async throws -> Void) {
        attempt($problem) {
            if let server = model.server { try await work(server) }
            await load()
        }
    }
}

private struct UsersView: View {
    @Environment(AppModel.self) private var model
    @State private var users: [User] = []
    @State private var deleting: User?
    @State private var problem: String?

    var body: some View {
        ThemedForm {
            Section {
                ForEach(users) { user in
                    NavigationLink { UserView(user: user, saved: load) } label: {
                        ValueRow(name: user.username, value: user.isAdmin ? "Administrator" : "")
                    }
                    .swipeActions { Button("Delete", role: .destructive) { deleting = user } }
                }
            }
            Section { NavigationLink("New user") { UserView(user: nil, saved: load) } }
        }
        .navigationTitle("Users")
        .task { await load() }
        .confirmationDialog(
            "Delete \(deleting?.username ?? "")?", isPresented: Binding { deleting != nil } set: { if !$0 { deleting = nil } },
            titleVisibility: .visible, presenting: deleting
        ) { user in
            Button("Delete user", role: .destructive) {
                attempt($problem) {
                    try await model.server?.deleteUser(user.username)
                    await load()
                }
            }
        } message: { _ in Text("The user can no longer log in. Library files are not touched.") }
        .alert(for: $problem)
    }

    private func load() async {
        do { users = try await model.server?.users() ?? [] } catch { problem = error.localizedDescription }
    }
}

private struct UserView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let user: User?
    let saved: () async -> Void
    @State private var name: String
    @State private var password = ""
    @State private var isAdmin: Bool
    @State private var problem: String?

    init(user: User?, saved: @escaping () async -> Void) {
        self.user = user
        self.saved = saved
        _name = State(initialValue: user?.username ?? "")
        _isAdmin = State(initialValue: user?.isAdmin ?? false)
    }

    var body: some View {
        ThemedForm {
            Section {
                if user == nil {
                    TextField("Username", text: $name).textInputAutocapitalization(.never).autocorrectionDisabled()
                        .accessibilityIdentifier("new-username")
                }
                // Not marked as a new password: it is someone else's, not for this phone to keep.
                SecureField(user == nil ? "Password" : "New password", text: $password)
                    .accessibilityIdentifier("new-password")
                Toggle("Administrator", isOn: $isAdmin)
            } footer: {
                Text("At least 6 characters." + (user == nil ? "" : " Leave empty to keep the current password."))
            }
            Button(user == nil ? "Create user" : "Save changes", action: save)
                .disabled(name.count < 3 || (password.isEmpty ? user == nil : password.count < 6))
        }
        .navigationTitle(user?.username ?? "New user")
        .alert(for: $problem)
    }

    private func save() {
        attempt($problem) {
            guard let server = model.server else { return }
            if let user {
                try await server.updateUser(user.username, password: password.isEmpty ? nil : password, isAdmin: isAdmin)
            } else {
                try await server.createUser(name, password: password, isAdmin: isAdmin)
            }
            await saved()
            dismiss()
        }
    }
}
