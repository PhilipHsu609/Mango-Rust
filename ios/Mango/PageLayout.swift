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
