/// Decides when to save which page. Follows the reader of the website, so that both
/// can be used on the same entry.
struct ReadingProgress {
    let total: Int
    private(set) var saved: Int
    /// Books made of long strips save on every page.
    var longPages = false

    init(total: Int, fraction: Double) {
        self.total = total
        saved = Int((fraction * Double(total)).rounded())
    }

    /// The page to open the entry on. A finished entry starts over.
    var start: Int { saved >= total ? 1 : max(saved, 1) }

    /// The page to save now, if any, while these pages show. `exact` saves any page,
    /// when leaving.
    mutating func pageToSave(showing pages: ClosedRange<Int>, exact: Bool) -> Int? {
        // Finished once the last page shows, also as the second of two. Otherwise the
        // first page counts, so that nothing is skipped where pages show one by one.
        let current = pages.upperBound == total ? total : pages.lowerBound
        if current == saved { return nil }
        // A finished entry is being read again once a few pages in. Having a look at its
        // start, or going back a little from its end, does not reopen it.
        let few = min(5, max(1, total / 4))
        if saved == total && (current == 1 || current < few || total - current < few) { return nil }
        if !exact && !longPages && current != 1 && current != total && abs(current - saved) < 5 { return nil }
        saved = current
        return current
    }
}
