import AppKit
import QuartzCore

/// Keep AppKit's normal activation and tab chain. Only unmodified navigation
/// keys belong to this two-column list. Editing in the search field stays native.
@MainActor
final class SettingsCategory: DeskButton {
    var navigate: (DeskButton,UInt16) -> Bool = { _,_ in false }
    override var acceptsFirstResponder: Bool { isEnabled }
    override func keyDown(with event: NSEvent) {
        if event.modifierFlags.intersection([.command,.control,.option,.shift]).isEmpty,
           navigate(self,event.keyCode) { return }
        super.keyDown(with: event)
    }
}

@MainActor
enum SettingsMotion {
    /// A category change reveals only its visible actions. Animate the
    /// presentation layers, keeping scroll positions and key focus stable.
    static func reveal(_ views: [NSView], direction: CGFloat = 1) {
        let key = "audnext.settings.arrival"
        for (index, view) in views.prefix(8).enumerated() {
            guard Glass.moves, !view.isHiddenOrHasHiddenAncestor, view.window?.isVisible == true else {
                view.layer?.removeAnimation(forKey: key)
                continue
            }
            view.wantsLayer = true
            guard let layer = view.layer else { continue }
            let previous = layer.animation(forKey: key) == nil ? nil : layer.presentation()
            let slide = CABasicAnimation(keyPath: "transform.translation.y")
            slide.fromValue = previous?.transform.m42 ?? -12*direction
            slide.toValue = 0
            slide.duration = 0.29
            let fade = CABasicAnimation(keyPath: "opacity")
            fade.fromValue = previous?.opacity ?? 0.35
            fade.toValue = layer.opacity
            fade.duration = 0.19
            let arrival = CAAnimationGroup()
            arrival.animations = [slide,fade]
            arrival.duration = 0.29
            let lag = min(0.094, Double(index) * 0.023)
            arrival.beginTime = layer.convertTime(CACurrentMediaTime(),from:nil) + lag
            arrival.fillMode = .backwards
            arrival.timingFunction = CAMediaTimingFunction(controlPoints: 0.18,0.77,0.27,1)
            layer.add(arrival,forKey:key)
        }
    }
}
