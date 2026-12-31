import PhotosUI
import SwiftUI

/// The title or entry being edited.
struct Editing: Identifiable {
    let title: Title.ID
    let entry: Entry.ID?
    /// Used when no other name is given.
    let fileName: String
    let name: String
    let sortName: String
    let cover: Cover
    var id: String { entry ?? title }

    init(_ title: Title) {
        self.title = title.id
        entry = nil
        fileName = title.title
        name = title.displayName == fileName ? "" : title.displayName
        sortName = title.sortTitle == fileName ? "" : title.sortTitle
        cover = Cover(title: title)
    }

    init(_ entry: Entry) {
        title = entry.titleId
        self.entry = entry.id
        fileName = entry.title
        name = entry.displayName == fileName ? "" : entry.displayName
        sortName = entry.sortTitle == fileName ? "" : entry.sortTitle
        cover = Cover(entry: entry)
    }
}

struct EditView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let target: Editing
    @State private var name: String
    @State private var sortName: String
    @State private var picked: PhotosPickerItem?
    @State private var cover: UIImage?
    @State private var saving = false
    @State private var problem: String?

    init(target: Editing) {
        self.target = target
        _name = State(initialValue: target.name)
        _sortName = State(initialValue: target.sortName)
    }

    var body: some View {
        NavigationStack {
            ThemedForm {
                Section {
                    TextField(target.fileName, text: $name, axis: .vertical).accessibilityIdentifier("name")
                } header: { Text("Name") } footer: { Text("Leave empty to use the file name.") }
                Section("Name used for sorting") {
                    TextField(target.fileName, text: $sortName, axis: .vertical).accessibilityIdentifier("sort-name")
                }
                Section("Cover") {
                    HStack(spacing: 16) {
                        Group {
                            if let cover {
                                Color.surface.aspectRatio(2 / 3, contentMode: .fit)
                                    .overlay { Image(uiImage: cover).resizable().scaledToFill() }.clipped()
                            } else {
                                target.cover
                            }
                        }
                        .frame(width: 64)
                        .clipShape(.rect(cornerRadius: 6))
                        PhotosPicker("Choose a picture", selection: $picked, matching: .images)
                    }
                }
            }
            .autocorrectionDisabled()
            .navigationTitle("Edit")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) { Button("Save", action: save).disabled(saving) }
            }
        }
        .alert(for: $problem)
        .onChange(of: picked) {
            attempt($problem) {
                guard let data = try await picked?.loadTransferable(type: Data.self) else { return }
                // Covers are shown small; this also turns formats like HEIC into JPEG.
                cover = try await Images.decode(data, width: 1200)
            }
        }
    }

    private func save() {
        saving = true
        attempt($problem) {
            defer { saving = false }
            let name = name.trimmingCharacters(in: .whitespacesAndNewlines)
            let sortName = sortName.trimmingCharacters(in: .whitespacesAndNewlines)
            try await model.change { server in
                if name != target.name {
                    // The server needs a name; the file name counts as "not set".
                    try await server.rename(title: target.title, entry: target.entry, to: name.isEmpty ? target.fileName : name)
                }
                if sortName != target.sortName {
                    try await server.setSortName(title: target.title, entry: target.entry, to: sortName.isEmpty ? nil : sortName)
                }
                if let jpeg = cover?.jpegData(compressionQuality: 0.9) {
                    try await server.setCover(title: target.title, entry: target.entry, jpeg: jpeg)
                }
            }
            dismiss()
        }
    }
}

struct TagEditor: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let title: Title
    @State private var new = ""
    @State private var problem: String?

    var body: some View {
        let tags = model.tags(of: title.id)
        let others = model.tags.keys.filter { !tags.contains($0) && (new.isEmpty || $0.localizedStandardContains(new)) }.sorted()
        NavigationStack {
            ThemedForm {
                Section {
                    HStack {
                        TextField("New tag", text: $new).accessibilityIdentifier("new-tag").onSubmit { add(new) }
                        Button("Add") { add(new) }.disabled(new.trimmingCharacters(in: .whitespaces).isEmpty)
                    }
                }
                if !tags.isEmpty {
                    Section("Tags of this title") {
                        ForEach(tags, id: \.self) { tag in
                            HStack {
                                Text(tag)
                                Spacer()
                                Button("Remove \(tag)", systemImage: "xmark.circle.fill") {
                                    change { try await $0.removeTag(tag, from: title.id) }
                                }
                                .labelStyle(.iconOnly)
                                .buttonStyle(.borderless)
                            }
                        }
                    }
                }
                if !others.isEmpty {
                    Section("Used elsewhere") {
                        ForEach(others, id: \.self) { tag in
                            Button(tag, systemImage: "plus.circle") { add(tag) }
                        }
                    }
                }
            }
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()
            .navigationTitle("Edit tags")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .confirmationAction) { Button("Done") { dismiss() } } }
        }
        .alert(for: $problem)
    }

    private func add(_ tag: String) {
        let tag = tag.trimmingCharacters(in: .whitespaces)
        guard !tag.isEmpty else { return }
        change { try await $0.addTag(tag, to: title.id) }
        new = ""
    }

    private func change(_ work: @escaping (Server) async throws -> Void) {
        attempt($problem) { try await model.change(work) }
    }
}
