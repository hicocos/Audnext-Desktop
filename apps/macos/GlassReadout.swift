import AppKit

/// Overlays live inside the current window. The native slider keeps focus,
/// mouse capture and accessibility. Text follows the value without animation.
@MainActor
class GlassReadout: NSView {
    private let lens = GlassLens()
    private let reveal = GlassSpring()
    private weak var source: NSView?
    private var anchor: CGFloat = 0
    private var leaving = false
    private var expiry: Timer?
    fileprivate var travel: CGFloat = 0
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    func present(above view: NSView, at x: CGFloat, size: NSSize) {
        guard let root = view.window?.contentView, !view.isHiddenOrHasHiddenAncestor else { dismiss(); return }
        let width = min(size.width, root.bounds.width - 14)
        guard width > 84, root.bounds.height > size.height else { return }
        let track = view.convert(view.bounds, to: root)
        let left = max(7, min(root.bounds.width-width-7, x-width/2)).rounded()
        let top = root.isFlipped ? track.minY - size.height : track.maxY
        frame = NSRect(x: left, y: min(max(2,top),root.bounds.height-size.height-2).rounded(),
                       width: width, height: size.height)
        source = view
        anchor = max(18, min(width-18, x-left))
        leaving = false
        if superview !== root {
            for case let other as GlassReadout in root.subviews where other !== self { other.dismiss() }
            reveal.settled = nil
            reveal.set(0, in: self, animate: false)
            root.addSubview(self, positioned: .above, relativeTo: nil)
            reveal.settled = { [weak self] in
                if let self, self.leaving { self.removeFromSuperview() }
            }
        } else if travel != 0 && Glass.moves {
            reveal.set(min(0.78,reveal.value), in: self, animate: false)
        }
        reveal.set(1, in: self)
        needsDisplay = true
    }

    func linger(_ seconds: TimeInterval) {
        expiry?.invalidate()
        let timer = Timer(timeInterval: seconds, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.dismiss(animated: true) }
        }
        expiry = timer
        RunLoop.main.add(timer, forMode: .common)
    }

    func dismiss(animated: Bool = false) {
        expiry?.invalidate()
        expiry = nil
        guard superview != nil else { return }
        leaving = true
        if animated, Glass.moves, reveal.value > 0 {
            reveal.set(0, in: self, curve: AUD_SPRING_LEAVE)
        } else {
            reveal.set(0, in: self, animate: false)
        }
    }
    override func viewWillMove(toSuperview newSuperview: NSView?) {
        if newSuperview == nil {
            expiry?.invalidate()
            expiry = nil
            reveal.settled = nil
            reveal.set(0, in: self, animate: false)
            lens.clear()
            source = nil
        }
        super.viewWillMove(toSuperview: newSuperview)
    }
    private var backdrop: GlassPlane? {
        guard Glass.clear else { return nil }
        var owner = source
        while let view = owner {
            if let plane = (view as? GlassSource)?.glassPlane {
                return GlassPlane(scene: plane.scene, frame: convert(plane.frame, from: view))
            }
            owner = view.superview
        }
        return nil
    }
    override func draw(_ dirtyRect: NSRect) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        context.saveGState()
        defer { context.restoreGState() }
        let t = min(1.04, max(0, reveal.value))
        context.setAlpha(min(1,t*1.3))
        context.translateBy(x: anchor + (t-1)*travel*14, y: bounds.height + 7*(1-t))
        context.scaleBy(x: 0.91+0.09*t, y: 0.8+0.2*t)
        context.translateBy(x: -anchor, y: -bounds.height)
        context.beginTransparencyLayer(auxiliaryInfo: nil)
        defer { context.endTransparencyLayer() }
        if !lens.draw(self, as: .readout, radius: 18, inset: 5, source: backdrop) {
            let card = NSBezierPath(roundedRect: bounds.insetBy(dx: 5.5, dy: 5.5), xRadius: 17, yRadius: 17)
            Palette.color(0x102F3B).setFill()
            card.fill()
            NSColor.white.withAlphaComponent(0.36).setStroke()
            card.stroke()
        }
        drawContent()
    }
    func drawContent() {}
}

