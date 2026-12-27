import AppKit
import QuartzCore

/// A single current-book jacket bridges the two layouts. Its image is the
/// existing NSImage. No window snapshots, media calls or background copies.
@MainActor
final class CoverTransition: NSView {
    private weak var destination: NSView?
    private weak var content: NSView?
    private let card = CoverArt()
    private var clock: Timer?
    private var start = 0.0
    private var duration = 0.36
    private var phase: CGFloat = 0
    private var startPhase: CGFloat = 0
    private var endPhase: CGFloat = 1
    private var interrupted: CGFloat?
    private var from = NSRect.zero
    private var to = NSRect.zero
    private var extent = NSSize.zero
    private var entering = false
    private var returning = false
    private var swapping = false
    private var previewScene: GlassScene?
    private var appearing = false
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.shadowColor = NSColor.black.cgColor
        layer?.shadowOffset = CGSize(width:0,height:-4)
        card.border = true
        addSubview(card)
        setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { return nil }

    func origin(_ cover: CoverArt, in host: NSView) -> NSRect? {
        // Interrupt at the presented frame, even for a quick second click.
        let placed = superview === host ? frame : nil
        let reversing = placed != nil ? phase:nil
        stop()
        interrupted = reversing
        guard Glass.moves, host.window?.isVisible == true else { return nil }
        if let placed { return placed }
        guard !cover.isHiddenOrHasHiddenAncestor, !cover.bounds.isEmpty else { return nil }
        return cover.convert(cover.bounds, to: host)
    }

    static func picture(_ view: NSView) -> NSImage? {
        (view as? CoverArt)?.image ?? (view as? ShelfCover)?.image ?? (view as? NSImageView)?.image
    }

    static func artwork(_ view: NSView) -> NSRect {
        (view as? ShelfCover)?.artwork ?? view.bounds
    }

    static func visible(_ view: NSView, in window: NSWindow) -> Bool {
        guard Glass.moves, window.isVisible, view.window === window, !view.isHiddenOrHasHiddenAncestor,
              view.bounds.width > 8, view.bounds.height > 8, let image = picture(view), !image.isTemplate else { return false }
        let frame = artwork(view)
        let visible = view.visibleRect.intersection(frame)
        return visible.width >= frame.width*0.88 && visible.height >= frame.height*0.88
    }

    func layoutSource(_ cover: ShelfCover, in host: NSView) -> NSRect? {
        guard let window = host.window, Self.visible(cover,in:window) else { return nil }
        let reversing = swapping && superview === host && card.image === cover.image
        let rect = reversing ? frame : cover.convert(cover.artwork,to:host)
        let progress = reversing ? phase : nil
        stop()
        interrupted = progress
        return rect
    }

    // An upgrade from the list thumbnail to grid resolution belongs to
    // this same verified row. Swap in place without restarting the motion.
    func upgrade(_ previous: NSImage, to next: NSImage) {
        if swapping, card.image === previous { card.image = next }
    }

