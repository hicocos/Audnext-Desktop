import AppKit

/// A preview of one adjacent book. The visible text comes from the current
/// page and never triggers a thumbnail request or a change of playback.
final class FeaturePeek: NSView {
    private let lens = GlassLens()
    private let arrival = GlassSpring()
    private var book = ""
    private var step = 1
    private var fraction: CGFloat = 0
    private var leaving = false

    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    override init(frame: NSRect) {
        super.init(frame:frame)
        isHidden = true
        setAccessibilityElement(false)
        arrival.settled = { [weak self] in
            if let self, leaving {
                isHidden = true
                book = ""
                lens.clear()
            }
        }
    }
    required init?(coder: NSCoder) { return nil }

    func show(_ title: String, step: Int, fraction: CGFloat) {
        book = title
        self.step = step
        self.fraction = fraction
        leaving = false
        isHidden = false
        arrival.set(1,in:self)
        needsDisplay = true
    }
    func dismiss(animated: Bool) {
        leaving = true
        arrival.set(0,in:self,animate:animated && !isHidden,curve:AUD_SPRING_LEAVE)
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let ctx = NSGraphicsContext.current?.cgContext, !bounds.isEmpty else { return }
        let t = max(0,min(1,arrival.value))
        ctx.saveGState()
        defer { ctx.restoreGState() }
        ctx.setAlpha(t)
        let offset = Glass.moves ? (1-t)*CGFloat(step)*12 : 0
        ctx.translateBy(x:bounds.midX+offset,y:bounds.midY)
        ctx.scaleBy(x:0.93+0.07*t,y:0.82+0.18*t)
        ctx.translateBy(x:-bounds.midX,y:-bounds.midY)
        ctx.beginTransparencyLayer(auxiliaryInfo:nil)
        defer { ctx.endTransparencyLayer() }
        if !Glass.clear || !lens.draw(self,as:.readout,radius:17) {
            Palette.color(0x102F3B).setFill()
            NSBezierPath(roundedRect:bounds,xRadius:17,yRadius:17).fill()
        }
        let cue = step > 0 ? "下一本" : "上一本"
        if let icon = Artwork.icon(step > 0 ? "chevron-right":"chevron-left",12) {
            Artwork.draw(icon,rect:NSRect(x:14,y:11,width:12,height:12),color:Palette.mint)
        }
        let style: [NSAttributedString.Key: Any] = [
            .font:NSFont.systemFont(ofSize:11.5,weight:.medium), .foregroundColor:Palette.mint]
        (cue as NSString).draw(at:NSPoint(x:30,y:10),withAttributes:style)
        let help = (fraction >= 1 ? "松开切换" : "继续拖动") as NSString
        help.draw(at:NSPoint(x:bounds.width-15-help.size(withAttributes:style).width,y:10),withAttributes:style)
        let line = NSMutableParagraphStyle()
        line.lineBreakMode = .byTruncatingTail
        (book as NSString).draw(in:NSRect(x:14,y:29,width:bounds.width-28,height:23),
            withAttributes:[.font:NSFont.systemFont(ofSize:15,weight:.semibold),
                            .foregroundColor:NSColor.white,.paragraphStyle:line])
        var track = NSRect(x:15,y:58,width:bounds.width-30,height:3)
        NSColor.white.withAlphaComponent(0.22).setFill()
        NSBezierPath(roundedRect:track,xRadius:1.5,yRadius:1.5).fill()
        let width = track.width * fraction
        if step > 0 { track.origin.x += track.width-width }
        track.size.width = width
        Palette.mint.setFill()
        NSBezierPath(roundedRect:track,xRadius:1.5,yRadius:1.5).fill()
    }
}
