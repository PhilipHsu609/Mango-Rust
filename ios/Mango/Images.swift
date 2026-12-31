import ImageIO
import SwiftUI

enum Images {
    /// Covers that were shown, ready to draw. Pages are not kept here: they are large.
    private static let covers: NSCache<NSURL, UIImage> = {
        let cache = NSCache<NSURL, UIImage>()
        cache.totalCostLimit = 128 << 20
        return cache
    }()

    static func keptCover(_ url: URL) -> UIImage? { covers.object(forKey: url as NSURL) }

    static func cover(_ url: URL, from server: Server) async throws -> UIImage {
        if let image = keptCover(url) { return image }
        let image = try await load(url, from: server, width: 400)
        covers.setObject(image, forKey: url as NSURL, cost: Int(image.size.width * image.size.height * 4))
        return image
    }

    /// Loads and decodes away from the main thread, so scrolling never waits for it.
    static func load(_ url: URL, from server: Server, width: Double) async throws -> UIImage {
        let data = try await server.data(url)
        try Task.checkCancellation()
        return try await decode(data, width: width)
    }

    /// Decodes at no more than `width` pixels across, whatever the height.
    static func decode(_ data: Data, width: Double) async throws -> UIImage {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let info = CGImageSourceCopyPropertiesAtIndex(source, 0, nil) as? [CFString: Any],
              let across = info[kCGImagePropertyPixelWidth] as? Double,
              let down = info[kCGImagePropertyPixelHeight] as? Double,
              let image = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                  kCGImageSourceCreateThumbnailFromImageAlways: true,
                  kCGImageSourceCreateThumbnailWithTransform: true,
                  kCGImageSourceShouldCacheImmediately: true,
                  kCGImageSourceThumbnailMaxPixelSize: (max(across, down) * min(1, width / across)).rounded(.up),
              ] as CFDictionary)
        else { throw URLError(.cannotDecodeContentData) }
        return UIImage(cgImage: image)
    }
}

struct Cover: View {
    @Environment(AppModel.self) private var model
    let path: String
    @State private var image: UIImage?

    var body: some View {
        let url = model.server?.url(path)?.absoluteURL
        Color.surface
            .aspectRatio(2 / 3, contentMode: .fit)
            .overlay {
                if let shown = image ?? url.flatMap(Images.keptCover) {
                    Image(uiImage: shown).resizable().scaledToFill()
                }
            }
            .clipped()
            .task(id: url) {
                guard let url, let server = model.server else { return }
                image = try? await Images.cover(url, from: server)
            }
    }
}
