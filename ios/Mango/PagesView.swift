import UIKit

/// The pages of an entry on the screen. Subclasses arrange them.
class PagesView: UIScrollView, UIScrollViewDelegate, UIGestureRecognizerDelegate {
    /// The pages that show, as far as reading is concerned.
    var onPages: (ClosedRange<Int>) -> Void = { _ in }
    var onEnd: (Bool) -> Void = { _ in }
    var onTap: () -> Void = {}
    var onDrag: () -> Void = {}
    /// Whether a tap at the side turns the page, rather than closing the controls.
    var turnsPages: () -> Bool = { true }

    let sizes: [PageSize]
    let loader: PageLoader
    var gap: CGFloat { didSet { if gap != oldValue { arrange() } } }
    private(set) var pages: ClosedRange<Int>
    private var atEnd = false
    private var arrangedFor = CGSize.zero
    private let double = UITapGestureRecognizer()

    init(sizes: [PageSize], page: Int, gap: CGFloat, load: @escaping PageLoader.Load) {
        self.sizes = sizes
        self.gap = gap
        pages = page...page
        loader = PageLoader(load: load)
        super.init(frame: .zero)
        delegate = self
        contentInsetAdjustmentBehavior = .never
        showsHorizontalScrollIndicator = false
        backgroundColor = .black
        loader.onLoaded = { [weak self] in self?.update() }

        double.addTarget(self, action: #selector(doubleTapped))
        double.numberOfTapsRequired = 2
        double.delegate = self
        let single = UITapGestureRecognizer(target: self, action: #selector(tapped))
        single.require(toFail: double)
        addGestureRecognizer(double)
        addGestureRecognizer(single)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("Not used") }

    // MARK: For subclasses

    /// Places everything for the current size, on the current page.
    func arrange() {}
    /// Finds out which pages show, and has them loaded.
    func update() {}
    func move(to page: Int) {}
    func zoom(at gesture: UITapGestureRecognizer) {}
    /// Which page a tap here turns to: -1 for the one on the left, 1 for the right, or 0.
    func side(at touch: CGPoint) -> CGFloat { 0 }
    func turn(_ side: CGFloat) {}

    /// Twice the screen, to stay sharp when zoomed in.
    var pixels: Double { bounds.width * traitCollection.displayScale * 2 }

    func report(_ now: ClosedRange<Int>, atEnd end: Bool) {
        // Not while SwiftUI is updating, which may have moved the pages.
        if now != pages {
            pages = now
            DispatchQueue.main.async { [self] in onPages(pages) }
        }
        if end != atEnd {
            atEnd = end
            DispatchQueue.main.async { [self] in onEnd(atEnd) }
        }
    }

    // MARK: Common

    func go(to page: Int) {
        loader.waitForRest()
        move(to: page)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard bounds.width > 0 else { return }
        // On opening, and when the phone is turned.
        if arrangedFor != bounds.size {
            arrangedFor = bounds.size
            arrange()
        }
        update()
    }

    func scrollViewWillBeginDragging(_ scrollView: UIScrollView) { onDrag() }
    func scrollViewDidEndScrollingAnimation(_ scrollView: UIScrollView) {}
    func viewForZooming(in scrollView: UIScrollView) -> UIView? { nil }

    @objc private func tapped(_ gesture: UITapGestureRecognizer) {
        if let failed = loader.views.values.first(where: { $0.failed && $0.bounds.contains(gesture.location(in: $0)) }) {
            failed.retry()
            update()
            return
        }
        let side = side(at: gesture.location(in: self))
        if side == 0 { onTap() } else { turn(side) }
    }

    @objc private func doubleTapped(_ gesture: UITapGestureRecognizer) { zoom(at: gesture) }

    /// A single tap has to wait whether a second one follows, to zoom. Not where it turns
    /// the page: that happens at once.
    func gestureRecognizer(_ gesture: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        gesture !== double || side(at: touch.location(in: self)) == 0
    }
}

/// All pages below each other.
final class ScrolledPages: PagesView {
    private static let ahead = 4
    /// Room below the last page for the buttons shown at the end.
    private static let endSpace: CGFloat = 220

    private let content = UIView()
    private lazy var layout = PageLayout(sizes: sizes, width: 0, gap: gap)

    override init(sizes: [PageSize], page: Int, gap: CGFloat, load: @escaping PageLoader.Load) {
        super.init(sizes: sizes, page: page, gap: gap, load: load)
        maximumZoomScale = 4
        addSubview(content)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("Not used") }

    override func viewForZooming(in scrollView: UIScrollView) -> UIView? { content }

    override func arrange() {
        guard bounds.width > 0 else { return }
        let page = pages.lowerBound
        zoomScale = 1
        layout = PageLayout(sizes: sizes, width: bounds.width, gap: gap)
        content.frame = CGRect(origin: .zero, size: layout.size)
        contentSize = layout.size
        contentInset = UIEdgeInsets(top: window?.safeAreaInsets.top ?? 0, left: 0, bottom: Self.endSpace, right: 0)
        for (number, view) in loader.views { view.frame = layout.frames[number - 1] }
        move(to: page)
    }

    override func move(to page: Int) {
        let top = page == 1 ? -contentInset.top : layout.frames[page - 1].minY * zoomScale
        let lowest = max(contentSize.height + contentInset.bottom - bounds.height, -contentInset.top)
        setContentOffset(CGPoint(x: contentOffset.x, y: min(top, lowest)), animated: false)
    }

    override func update() {
        let top = contentOffset.y / zoomScale
        let bottom = (contentOffset.y + bounds.height) / zoomScale
        let page = layout.current(from: top, to: bottom) + 1
        report(page...page, atEnd: contentOffset.y + bounds.height > contentSize.height + Self.endSpace / 2)

        let indexes = layout.pages(from: top, to: bottom)
        let onScreen = indexes.lowerBound + 1...indexes.upperBound + 1
        var wanted = Array(onScreen.lowerBound...min(onScreen.upperBound + Self.ahead, sizes.count))
        // For scrolling back, once nothing else is missing.
        if onScreen.lowerBound > 1 { wanted.append(onScreen.lowerBound - 1) }
        loader.show(wanted, onScreen: onScreen, pixels: pixels) { number, view in
            view.frame = layout.frames[number - 1]
            content.addSubview(view)
        }
    }

    override func zoom(at gesture: UITapGestureRecognizer) {
        if zoomScale > 1 { return setZoomScale(1, animated: true) }
        zoom(to: .around(gesture.location(in: content), half: bounds.size), animated: true)
    }
}

/// One page or two at a time, turned by swiping or tapping at the side. After the last
/// pages comes an empty place, where the buttons for the end show.
final class TurnedPages: PagesView {
    private let arrangement: Arrangement
    private var spreads: [ClosedRange<Int>] = []
    private var slots: [Int: Slot] = [:]
    /// Where the last tap leads, while the page is still turning.
    private var goal: CGFloat?

    init(sizes: [PageSize], page: Int, gap: CGFloat, arrangement: Arrangement, load: @escaping PageLoader.Load) {
        self.arrangement = arrangement
        super.init(sizes: sizes, page: page, gap: gap, load: load)
        isPagingEnabled = true
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("Not used") }

    /// A spread with its own zoom.
    private final class Slot: UIScrollView {
        let content = UIView()
    }

    override func arrange() {
        guard bounds.width > 0 else { return }
        let page = pages.lowerBound
        // Two pages side by side need a screen that is wider than tall.
        spreads = Spreads.make(
            sizes: sizes, double: arrangement.doublePages && bounds.width > bounds.height, coverAlone: arrangement.coverAlone
        )
        slots.values.forEach { $0.removeFromSuperview() }
        slots = [:]
        contentSize = CGSize(width: bounds.width * CGFloat(spreads.count + 1), height: bounds.height)
        move(to: page)
        update()
    }

    private func left(of index: Int) -> CGFloat {
        CGFloat(arrangement.rightToLeft ? spreads.count - index : index) * bounds.width
    }

    override func move(to page: Int) {
        guard let index = spreads.firstIndex(where: { $0.contains(page) }) else { return }
        setContentOffset(CGPoint(x: left(of: index), y: 0), animated: false)
    }

    /// The spread on the screen, or one more at the end.
    private var current: Int {
        let place = min(max(Int((contentOffset.x / bounds.width).rounded()), 0), spreads.count)
        return arrangement.rightToLeft ? spreads.count - place : place
    }

    override func update() {
        guard !spreads.isEmpty else { return }
        let index = min(current, spreads.count - 1)
        report(spreads[index], atEnd: current == spreads.count)

        let kept = max(index - 1, 0)...min(index + 3, spreads.count - 1)
        for (index, slot) in slots where !kept.contains(index) {
            slot.removeFromSuperview()
            slots[index] = nil
        }
        for index in kept where slots[index] == nil { slots[index] = makeSlot(index) }
        // Zoom ends when the page is turned.
        for (other, slot) in slots where other != index && slot.zoomScale != 1 { slot.zoomScale = 1 }

        var wanted = Array(spreads[index].lowerBound...spreads[kept.upperBound].upperBound)
        if index > 0 { wanted += spreads[index - 1] }
        loader.show(wanted, onScreen: spreads[index], pixels: pixels / Double(spreads[index].count)) { number, view in
            guard let index = spreads.firstIndex(where: { $0.contains(number) }), let slot = slots[index] else { return }
            slot.content.addSubview(view)
        }
        for index in kept { place(index) }
    }

    private func makeSlot(_ index: Int) -> Slot {
        let slot = Slot(frame: CGRect(x: left(of: index), y: 0, width: bounds.width, height: bounds.height))
        slot.delegate = self
        slot.maximumZoomScale = 4
        slot.contentInsetAdjustmentBehavior = .never
        slot.showsHorizontalScrollIndicator = false
        slot.showsVerticalScrollIndicator = false
        slot.content.frame = slot.bounds
        slot.contentSize = slot.bounds.size
        slot.addSubview(slot.content)
        addSubview(slot)
        return slot
    }

    private func place(_ index: Int) {
        guard let slot = slots[index], slot.zoomScale == 1 else { return }
        let frames = Spreads.frames(
            of: spreads[index].map { sizes[$0 - 1] }, in: bounds.size, gap: gap, rightToLeft: arrangement.rightToLeft
        )
        for (number, frame) in zip(spreads[index], frames) {
            guard let view = loader.views[number] else { continue }
            if view.superview !== slot.content { slot.content.addSubview(view) }
            if view.frame != frame { view.frame = frame }
        }
    }

    override func viewForZooming(in scrollView: UIScrollView) -> UIView? { (scrollView as? Slot)?.content }

    override func zoom(at gesture: UITapGestureRecognizer) {
        guard let slot = slots[current] else { return }
        if slot.zoomScale > 1 { return slot.setZoomScale(1, animated: true) }
        slot.zoom(to: .around(gesture.location(in: slot.content), half: bounds.size), animated: true)
    }

    override func side(at touch: CGPoint) -> CGFloat {
        guard turnsPages(), slots[current]?.zoomScale ?? 1 == 1 else { return 0 }
        let x = touch.x - contentOffset.x
        return x < bounds.width * 0.3 ? -1 : x > bounds.width * 0.7 ? 1 : 0
    }

    override func turn(_ side: CGFloat) {
        let target = (goal ?? (contentOffset.x / bounds.width).rounded() * bounds.width) + side * bounds.width
        guard target >= 0, target < contentSize.width else { return }
        goal = target
        setContentOffset(CGPoint(x: target, y: 0), animated: true)
    }

    override func scrollViewDidEndScrollingAnimation(_ scrollView: UIScrollView) { goal = nil }

    override func scrollViewWillBeginDragging(_ scrollView: UIScrollView) {
        goal = nil
        super.scrollViewWillBeginDragging(scrollView)
    }
}

private extension CGRect {
    /// Half of the screen around a point, to zoom in to twice the size.
    static func around(_ point: CGPoint, half size: CGSize) -> CGRect {
        CGRect(x: point.x - size.width / 4, y: point.y - size.height / 4, width: size.width / 2, height: size.height / 2)
    }
}
