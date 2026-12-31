import UIKit

/// All pages of an entry below each other, with zoom. Only the pages on the screen and
/// the next few have a view and an image. Page numbers start at 1.
final class PageScrollView: UIScrollView, UIScrollViewDelegate {
    var onPage: (Int) -> Void = { _ in }
    var onEnd: (Bool) -> Void = { _ in }
    var onTap: () -> Void = {}
    var onDrag: () -> Void = {}

    private static let gap: CGFloat = 5
    private static let ahead = 4
    /// Room below the last page for the buttons shown at the end.
    private static let endSpace: CGFloat = 220

    private let sizes: [PageSize]
    private let load: (Int, Double) async throws -> UIImage
    private let content = UIView()
    private var layout: PageLayout
    private var page: Int
    private var atEnd = false
    private var views: [Int: PageView] = [:]
    private var loading: [Int: Task<Void, Never>] = [:]
    private var loadLater: Task<Void, Never>?

    /// `load` gets a page and how many pixels wide it is needed.
    init(sizes: [PageSize], page: Int, load: @escaping (Int, Double) async throws -> UIImage) {
        self.sizes = sizes
        self.page = page
        self.load = load
        layout = PageLayout(sizes: sizes, width: 0, gap: Self.gap)
        super.init(frame: .zero)
        delegate = self
        maximumZoomScale = 4
        contentInsetAdjustmentBehavior = .never
        showsHorizontalScrollIndicator = false
        backgroundColor = .black
        addSubview(content)

        let double = UITapGestureRecognizer(target: self, action: #selector(doubleTapped))
        double.numberOfTapsRequired = 2
        let single = UITapGestureRecognizer(target: self, action: #selector(tapped))
        single.require(toFail: double)
        addGestureRecognizer(double)
        addGestureRecognizer(single)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("Not used") }

    func stop() {
        loadLater?.cancel()
        loading.values.forEach { $0.cancel() }
        loading = [:]
    }

    /// Shows a page picked with the slider. Loading waits until the slider rests, so
    /// that pages passed on the way are not loaded.
    func go(to page: Int) {
        loadLater?.cancel()
        loadLater = Task { [weak self] in
            guard (try? await Task.sleep(for: .milliseconds(120))) != nil else { return }
            self?.loadLater = nil
            self?.update()
        }
        move(to: page)
    }

    // MARK: Layout

    override func layoutSubviews() {
        super.layoutSubviews()
        guard bounds.width > 0 else { return }
        if layout.size.width != bounds.width { fitWidth() }
        update()
    }

    /// On opening, and when the phone is turned. Stays on the same page.
    private func fitWidth() {
        let page = page
        zoomScale = 1
        layout = PageLayout(sizes: sizes, width: bounds.width, gap: Self.gap)
        content.frame = CGRect(origin: .zero, size: layout.size)
        contentSize = layout.size
        contentInset = UIEdgeInsets(top: window?.safeAreaInsets.top ?? 0, left: 0, bottom: Self.endSpace, right: 0)
        for (number, view) in views { view.frame = layout.frames[number - 1] }
        move(to: page)
    }

    private func move(to page: Int) {
        let top = page == 1 ? -contentInset.top : layout.frames[page - 1].minY * zoomScale
        let lowest = max(contentSize.height + contentInset.bottom - bounds.height, -contentInset.top)
        setContentOffset(CGPoint(x: contentOffset.x, y: min(top, lowest)), animated: false)
    }

    private func update() {
        let top = contentOffset.y / zoomScale
        let bottom = (contentOffset.y + bounds.height) / zoomScale

        let current = layout.current(from: top, to: bottom) + 1
        if current != page {
            page = current
            // Not while SwiftUI is updating, which may have moved the pages.
            DispatchQueue.main.async { [self] in onPage(page) }
        }
        let end = contentOffset.y + bounds.height > contentSize.height + Self.endSpace / 2
        if end != atEnd {
            atEnd = end
            DispatchQueue.main.async { [self] in onEnd(atEnd) }
        }
        let shown = layout.pages(from: top, to: bottom)
        loadPages(shown.lowerBound + 1...shown.upperBound + 1)
    }

    // MARK: Loading

    /// Loads in reading order. On a slow connection, pages loaded side by side would all
    /// arrive late, including the one on the screen.
    private func loadPages(_ shown: ClosedRange<Int>) {
        var wanted = Array(shown.lowerBound...min(shown.upperBound + Self.ahead, sizes.count))
        if shown.lowerBound > 1 { wanted.append(shown.lowerBound - 1) }

        for (number, view) in views where !wanted.contains(number) {
            view.removeFromSuperview()
            views[number] = nil
        }
        for (number, task) in loading where !wanted.contains(number) {
            task.cancel()
            loading[number] = nil
        }
        for number in wanted where views[number] == nil {
            let view = PageView(number: number)
            view.frame = layout.frames[number - 1]
            content.addSubview(view)
            views[number] = view
        }
        if loadLater != nil { return }
        for number in wanted {
            // One by one on the screen; then two at once ahead, so a fast connection
            // does not wait for the disk in between.
            if loading.keys.contains(where: shown.contains) || (!shown.contains(number) && loading.count >= 2) { return }
            guard loading[number] == nil, let view = views[number], view.needsImage else { continue }
            start(number, view)
        }
    }

    private func start(_ number: Int, _ view: PageView) {
        // Twice the screen, to stay sharp when zoomed in.
        let pixels = bounds.width * traitCollection.displayScale * 2
        loading[number] = Task { [weak self, load] in
            let image = try? await load(number, pixels)
            // A cancelled page is no longer in `loading`, or loads again already.
            guard let self, !Task.isCancelled else { return }
            view.show(image)
            loading[number] = nil
            update()
        }
    }

    // MARK: Gestures

    func viewForZooming(in scrollView: UIScrollView) -> UIView? { content }

    func scrollViewWillBeginDragging(_ scrollView: UIScrollView) { onDrag() }

    @objc private func tapped(_ gesture: UITapGestureRecognizer) {
        let point = gesture.location(in: content)
        if let failed = views.values.first(where: { $0.failed && $0.frame.contains(point) }) {
            failed.retry()
            update()
        } else {
            onTap()
        }
    }

    @objc private func doubleTapped(_ gesture: UITapGestureRecognizer) {
        if zoomScale > 1 { return setZoomScale(1, animated: true) }
        let point = gesture.location(in: content)
        let size = CGSize(width: bounds.width / 2, height: bounds.height / 2)
        zoom(to: CGRect(x: point.x - size.width / 2, y: point.y - size.height / 2, width: size.width, height: size.height), animated: true)
    }
}

/// One page: its number until the image is there.
private final class PageView: UIImageView {
    private(set) var failed = false
    private let number: Int
    private let label = UILabel()

    var needsImage: Bool { image == nil && !failed }

    init(number: Int) {
        self.number = number
        super.init(frame: .zero)
        contentMode = .scaleAspectFit
        backgroundColor = UIColor(white: 0.1, alpha: 1)
        label.textColor = .secondaryLabel
        label.numberOfLines = 0
        label.textAlignment = .center
        label.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        addSubview(label)
        isAccessibilityElement = true
        accessibilityLabel = "Page \(number)"
        retry()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("Not used") }

    func retry() {
        failed = false
        label.text = "\(number)"
    }

    func show(_ image: UIImage?) {
        failed = image == nil
        self.image = image
        label.isHidden = image != nil
        if failed { label.text = "Page \(number) could not be loaded.\nTap to try again." }
    }
}
