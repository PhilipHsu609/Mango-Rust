import CoreGraphics

/// Where every page of an entry is, one below the other. All sizes are known before the
/// first page is loaded, so nothing ever moves while reading.
struct PageLayout {
    let frames: [CGRect]
    let size: CGSize

    init(sizes: [PageSize], width: CGFloat, gap: CGFloat) {
        var top: CGFloat = 0
        frames = sizes.map { size in
            // The server could not measure pages without a size.
            let known = size.width > 0 && size.height > 0
            // Very narrow pages are book spines. They keep their size.
            let across = known && size.width < 50 ? size.width : width
            let height = known ? across * size.height / size.width : across
            defer { top += height + gap }
            return CGRect(x: (width - across) / 2, y: top, width: across, height: height)
        }
        size = CGSize(width: width, height: max(top - gap, 0))
    }

    /// The indexes of the pages that show in this part of the layout.
    func pages(from top: CGFloat, to bottom: CGFloat) -> ClosedRange<Int> {
        let first = min(firstIndex { $0.maxY > top }, frames.count - 1)
        let last = firstIndex { $0.minY >= bottom } - 1
        return first...max(first, last)
    }

    /// The page being read: the last one that starts in the upper third of the screen.
    func current(from top: CGFloat, to bottom: CGFloat) -> Int {
        if bottom >= size.height { return frames.count - 1 }
        let line = top + (bottom - top) / 3
        return max(firstIndex { $0.minY > line } - 1, 0)
    }

    /// Binary search: this runs on every frame while scrolling.
    private func firstIndex(where matches: (CGRect) -> Bool) -> Int {
        var low = 0, high = frames.count
        while low < high {
            let middle = (low + high) / 2
            if matches(frames[middle]) { high = middle } else { low = middle + 1 }
        }
        return low
    }
}

/// Which pages show together, page by page. Page numbers start at 1.
enum Spreads {
    static func make(sizes: [PageSize], double: Bool, coverAlone: Bool) -> [ClosedRange<Int>] {
        guard double else { return sizes.indices.map { $0 + 1...$0 + 1 } }
        // A wide page is a scan of two pages already, so it stands alone.
        let wide = { (page: Int) in sizes[page - 1].width > sizes[page - 1].height }
        var spreads: [ClosedRange<Int>] = []
        var first = 1
        while first <= sizes.count {
            let alone = first == sizes.count || (first == 1 && coverAlone) || wide(first) || wide(first + 1)
            spreads.append(first...(alone ? first : first + 1))
            first = spreads.last!.upperBound + 1
        }
        return spreads
    }

    /// Where the pages of a spread go in `space`, as large as they fit, side by side at
    /// the same height, with `gap` around each.
    static func frames(of pages: [PageSize], in space: CGSize, gap: CGFloat, rightToLeft: Bool) -> [CGRect] {
        let ratios = pages.map { $0.width > 0 && $0.height > 0 ? $0.width / $0.height : 1 }
        let gaps = gap * CGFloat(pages.count + 1)
        let height = max(min(space.height - 2 * gap, (space.width - gaps) / ratios.reduce(0, +)), 1)
        let widths = ratios.map { $0 * height }
        var left = (space.width - widths.reduce(0, +) - gap * CGFloat(pages.count - 1)) / 2
        let order = rightToLeft ? Array(pages.indices.reversed()) : Array(pages.indices)
        var frames = [CGRect](repeating: .zero, count: pages.count)
        for index in order {
            frames[index] = CGRect(x: left, y: (space.height - height) / 2, width: widths[index], height: height)
            left += widths[index] + gap
        }
        return frames
    }
}
