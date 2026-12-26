import AppKit

// One native reader window owns the current device profile. Never change
// macOS system preferences. Returning to the login screen restores defaults.
@MainActor
enum ReadingStyle {
    static let standard = AudDisplay(theme: 0, percent: 100, cover: 124, clock: 0, caption: 1)
    static var current = standard
    static var width: CGFloat { CGFloat(current.cover) }
    static var height: CGFloat { (width * 152 / 124).rounded() }
    static var tile: NSSize { NSSize(width: width + 14, height: height + 30 + text(40)) }
    static func text(_ base: CGFloat) -> CGFloat { base * CGFloat(current.percent) / 100 }

    static func apply(_ value: AudDisplay) -> Bool {
        let last = current
        current = value
        if last.theme != value.theme {
            switch value.theme {
            case 1: NSApp.appearance = NSAppearance(named: .aqua)
            case 2: NSApp.appearance = NSAppearance(named: .darkAqua)
            default: NSApp.appearance = nil
            }
        }
        return value.cover != last.cover || value.percent != last.percent
    }
}
