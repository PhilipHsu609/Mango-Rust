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

    var name: EntryName { EntryName(displayName) }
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

/// An entry's file name split into the work's own name and the labels after it, for
/// display only. Follows `split_entry_name` of the server.
struct EntryName: Equatable, Sendable {
    let name: String
    let labels: [String]

    init(_ full: String) {
        let brackets: [(Character, Character)] = [("[", "]"), ("(", ")"), ("【", "】")]
        var name = full.trimmingCharacters(in: .whitespaces)[...]
        var labels: [String] = []

        leading: while true {
            for (open, close) in brackets where name.first == open {
                guard let end = name.firstIndex(of: close) else { continue }
                name = name[name.index(after: end)...].drop(while: \.isWhitespace)
                continue leading
            }
            break
        }
        trailing: while true {
            for (open, close) in brackets where name.last == close {
                let inner = name.dropLast()
                // Only the last block: start after any earlier closing bracket.
                let from = inner.lastIndex(of: close).map(inner.index(after:)) ?? inner.startIndex
                guard let start = inner[from...].firstIndex(of: open) else { continue }
                labels.insert(inner[inner.index(after: start)...].trimmingCharacters(in: .whitespaces), at: 0)
                name = inner[..<start]
                while name.last?.isWhitespace == true { name = name.dropLast() }
                continue trailing
            }
            break
        }
        self.name = name.isEmpty ? full : String(name)
        self.labels = name.isEmpty ? [] : labels
    }
}
