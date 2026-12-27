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
            let divider = label.isEmpty ? " / " : "/"
            return prefix + String(timestamp(elapsed).suffix(5)) + divider + String(timestamp(total).suffix(5))
        }
        if !label.isEmpty { return prefix + timestamp(elapsed) }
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

/// Two caustics travel along the inside of the window rim. Their size is
/// fixed, so neither the refracted jacket nor the window is redrawn when
/// the user scrubs. Positions use the visible book, episode or chapter.
@MainActor
final class MiniRim: NSView {
    private let top = CALayer(), bottom = CALayer()
    private lazy var caustic = GlassScene.readingRim()
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        setAccessibilityElement(false)
        for strip in [top,bottom] {
            strip.bounds = CGRect(x: 0, y: 0, width: 176, height: 16)
            strip.opacity = 0
            layer?.addSublayer(strip)
        }
        bottom.setAffineTransform(CGAffineTransform(scaleX: -1, y: -1))
    }
    required init?(coder: NSCoder) { return nil }

    override func viewDidHide() { super.viewDidHide(); reset() }
    func reset() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for strip in [top,bottom] where strip.opacity > 0 {
            strip.removeAllAnimations()
            strip.opacity = 0
        }
        CATransaction.commit()
    }

    func follow(_ fraction: CGFloat, levels: UInt64, preview: Bool) {
        guard Glass.clear, Glass.moves, bounds.width > 226, bounds.height > 52,
              window?.occlusionState.contains(.visible) == true, !isHiddenOrHasHiddenAncestor,
              preview || levels != 0, let caustic else { reset(); return }
        let energy = Float(aud_glass_light_level(levels))
        let amount: Float = preview ? 0.96 : energy * 0.77
        if amount < 0.01 { reset(); return }
        let center = 113 + (bounds.width - 226) * max(0,min(1,fraction))
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        for strip in [top,bottom] {
            let point = strip === top ? CGPoint(x:center,y:14) : CGPoint(x:bounds.width-center,y:bounds.height-14)
            let opacity = strip === top ? amount : amount * 0.64
            if strip.contents == nil { strip.contents = caustic }
            let visible = strip.opacity > 0
            let shown = strip.presentation()
            if point.y != strip.position.y || abs(strip.position.x-point.x) > 0.18 {
                let from = shown?.position.x ?? strip.position.x
                strip.position = point
                if visible {
                    let shift = CABasicAnimation(keyPath: "position.x")
                    shift.fromValue = from
                    shift.toValue = point.x
                    shift.duration = preview ? 0.115 : 0.32
                    shift.timingFunction = CAMediaTimingFunction(name: .easeOut)
                    strip.add(shift,forKey:"audnext.rim.position")
                }
            }
            if abs(opacity-strip.opacity) > 0.008 {
                let fade = CABasicAnimation(keyPath: "opacity")
                fade.fromValue = shown?.opacity ?? strip.opacity
                fade.toValue = opacity
                fade.duration = opacity > strip.opacity ? 0.17 : 0.38
                strip.opacity = opacity
                strip.add(fade,forKey:"audnext.rim.light")
            }
        }
    }
}
