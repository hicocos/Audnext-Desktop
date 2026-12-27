import AppKit
import QuartzCore

/// Only the foreground moves. The original NSButton keeps its responder
/// chain, tooltip, accessible action and the cached lighting underneath.
@MainActor
final class GlassPlayback {
    private var state: Int32 = -1
    private var visibleMix: Float = 0
    private var startMix: Float = 0
    private var began = 0.0
    private var clock: Timer?
    private var drawnAt: Int32?
    private var image: CGImage?

    private func running(_ view: NSView) -> Bool {
        Glass.moves && view.window?.isVisible == true && view.window?.isMiniaturized == false &&
            !view.isHiddenOrHasHiddenAncestor && !view.visibleRect.isEmpty
    }

    func receive(_ next: Int32, in view: NSView) {
        guard next != state else {
            if state == 1 && clock == nil && running(view) { view.needsDisplay = true }
            return
        }
        let animate = state >= 0 && running(view)
        state = next
        startMix = visibleMix
        began = animate ? CACurrentMediaTime() : 0
        drawnAt = nil
        view.needsDisplay = true
    }

    func suspend() {
        clock?.invalidate()
        clock = nil
        image = nil
        drawnAt = nil
        began = 0
        visibleMix = state == 1 || state == 2 ? 1 : 0
        startMix = visibleMix
    }

    func paint(_ view: NSView) -> Bool {
        guard Glass.enabled, state >= 0 else { suspend(); return false }
        let now = CACurrentMediaTime()
        if began == 0 && state == 1 {
            startMix = 1
            began = now - 0.48
        }
        let elapsed = (now - began) * 1000
        let animate = running(view) && (state == 1 || elapsed < 480)
        let ms: Int32 = animate ? Int32(min(2_000_000_000, max(0, elapsed))) : -1
        if drawnAt != ms {
            image = GlassScene.playIcon(state, from: startMix, elapsed: ms, mix: &visibleMix)
            drawnAt = ms
        }
        if !animate {
            clock?.invalidate()
            clock = nil
        } else if clock == nil {
            let timer = Timer(timeInterval: 1.0/60, repeats: true) { [weak self, weak view] timer in
                MainActor.assumeIsolated {
                    guard let self, let view, self.running(view) else {
                        timer.invalidate()
                        self?.suspend()
                        return
                    }
                    view.needsDisplay = true
                }
            }
            RunLoop.main.add(timer, forMode: .common)
            clock = timer
        }
        guard let image else { return false }
        Glass.paint(image, in: view.bounds)
        return true
    }
}

/// Only the artwork grows into place. The native action has its final
/// bounds from the first frame and disappears immediately on reuse.
final class ShelfPlayButton: DeskButton {
    private let arrival = GlassSpring()
    func reveal(_ show: Bool) {
        guard show == isHidden else { return }
        isHidden = !show
        arrival.set(show ? 1:0, in:self, animate:show && !isHiddenOrHasHiddenAncestor)
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard Glass.moves, arrival.value != 1, let context = NSGraphicsContext.current?.cgContext else {
            super.draw(dirtyRect)
            return
        }
        let t = max(0,min(1.04,arrival.value))
        context.saveGState()
        context.setAlpha(min(1,0.46+0.72*t))
        context.translateBy(x:bounds.midX,y:bounds.midY+(isFlipped ? 1:-1)*2.5*(1-t))
        context.scaleBy(x:0.84+0.16*t,y:0.77+0.23*t)
        context.translateBy(x:-bounds.midX,y:-bounds.midY)
        context.beginTransparencyLayer(auxiliaryInfo:nil)
        super.draw(dirtyRect)
        context.endTransparencyLayer()
        context.restoreGState()
    }
}

/// Arrow keys move within a row or column and invoke the same action as
/// clicking the new choice. Modified keys remain available to the app.
final class PresetButton: DeskButton {
    override var acceptsFirstResponder: Bool { isEnabled }
    override func keyDown(with event: NSEvent) {
        if event.modifierFlags.intersection([.command,.control,.option,.shift]).isEmpty {
            var owner = superview
            while let view = owner {
                if let grid = view as? GlassChoiceGrid, grid.step(from:self,key:event.keyCode) { return }
                owner = view.superview
            }
        }
        super.keyDown(with:event)
    }
}