final class SeekHint: GlassReadout {
    private var name = ""
    private var detail = ""
    private var change = ""
    private var fraction: CGFloat = 0
    private var ruler: CGImage?
    private var nearBookmark = false

    func set(_ album: Album, at time: Int64, span: Timeline.Span, cut: String, pin: Int64?, delta: Int64, fine: Int64?) {
        let offset = span.start, end = span.end
        name = album.title
        detail = span.previewTime(time-offset)
        fraction = CGFloat(time-offset) / CGFloat(max(1,end-offset))
        if span.label != "本集", let i = album.chapterIndex(at: time), time < album.chapters[i].end {
            let chapter = album.chapters[i]
            let start = max(offset, chapter.offset)
            name = "\(i+1)   \(chapter.name)"
            detail += " · 本章 " + span.previewTime(time-start)
            fraction = CGFloat(time-start) / CGFloat(max(1,min(end,chapter.end)-start))
        }
        if !span.label.isEmpty {
            let clock = span.previewTime(time-offset)
            detail = cut.isEmpty ? "\(span.label) \(clock) / \(span.previewTime(end-offset))" : "\(cut) \(clock) · 可手动收听"
        }
        nearBookmark = pin != nil
        if let pin {
            name = "书签 \(span.previewTime(pin-offset)) · " + name
        }
        ruler = nil
        if let fine {
            let shift = time-offset-fine
            ruler = GlassScene.ruler(end-offset,at:time-offset,origin:fine,glass:Glass.clear)
            change = shift == 0 ? "当前位置" : (shift < 0 ? "−" : "+") +
                String(format:"%.3f 秒",Double(abs(shift))/1000)
            detail = "精调  " + timestamp(time-offset) + String(format:".%03lld",(time-offset)%1000) + "    Esc 取消"
        } else if span.duration < 60_000, abs(delta)%1_000 != 0 {
            change = (delta < 0 ? "−" : "+") + String(format:"%.3f 秒",Double(abs(delta))/1_000)
        } else {
            let seconds = abs(delta) / 1000
            let amount = seconds < 60 ? "\(seconds) 秒" : timestamp(abs(delta))
            change = delta == 0 ? "当前位置" : (delta < 0 ? "−" : "+") + (seconds == 0 ? "不足 1 秒" : amount)
        }
        needsDisplay = true
    }

    override func drawContent() {
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingTail
        let badge: [NSAttributedString.Key: Any] = [
            .font: NSFont.monospacedDigitSystemFont(ofSize: 11,weight: .semibold),
            .foregroundColor: Palette.mint
        ]
        let size = (change as NSString).size(withAttributes: badge)
        let pill = NSRect(x: bounds.width-35-size.width, y: 14, width: size.width+15, height: 20)
        Palette.mint.withAlphaComponent(0.14).setFill()
        NSBezierPath(roundedRect: pill, xRadius: 10, yRadius: 10).fill()
        (change as NSString).draw(at: NSPoint(x: pill.minX+7.5, y: pill.midY-size.height/2), withAttributes: badge)
        if let icon = Artwork.icon(nearBookmark ? "bookmark":"audio-lines",16) {
            Artwork.draw(icon,rect:NSRect(x:20,y:16,width:16,height:16),
                         color:nearBookmark ? Palette.color(0xFFC3A6):Palette.mint)
        }
        (name as NSString).draw(in: NSRect(x: 43,y: 15,width: max(0,pill.minX-50),height: 21),
            withAttributes: [.font: NSFont.systemFont(ofSize: 14,weight: .semibold),
                             .foregroundColor: NSColor.white,.paragraphStyle: style])
        (detail as NSString).draw(in: NSRect(x: 20,y: 38,width: bounds.width-(ruler == nil ? 105:40),height: 20),
            withAttributes: [.font: NSFont.monospacedDigitSystemFont(ofSize: 13,weight: .medium),
                             .foregroundColor: Palette.mint,.paragraphStyle: style])
        if let ruler {
            Glass.paint(ruler,in:NSRect(x:20,y:57,width:bounds.width-40,height:24))
            return
        }
        ("Shift 精调" as NSString).draw(at:NSPoint(x:bounds.width-76,y:39),withAttributes:[
            .font:NSFont.systemFont(ofSize:11,weight:.medium),.foregroundColor:NSColor.white.withAlphaComponent(0.82)])
        var bar = NSRect(x: 20, y: 61, width: bounds.width-40, height: 3)
        NSColor.white.withAlphaComponent(0.23).setFill()
        NSBezierPath(roundedRect: bar, xRadius: 1.5, yRadius: 1.5).fill()
        bar.size.width *= min(1,max(0,fraction))
        Palette.mint.setFill()
        NSBezierPath(roundedRect: bar, xRadius: 1.5, yRadius: 1.5).fill()
    }
}

