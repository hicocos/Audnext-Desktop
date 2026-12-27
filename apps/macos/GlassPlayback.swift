import AppKit
import QuartzCore

/// The light sits below the whole group, outside the five controls.
/// Crossing a gap changes its opacity target without resetting its velocity.
final class TransportLight: NSView {
    private let lens = GlassLens()
    private let horizontal = GlassSpring()
    private let brightness = GlassSpring()
    private let pressure = GlassSpring()
    private weak var owner: NSButton?
    private let diameter = GlassSpring()
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    func install(on host: NSView, keys: [DeskButton]) {
        guard let first = keys.first else { return }
        setAccessibilityElement(false)
        host.addSubview(self, positioned: .below, relativeTo: first)
        for key in keys { key.transportLight = self }
    }

    func target(_ control: DeskButton, event: NSEvent?, down: Bool = false) {
        guard Glass.clear, Glass.moves, window?.isVisible == true, !isHiddenOrHasHiddenAncestor,
              control.isEnabled, !bounds.isEmpty else { exit(control); return }
        owner = control
        diameter.set(control.kind == .main ? 1:0, in: self, animate: brightness.value > 0.02)
        let local = convert(control.bounds, from: control)
        var center = local.midX
        if let event, event.window === window {
            center += min(2.4,max(-2.4,(convert(event.locationInWindow, from:nil).x-center)*0.14))
        }
        horizontal.set(center, in: self, animate: brightness.value > 0.02, curve: AUD_SPRING_NAV)
        brightness.set(1, in: self, curve: AUD_SPRING_LIGHT)
        pressure.set(down ? 1 : 0, in: self, curve: down ? AUD_SPRING_PRESS : AUD_SPRING_CONTROL)
        needsDisplay = true
    }

    func exit(_ control: DeskButton) {
        guard owner === control else { return }
        owner = nil
        brightness.set(0, in: self, curve: AUD_SPRING_LEAVE)
        pressure.set(0, in: self)
        needsDisplay = true
    }

    func clear() {
        owner = nil
        brightness.set(0, in: self, animate: false)
        pressure.set(0, in: self, animate: false)
        horizontal.set(0, in: self, animate: false)
        diameter.set(0, in: self, animate: false)
        lens.clear()
        needsDisplay = true
    }
    override func viewDidHide() { super.viewDidHide(); clear() }
    override func setFrameSize(_ newSize: NSSize) {
        if newSize != frame.size { clear() }
        super.setFrameSize(newSize)
    }

    override func draw(_ dirtyRect: NSRect) {
        guard Glass.moves, Glass.clear, brightness.value > 0.01,
              let context = NSGraphicsContext.current?.cgContext else { return }
        let amount = min(1,brightness.value)
        let stretch = min(13,abs(horizontal.velocity)*0.009)
        let size: CGFloat = min(43 + 9 * diameter.value, bounds.height-4)
        let width = size + stretch + pressure.value*3
        let height = size - stretch*0.26 - pressure.value*3
        let center = min(bounds.width - width/2, max(width/2,horizontal.value))
        let rect = NSRect(x: center-width/2, y: bounds.midY-height/2, width: width, height: height)
        context.saveGState()
        context.setAlpha(amount)
        lens.draw(self, rect: rect, as: .keyLight, radius: height/2, inset: 1)
        context.restoreGState()
    }
}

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
final class ShelfPlayButton: DeskButton, GlassSource {
    weak var cover: ShelfCover?
    var glassPlane: GlassPlane? { cover?.plane(in:self) }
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

/// The icon and its hit target remain stationary while the glass samples
/// the original cover, with the same centre crop as the printed image.
@MainActor
final class CoverPlaybackKey: DeskButton, GlassSource {
    private weak var cover: CoverArt?
    private var progress: CGFloat?
    var glassPlane: GlassPlane? {
        guard let cover, let jacket = cover.jacket, let image = cover.image,
              image.size.width > 0, image.size.height > 0 else { return nil }
        let crop = convert(cover.bounds, from: cover)
        let ratio = max(crop.width / image.size.width, crop.height / image.size.height)
        let w = image.size.width * ratio, h = image.size.height * ratio
        return GlassPlane(scene: jacket, frame: NSRect(x: crop.midX-w/2, y: crop.midY-h/2, width: w, height: h))
    }

    init(_ art: CoverArt) {
        super.init(title: "播放",target:nil,action:nil,kind:.main,glyph:"play-fill")
        cover = art
        art.playbackKey = self
        opticalRole = .coverKey
        iconOnly = true
        iconSize = 18
    }
    required init?(coder: NSCoder) { return nil }

    func align() {
        guard let cover else { return }
        let rect = cover.frame
        let side = min(48,max(32,round(rect.width * 0.25)))
        let edge = round(side * 0.24)
        frame = NSRect(x:rect.maxX-edge-side, y:rect.maxY-edge-side, width:side, height:side)
        needsDisplay = true
    }

    func update(_ play: DeskButton, state: Int32, at: Int64, length: Int64) {
        isHidden = !play.isEnabled
        isEnabled = play.isEnabled
        if title != play.title || toolTip == nil {
            title = play.title
            setAccessibilityLabel(title + "当前专辑")
            toolTip = play.toolTip
        }
        showPlayback(state)
        let fraction = length > 0 && (1...4).contains(state)
            ? min(1,max(0,CGFloat(at)/CGFloat(length))) : nil
        if progress != fraction {
            progress = fraction
            needsDisplay = true
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        guard let progress, bounds.width >= 30 else { return }
        let r = bounds.width * 0.40625
        let center = NSPoint(x:bounds.midX,y:bounds.midY)
        let arc = NSBezierPath()
        let top: CGFloat = isFlipped ? -90:90
        let direction: CGFloat = isFlipped ? 1:-1
        arc.lineWidth = max(1.5,bounds.width/24)
        arc.lineCapStyle = .round
        arc.appendArc(withCenter:center,radius:r,startAngle:top,endAngle:top+direction*360,clockwise:!isFlipped)
        NSColor.white.withAlphaComponent(0.20).setStroke()
        arc.stroke()
        if progress > 0 {
            arc.removeAllPoints()
            arc.appendArc(withCenter:center,radius:r,startAngle:top,endAngle:top+direction*360*progress,clockwise:!isFlipped)
            Palette.mint.setStroke()
            arc.stroke()
        }
    }
}
