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
            !view.isHiddenOrHasHiddenAncestor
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