final class SkipReadout: GlassReadout {
    private var label = ""

    func acknowledge(_ direction: Int64, moved: Int64, on slider: NSSlider) {
        guard let root = slider.window?.contentView else { return }
        let seconds = (moved+500)/1000
        let sign = direction < 0 ? "−" : "+"
        if moved == 0 { label = direction < 0 ? "已到开头" : "已到末尾" }
        else { label = sign + (seconds > 0 ? "\(seconds) 秒" : "不足 1 秒") }
        travel = CGFloat(direction)
        let center = slider.convert(slider.bounds, to: root).midX + travel*54
        present(above: slider, at: center, size: NSSize(width: 134, height: 48))
        linger(0.78)
    }
    override func drawContent() {
        let attributes: [NSAttributedString.Key: Any] = [
            .font: NSFont.monospacedDigitSystemFont(ofSize: 15,weight: .semibold),
            .foregroundColor: NSColor.white
        ]
        let size = (label as NSString).size(withAttributes: attributes)
        let left = (bounds.width-size.width-31)/2
        if let icon = Artwork.icon(travel < 0 ? "chevron-left":"chevron-right",18) {
            for i in 0...1 {
                let opacity: CGFloat = (travel < 0) == (i == 0) ? 1 : 0.52
                Artwork.draw(icon, rect: NSRect(x: left+CGFloat(7*i),y: 15,width: 18,height: 18),
                             color: Palette.mint.withAlphaComponent(opacity))
            }
        }
        (label as NSString).draw(at: NSPoint(x: left+31,y: bounds.midY-size.height/2), withAttributes: attributes)
    }
}

/// A receipt for wheel and keyboard changes. Only shows the value returned
/// by the player, including when the change could not be saved.
final class RateReadout: GlassReadout {
    private var scope = ""
    private var amount = ""
    private var error = false

    func show(_ rate: AudRate, on button: NSButton, failed: Bool = false) {
        guard rate.token != 0, let root = button.window?.contentView, button.window?.isVisible == true else { return }
        error = failed
        scope = failed ? "未保存" : (rate.independent != 0 ? "本书倍速":"默认倍速")
        amount = String(format: "%.2f×",Double(rate.percent)/100)
        let x = button.convert(button.bounds,to: root).midX
        present(above:button,at:x,size:NSSize(width:158,height:50))
        linger(failed ? 1.8:0.95)
    }
    override func drawContent() {
        let accent = error ? Palette.color(0xFFB3AD):Palette.mint
        let style: [NSAttributedString.Key:Any] = [.font:NSFont.systemFont(ofSize:13,weight:.medium),
                                                  .foregroundColor:accent]
        let number: [NSAttributedString.Key:Any] = [.font:NSFont.monospacedDigitSystemFont(ofSize:17,weight:.semibold),
                                                   .foregroundColor:NSColor.white]
        let left = (scope as NSString).size(withAttributes:style)
        let right = (amount as NSString).size(withAttributes:number)
        let x = round((bounds.width-left.width-right.width-12)/2)
        (scope as NSString).draw(at:NSPoint(x:x,y:bounds.midY-left.height/2),withAttributes:style)
        (amount as NSString).draw(at:NSPoint(x:x+left.width+12,y:bounds.midY-right.height/2),withAttributes:number)
    }
}
