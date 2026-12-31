import Foundation

struct Library: Decodable, Sendable {
    let titles: [Title]
}

struct Title: Decodable, Identifiable, Hashable, Sendable {
    let id: String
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

    static func == (left: Title, right: Title) -> Bool { left.id == right.id }
    func hash(into hasher: inout Hasher) { hasher.combine(id) }
}

struct Entry: Decodable, Identifiable, Hashable, Sendable {
    let id: String
    let titleId: String
    let titleTitle: String
    let displayName: String
    let coverUrl: String
    let pages: Int
    /// Why the file cannot be read, if it cannot.
    let errMsg: String?

    var name: EntryName { EntryName(displayName) }
}

struct ContinueReading: Decodable, Sendable {
    let entries: [Entry]
}

struct PageSize: Decodable, Sendable {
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
