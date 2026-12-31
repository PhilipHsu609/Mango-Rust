/// Decides when to save which page. Follows the reader of the website, so that both
/// can be used on the same entry.
struct ReadingProgress {
    let total: Int
    /// Rereading a finished entry never saves, so it stays finished.
    let finishedBefore: Bool
    private(set) var saved: Int
    /// Books made of long strips save on every page.
    var longPages = false

    init(total: Int, fraction: Double) {
        self.total = total
        finishedBefore = fraction >= 1
        saved = Int((fraction * Double(total)).rounded())
    }

    /// The page to open the entry on.
    var start: Int { finishedBefore ? 1 : min(max(saved, 1), max(total, 1)) }

    /// The page to save now, if any, while these pages show. `exact` saves any page,
    /// when leaving.
    mutating func pageToSave(showing pages: ClosedRange<Int>, exact: Bool) -> Int? {
        // Finished once the last page shows, also as the second of two. Otherwise the
        // first page counts, so that nothing is skipped where pages show one by one.
        let current = pages.upperBound == total ? total : pages.lowerBound
        if finishedBefore || current == saved { return nil }
        // Going back a little from the end does not reopen the entry.
        if saved == total && total - current < 5 { return nil }
        if !exact && !longPages && current != 1 && current != total && abs(current - saved) < 5 { return nil }
        saved = current
        return current
    }
}