    func move(from origin: NSRect?, to cover: NSView, in host: NSView,
              entering: Bool, reveal content: NSView? = nil, swapping: Bool = false, scene: GlassScene? = nil) {
        guard Glass.moves, let window = host.window, window.isVisible, let image = Self.picture(cover) else { return }
        host.layoutSubtreeIfNeeded()
        guard Self.visible(cover,in:window) else { return }
        let resumed = interrupted
        stop()
        returning = content == nil
        self.swapping = swapping
        previewScene = scene
        self.entering = entering
        self.content = content
        destination = cover
        extent = host.bounds.size
        to = cover.convert(Self.artwork(cover),to:host)
        appearing = origin == nil
        from = origin ?? to.insetBy(dx: to.width*0.035,dy:to.height*0.035).offsetBy(dx:0,dy:7)
        // The highlight reverses at its current position just like the print.
        endPhase = swapping ? (entering ? 1:0) : returning || (!entering && from.width > to.width) ? 0:1
        startPhase = resumed ?? (1-endPhase)
        duration = max(0.14, (swapping ? 0.30:0.36) * Double(abs(endPhase-startPhase)))
        frame = from
        card.image = image
        host.addSubview(self, positioned: .above, relativeTo: nil)
        cover.alphaValue = 0
        cover.superview?.needsDisplay = true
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
        guard elapsed < duration, Glass.moves, let destination,
              !destination.isHiddenOrHasHiddenAncestor, window?.isVisible == true,
              let host = superview, host.bounds.size == extent else { stop(); return }
        // A reusable collection item may have scrolled or acquired a
        // different cover while this layer was in flight.
        let rect = destination.convert(Self.artwork(destination),to:host)
        guard destination.window === window, Self.picture(destination) === card.image,
              abs(rect.midX-to.midX)<2, abs(rect.midY-to.midY)<2,
              abs(rect.width-to.width)<2, abs(rect.height-to.height)<2 else { stop(); return }
        let t = CGFloat(min(1,elapsed/duration))
        let ease = 1 - pow(1-t,3) * (1+1.5*t)
        let arc = 4*t*(1-t)*min(1,CGFloat(duration)/0.34)
        phase = startPhase+(endPhase-startPhase)*t
        let w = from.width+(to.width-from.width)*ease
        let h = from.height+(to.height-from.height)*ease
        let x = from.midX+(to.midX-from.midX)*ease
        let y = from.midY+(to.midY-from.midY)*ease + (host.isFlipped ? -1:1)*arc*6
        frame = NSRect(x:x-w/2,y:y-h/2,width:w,height:h)
        card.frame = bounds
        let targetRadius = (destination as? CoverArt)?.corner ?? (destination as? ShelfCover)?.corner ?? 6
        let startRadius: CGFloat = returning ? 10 : (entering ? 10: min(16,from.width/10))
        card.corner = startRadius+(targetRadius-startRadius)*ease
        if Glass.clear, let jacket = (destination as? CoverArt)?.jacket ?? previewScene {
            if card.jacket !== jacket { card.jacket = jacket }
            let width = min(280,max(48,to.width.rounded()))
            let height = min(360,max(48,(width*to.height/to.width).rounded()))
            let spec = AudGlassLens(width:UInt32(width),height:UInt32(height),scale:1,
                                    left:0,top:0,scene_width:0,scene_height:0,radius:0,
                                    inset:Float(phase),role:Glass.Role.crossing.rawValue,dark:0)
            card.flightBand = jacket.render(spec)
        }
        if let layer {
            // Keep the shadow under the moving jacket. Painting its final
            // footprint early leaves a dark empty block on the album.
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            layer.shadowRadius = min(17,h*0.078)
            layer.shadowOpacity = Glass.clear ? Float(0.22+0.12*arc):0
            layer.shadowPath = CGPath(roundedRect:bounds,cornerWidth:card.corner,cornerHeight:card.corner,transform:nil)
            CATransaction.commit()
        }
        card.needsDisplay = true
        let alpha = min(1,ease*1.6)
        content?.alphaValue = 0.54+0.46*alpha
        if !returning, let byline = (destination as? CoverArt)?.byline {
            let below = host.isFlipped ? frame.maxY-to.maxY:to.minY-frame.minY
            byline.follow(overhang:below,reveal:min(1,max(0,1.34*ease-0.18)))
        }
        // Wait for the flying print to meet the mount before revealing its edge.
        let landed = min(1,max(0,(t-0.66)/0.34))
        let handoff = returning && !swapping ? 0:min(1,max(0,(t-0.81)/0.19))
        (destination as? CoverArt)?.backlight?.alphaValue = landed*landed*(3-2*landed)
        (destination as? CoverArt)?.playbackKey?.alphaValue = landed
        if swapping {
            (destination as? ShelfCover)?.setOverlayAlpha(landed)
            (destination.superview as? BookCell)?.followCover(overhang:frame.maxX-to.maxX,reveal:alpha)
        }
        destination.alphaValue = min(1,handoff*2.5)
        alphaValue = (appearing ? alpha:1)*(1-handoff)
    }
    func stop() {
        clock?.invalidate()
        clock = nil
        destination?.alphaValue = 1
        if swapping {
            (destination as? ShelfCover)?.setOverlayAlpha(1)
            (destination?.superview as? BookCell)?.followCover()
        }
        (destination as? CoverArt)?.byline?.follow()
        (destination as? CoverArt)?.backlight?.alphaValue = 1
        (destination as? CoverArt)?.playbackKey?.alphaValue = 1
        destination?.superview?.needsDisplay = true
        content?.alphaValue = 1
        destination = nil
        content = nil
        interrupted = nil
        swapping = false
        previewScene = nil
        card.image = nil
        card.jacket = nil
        card.flightBand = nil
        if superview != nil { removeFromSuperview() }
    }
}
