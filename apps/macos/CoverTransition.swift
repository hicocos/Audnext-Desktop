import AppKit
import QuartzCore

/// A single current-book jacket bridges the two layouts. Its image is the
/// existing NSImage. No window snapshots, media calls or background copies.
@MainActor
final class CoverTransition: NSView {
    private weak var destination: CoverArt?
    private weak var content: NSView?
    private let card = CoverArt()
    private var clock: Timer?
    private var start = 0.0
    private var from = NSRect.zero
    private var to = NSRect.zero
    private var extent = NSSize.zero
    private var entering = false
    private var appearing = false
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override init(frame: NSRect) {
        super.init(frame: frame)
        card.border = true
        addSubview(card)
        setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { return nil }

    func origin(_ cover: CoverArt, in host: NSView) -> NSRect? {
        // Interrupt at the presented frame, even for a quick second click.
        let placed = superview === host ? frame : nil
        stop()
        guard Glass.moves, host.window?.isVisible == true else { return nil }
        if let placed { return placed }
        guard !cover.isHiddenOrHasHiddenAncestor, !cover.bounds.isEmpty else { return nil }
        return cover.convert(cover.bounds, to: host)
    }

    func move(from origin: NSRect?, to cover: CoverArt, in host: NSView,
              entering: Bool, reveal content: NSView) {
        guard Glass.moves, host.window?.isVisible == true, let image = cover.image else { return }
        host.layoutSubtreeIfNeeded()
        guard !cover.isHiddenOrHasHiddenAncestor, !cover.bounds.isEmpty else { return }
        self.entering = entering
        self.content = content
        destination = cover
        extent = host.bounds.size
        to = cover.convert(cover.bounds,to:host)
        appearing = origin == nil
        from = origin ?? to.insetBy(dx: to.width*0.035,dy:to.height*0.035).offsetBy(dx:0,dy:7)
        frame = from
        card.image = image
        host.addSubview(self, positioned: .above, relativeTo: nil)
        cover.alphaValue = 0
        start = CACurrentMediaTime()
        render(0)
        let timer = Timer(timeInterval: 1.0/60,repeats: true) { [weak self] timer in
            MainActor.assumeIsolated {
                guard let self else { timer.invalidate(); return }
                self.render(CACurrentMediaTime()-self.start)
            }
        }
        clock = timer
        RunLoop.main.add(timer, forMode: .common)
    }

    private func render(_ elapsed: Double) {
        guard elapsed < 0.34, Glass.moves, let destination,
              !destination.isHiddenOrHasHiddenAncestor, window?.isVisible == true,
              let host = superview, host.bounds.size == extent else { stop(); return }
        let t = CGFloat(min(1,elapsed/0.34))
        let ease = 1 - pow(1-t,3) * (1+1.5*t)
        let arc = 4*t*(1-t)
        let w = from.width+(to.width-from.width)*ease
        let h = from.height+(to.height-from.height)*ease
        let x = from.midX+(to.midX-from.midX)*ease
        let y = from.midY+(to.midY-from.midY)*ease-arc*6
        frame = NSRect(x:x-w/2,y:y-h/2,width:w,height:h)
        card.frame = bounds
        card.corner = entering ? 10+6*ease : 16-6*ease
        card.needsDisplay = true
        let alpha = min(1,ease*1.6)
        content?.alphaValue = 0.54+0.46*alpha
        alphaValue = appearing ? alpha : 1
    }
    func stop() {
        clock?.invalidate()
        clock = nil
        destination?.alphaValue = 1
        content?.alphaValue = 1
        destination = nil
        content = nil
        card.image = nil
        if superview != nil { removeFromSuperview() }
    }
}
