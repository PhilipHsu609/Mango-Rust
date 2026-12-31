import SwiftUI

@main
struct MangoApp: App {
    @State private var model = AppModel()

    var body: some Scene {
        WindowGroup {
            Group {
                if model.server == nil { LoginView() } else { LibraryView() }
            }
            .environment(model)
            .tint(.accent)
            .preferredColorScheme(.dark)
        }
    }
}

/// Catppuccin Mocha, as on the website.
extension Color {
    static let base = Color(red: 0x18 / 255, green: 0x18 / 255, blue: 0x25 / 255)
    static let surface = Color(red: 0x31 / 255, green: 0x32 / 255, blue: 0x44 / 255)
    static let accent = Color(red: 0xcb / 255, green: 0xa6 / 255, blue: 0xf7 / 255)
}
