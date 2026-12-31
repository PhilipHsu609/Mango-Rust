import SwiftUI

/// The colors of one theme, from the same palettes as the website.
struct Shades {
    let base, raised, surface, ink, accent, problem: UInt32
}

enum Palette: String, CaseIterable, Identifiable {
    case catppuccin, gruvbox, rosePine = "rose-pine", dracula

    var id: Self { self }
    var name: String {
        switch self {
        case .catppuccin: "Catppuccin"
        case .gruvbox: "Gruvbox"
        case .rosePine: "Rosé Pine"
        case .dracula: "Dracula"
        }
    }

    var dark: Shades {
        switch self {
        case .catppuccin: Shades(base: 0x181825, raised: 0x1e1e2e, surface: 0x313244, ink: 0xcdd6f4, accent: 0xcba6f7, problem: 0xf38ba8)
        case .gruvbox: Shades(base: 0x1d2021, raised: 0x282828, surface: 0x3c3836, ink: 0xebdbb2, accent: 0xfe8019, problem: 0xfc6045)
        case .rosePine: Shades(base: 0x191724, raised: 0x1f1d2e, surface: 0x26233a, ink: 0xe0def4, accent: 0xebbcba, problem: 0xeb6f92)
        case .dracula: Shades(base: 0x21222c, raised: 0x282a36, surface: 0x44475a, ink: 0xf8f8f2, accent: 0xbd93f9, problem: 0xff736d)
        }
    }

    var light: Shades {
        switch self {
        case .catppuccin: Shades(base: 0xeff1f5, raised: 0xe6e9ef, surface: 0xccd0da, ink: 0x4c4f69, accent: 0x8839ef, problem: 0xc52540)
        case .gruvbox: Shades(base: 0xfbf1c7, raised: 0xf2e5bc, surface: 0xebdbb2, ink: 0x3c3836, accent: 0xaf3a03, problem: 0x9d0006)
        case .rosePine: Shades(base: 0xfaf4ed, raised: 0xf2e9e1, surface: 0xdfdad9, ink: 0x464261, accent: 0x286983, problem: 0x8d5872)
        case .dracula: Shades(base: 0xfffbeb, raised: 0xece9df, surface: 0xcfcfde, ink: 0x1f1f1f, accent: 0x644ac9, problem: 0xaf392b)
        }
    }

    /// Follows the brightness of the view it is used in.
    func color(_ shade: KeyPath<Shades, UInt32>) -> Color {
        let dark = dark[keyPath: shade], light = light[keyPath: shade]
        return Color(uiColor: UIColor { traits in
            let value = traits.userInterfaceStyle == .dark ? dark : light
            return UIColor(
                red: CGFloat(value >> 16) / 255, green: CGFloat(value >> 8 & 0xff) / 255,
                blue: CGFloat(value & 0xff) / 255, alpha: 1
            )
        })
    }
}

enum Brightness: String, CaseIterable {
    case dark, light, system

    var scheme: ColorScheme? {
        switch self {
        case .dark: .dark
        case .light: .light
        case .system: nil
        }
    }
}

/// How pages are arranged in the reader.
struct Arrangement: Equatable {
    var paged: Bool
    var doublePages: Bool
    var coverAlone: Bool
    var rightToLeft: Bool
}

/// Kept on this device, like the website keeps them in the browser.
@MainActor @Observable
final class Settings {
    static let shared = Settings()

    var palette: Palette { didSet { store.set(palette.rawValue, forKey: "palette") } }
    var brightness: Brightness { didSet { store.set(brightness.rawValue, forKey: "brightness") } }
    /// Points between pages.
    var gap: Double { didSet { store.set(gap, forKey: "gap") } }
    var arrangement: Arrangement {
        didSet {
            store.set(arrangement.paged, forKey: "paged")
            store.set(arrangement.doublePages, forKey: "doublePages")
            store.set(arrangement.coverAlone, forKey: "coverAlone")
            store.set(arrangement.rightToLeft, forKey: "rightToLeft")
        }
    }

    @ObservationIgnored private let store = UserDefaults.standard

    private init() {
        let store = UserDefaults.standard
        store.register(defaults: ["gap": 5.0, "coverAlone": true])
        palette = store.string(forKey: "palette").flatMap(Palette.init) ?? .catppuccin
        brightness = store.string(forKey: "brightness").flatMap(Brightness.init) ?? .dark
        gap = store.double(forKey: "gap")
        arrangement = Arrangement(
            paged: store.bool(forKey: "paged"), doublePages: store.bool(forKey: "doublePages"),
            coverAlone: store.bool(forKey: "coverAlone"), rightToLeft: store.bool(forKey: "rightToLeft")
        )
    }
}

@MainActor
extension Color {
    static var base: Color { Settings.shared.palette.color(\.base) }
    static var raised: Color { Settings.shared.palette.color(\.raised) }
    static var surface: Color { Settings.shared.palette.color(\.surface) }
    static var ink: Color { Settings.shared.palette.color(\.ink) }
    static var accent: Color { Settings.shared.palette.color(\.accent) }
    static var problem: Color { Settings.shared.palette.color(\.problem) }
}
