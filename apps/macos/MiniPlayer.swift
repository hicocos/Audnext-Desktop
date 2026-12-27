import AppKit
import QuartzCore

/// The top or bottom edge nearest the user stays put. Keep the system
/// title bar, its drag area, and the floating level through both layouts.
@MainActor
enum MiniPlayer {
    static let width: CGFloat = 506
    static let fullHeight: CGFloat = 192
    static let lineHeight: CGFloat = 110

    static func time(_ at: Int64, total: Int64, label: String) -> String {
        let elapsed = min(max(0, at), max(1, total))
        let prefix = label.isEmpty ? "" : label + " "
        if total < 3_600_000 {
            return prefix + String(timestamp(elapsed).suffix(5)) + " / " + String(timestamp(total).suffix(5))
        }
        let progress = min(100, Int(100 * Double(elapsed) / Double(max(1, total))))
        return prefix + timestamp(elapsed) + " · " + String(progress) + "%"
    }

    static func resize(_ window: NSWindow, singleLine: Bool) {
        let height = singleLine ? lineHeight : fullHeight
        let field = window.screen?.visibleFrame ?? NSScreen.main?.visibleFrame
        let current = window.frame
        let size = window.frameRect(forContentRect: NSRect(x: 0, y: 0, width: width, height: height)).size
        var frame = NSRect(origin: current.origin, size: size)
        if let field {
            if current.midY > field.midY {
                frame.origin.y = current.maxY - size.height
            }
            frame.origin.x = max(field.minX, min(frame.minX, field.maxX - size.width))
            frame.origin.y = max(field.minY, min(frame.minY, field.maxY - size.height))
        }
        if current != frame { window.setFrame(frame, display: false) }
    }

    /// Native layout commits immediately. Reversing mid-flight samples the
    /// presentation layer and replaces each short animation at the same key.
    static func reveal(_ view: NSView, offset: CGFloat, delay: Double, scale: CGFloat = 1) {
        let key = "audnext.mini.reveal"
        guard let layer = view.layer, Glass.moves, !view.isHiddenOrHasHiddenAncestor,
              view.window?.isVisible == true else {
            view.layer?.removeAnimation(forKey: key)
            return
        }
        let current = layer.animation(forKey: key) != nil ? layer.presentation() : nil
        var transform = CATransform3DMakeTranslation(0, offset, 0)
        transform = CATransform3DScale(transform, scale, scale, 1)
        let lift = CABasicAnimation(keyPath: "transform")
        lift.fromValue = NSValue(caTransform3D: current?.transform ?? transform)
        lift.toValue = NSValue(caTransform3D: layer.transform)
        let fade = CABasicAnimation(keyPath: "opacity")
        fade.fromValue = current?.opacity ?? 0.42
        fade.toValue = layer.opacity
        let group = CAAnimationGroup()
        group.animations = [lift, fade]
        group.beginTime = layer.convertTime(CACurrentMediaTime(), from: nil) + delay
        group.fillMode = .backwards
        group.duration = 0.30
        group.timingFunction = CAMediaTimingFunction(controlPoints: 0.17, 0.88, 0.28, 1)
        layer.add(group, forKey: key)
    }
}

/// Animate the chevron about the middle of the key and leave the hit area
/// alone. The bar distinguishes folding the player from leaving the window.
@MainActor
final class MiniFoldButton: DeskButton {
    private let angle = GlassSpring()
    private var folded = false

    init(target: AnyObject, action: Selector) {
        super.init(title: "", target: target, action: action, kind: .round, height: 32)
        reflect(false)
    }
    required init?(coder: NSCoder) { return nil }

    func reflect(_ value: Bool) {
        let moved = folded != value
        folded = value
        let label = value ? "展开小窗" : "收为单行"
        toolTip = label + " (⌘⌥C)"
        setAccessibilityLabel(label)
        angle.set(value ? 1 : 0, in: self, animate: moved, curve: AUD_SPRING_NAV)
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        let fraction = Glass.moves ? angle.value : (folded ? CGFloat(1) : 0)
        let y = (isFlipped ? CGFloat(1) : -1) * (1 - 2 * fraction)
        let x = bounds.midX, mid = bounds.midY
        let path = NSBezierPath()
        path.lineWidth = 1.65
        path.lineCapStyle = .round
        path.lineJoinStyle = .round
        path.move(to: NSPoint(x: x - 6, y: mid + 5.5 * y))
        path.line(to: NSPoint(x: x + 6, y: mid + 5.5 * y))
        path.move(to: NSPoint(x: x - 5, y: mid - 5 * y))
        path.line(to: NSPoint(x: x, y: mid))
        path.line(to: NSPoint(x: x + 5, y: mid - 5 * y))
        (hovering || isHighlighted ? Palette.accent : Palette.secondary).setStroke()
        path.stroke()
    }
}
