import Foundation

struct Library: Decodable, Sendable {
    let titles: [Title]
}

struct Title: Decodable, Identifiable, Hashable, Sendable {
    let id: String
    /// The name of the folder.
    let title: String
    let sortTitle: String
    let displayName: String
    let coverUrl: String
    let titles: [Title]
    let entries: [Entry]
    /// How far each entry has been read, 0 to 1, in the order of `entries`.
    let entryPercentages: [Double?]?

    /// A title with a single entry opens that entry directly.
    var onlyEntry: Entry? { titles.isEmpty && entries.count == 1 ? entries[0] : nil }
    /// This title and all titles inside it.
    var tree: [Title] { [self] + titles.flatMap(\.tree) }
    /// "3 titles · 8 entries"
    var summary: String {
        [titles.isEmpty ? nil : counted(titles.count, "title", "titles"),
         entries.isEmpty ? nil : counted(entries.count, "entry", "entries")]
            .compactMap(\.self).joined(separator: " · ")
    }
}

func counted(_ number: Int, _ one: String, _ many: String) -> String { "\(number) \(number == 1 ? one : many)" }

struct Entry: Codable, Identifiable, Hashable, Sendable {
    let id: String
    /// The name of the file, without its extension.
    let title: String
    let sortTitle: String
    let titleId: String
    let titleTitle: String
    let displayName: String
    let coverUrl: String
    let pages: Int
    /// Why the file cannot be read, if it cannot.
    let errMsg: String?

    var name: String { workName(displayName) }
}

/// One card in "Recently added": an entry, or a title that got several.
struct Recent: Decodable, Sendable {
    struct Item: Decodable, Sendable { let id: String }
    let item: Item
    let count: Int
}

struct SortOrder: Codable, Equatable, Sendable {
    var method: String
    var ascend: Bool
}

struct User: Decodable, Identifiable, Hashable, Sendable {
    let username: String
    let isAdmin: Bool
    var id: String { username }
}

struct MissingItem: Decodable, Identifiable, Sendable {
    let id: String
    let path: String
}

struct DeletePreview: Decodable, Sendable {
    let sizeBytes: UInt64
    let sizeLabel: String
    let mtimeNs: String
    let removesTitle: Bool
}

/// Where entries are moved to.
enum Destination: Hashable, Sendable {
    case title(Title.ID, name: String)
    case newFolder(String)
}

struct MoveSuggestions: Decodable, Sendable {
    struct Title: Decodable, Identifiable, Sendable {
        let id: String
        let name: String
        let reason: String
    }
    let destinations: [Title]
    /// Offered when no folder is named after the author or club yet.
    let newFolder: String?
}

struct MoveResult: Decodable, Sendable {
    struct Kept: Decodable, Sendable {
        let name: String
        let reason: String
    }
    let moved: Int
    /// What could not be moved.
    let kept: [Kept]
    /// What went wrong after the files were moved.
    let warnings: [String]
    var problems: String { (kept.map { "\($0.name): \($0.reason)" } + warnings).joined(separator: "\n") }
}

struct StorageReport: Decodable, Sendable {
    struct Issue: Decodable, Hashable, Sendable {
        let path: String
        let message: String
    }
    struct Title: Decodable, Identifiable, Sendable {
        let id: String
        let name: String
        let sizeBytes: Int64
        let entryCount: Int
        let complete: Bool
        let issues: [Issue]
        let children: [Title]
        /// `nil` when there is nothing to unfold.
        var inner: [Title]? { children.isEmpty ? nil : children }
        /// This title and all inside it.
        var count: Int { children.reduce(1) { $0 + $1.count } }
    }
    let totalBytes: Int64
    let complete: Bool
    let stale: Bool
    let titles: [Title]
    let issues: [Issue]
}

struct PageSize: Codable, Hashable, Sendable {
    let width: Double
    let height: Double
}

struct Dimensions: Decodable, Sendable {
    let dimensions: [PageSize]
}

/// The file name without blocks in square brackets and an event in front, for display
/// only. Follows `work_name` of the server.
func workName(_ fileName: String) -> String {
    func without(_ pattern: String, in text: String) -> String {
        text.replacingOccurrences(of: pattern, with: "", options: .regularExpression).trimmingCharacters(in: .whitespaces)
    }
    let work = without(#"^\([^)]*\)(?=.)"#, in: without(#"\[[^\]]*\]"#, in: fileName))
    return work.isEmpty ? fileName : work
}
