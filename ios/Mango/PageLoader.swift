import UIKit

/// Keeps a view with an image for the pages on the screen and a few around them.
/// Page numbers start at 1.
@MainActor
final class PageLoader {
    /// Gets a page and how many pixels wide it is needed.
    typealias Load = (Int, Double) async throws -> UIImage

    private(set) var views: [Int: PageView] = [:]
    private let load: Load
    /// An image has arrived, so others may be started.
    var onLoaded: () -> Void = {}
    private var loading: [Int: Task<Void, Never>] = [:]
    private var pause: Task<Void, Never>?

    init(load: @escaping Load) { self.load = load }

    /// `wanted` is in the order in which the pages are needed. `make` places new views.
    ///
    /// On a slow connection, pages loaded side by side would all arrive late, including
    /// the one on the screen. So those on the screen load one by one; then two at once,
    /// so that a fast connection does not wait for the disk in between.
    func show(_ wanted: [Int], onScreen: ClosedRange<Int>, pixels: Double, make: (Int, PageView) -> Void) {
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
            views[number] = view
            make(number, view)
        }
        if pause != nil { return }
        for number in wanted {
            if loading.keys.contains(where: onScreen.contains) || (!onScreen.contains(number) && loading.count >= 2) { return }
            guard loading[number] == nil, let view = views[number], view.needsImage else { continue }
            loading[number] = Task { [weak self, load] in
                let image = try? await load(number, pixels)
                // A cancelled page is no longer in `loading`, or loads again already.
                guard let self, !Task.isCancelled else { return }
                view.show(image)
                loading[number] = nil
                onLoaded()
            }
        }
    }

    /// Loads nothing until the slider rests, so that pages passed on the way are skipped.
    func waitForRest() {
        pause?.cancel()
        pause = Task { [weak self] in
            guard (try? await Task.sleep(for: .milliseconds(120))) != nil else { return }
            self?.pause = nil
            self?.onLoaded()
        }
    }

    func stop() {
        pause?.cancel()
        loading.values.forEach { $0.cancel() }
        loading = [:]
    }
}

/// One page: its number until the image is there.
final class PageView: UIImageView {
    private(set) var failed = false
    private let number: Int
    private let label = UILabel()

    var needsImage: Bool { image == nil && !failed }

    init(number: Int) {
        self.number = number
        super.init(frame: .zero)
        contentMode = .scaleAspectFit
        backgroundColor = UIColor(white: 0.1, alpha: 1)
        label.textColor = .lightGray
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
        accessibilityValue = failed ? "Could not be loaded" : "Loaded"
        if failed { label.text = "Page \(number) could not be loaded.\nTap to try again." }
    }
}
