import AppKit

/// Freeze the anchor when the editor opens. The preview never seeks or
/// changes the saved rule, including while the slider is being dragged.
struct SkipSample {
    let duration: Int64
    let elapsed: Int64?
    let unit: String

    static func clock(_ milliseconds: Int64) -> String {
        let value = timestamp(milliseconds)
        return milliseconds < 3_600_000 ? String(value.dropFirst(3)) : value
    }
}

extension PlaybackController {
    func skipSample(for book: Album) -> SkipSample? {
        guard active, album?.key == book.key else { return nil }
        let at = transportPosition
        // A track queue treats a complete selected episode as a chapter,
        // even when the book's printed chapters cross audio files.
        if queue.track != 0, segment.upper > segment.lower {
            return SkipSample(duration: segment.upper-segment.lower,elapsed: at-segment.lower,unit: "本集")
        }
        guard let index = book.chapterIndex(at:at), at < book.chapters[index].end else { return nil }
        let chapter = book.chapters[index]
        return SkipSample(duration: chapter.end-chapter.offset,elapsed: at-chapter.offset,unit: "本章")
    }
}

final class SkipPreview: NSView {
    private let left = GlassSpring()
    private let right = GlassSpring()
    private let gripA = GlassSpring()
    private let gripB = GlassSpring()
    private var tracking: NSTrackingArea?
    private var duration: Int64 = 0
    private var windowState: Int32 = -1
    private var cutStart: Int64 = 0
    private var cutEnd: Int64 = 0
    private var active: Bool?
    private var grab: CGFloat = 0
    var change: (Bool,Int) -> Void = { _,_ in }
    private var title = ""
    private var time = ""
    private var point: CGFloat?
    private var valid = false
    private var warning = false

    override var isFlipped: Bool { true }
    override var intrinsicContentSize: NSSize { NSSize(width:290,height:54) }

    func show(_ sample: SkipSample, window span: AudSkipWindow?) {
        let total = max(1,sample.duration)
        let animate = active == nil && valid && self.duration == total &&
            window?.isVisible == true && !isHiddenOrHasHiddenAncestor
        self.duration = sample.duration
        windowState = span?.state ?? -1
        cutStart = span?.start ?? 0
        cutEnd = span?.end ?? total
        if !editable { releaseGrip() }
        valid = span != nil
        warning = span?.state == 2
        point = sample.elapsed.map { CGFloat($0)/CGFloat(total) }
        if let span {
            let length = span.end-span.start
            let amount = length < 1000 ? "不足 1 秒" : SkipSample.clock(length)
            title = sample.unit + "可听 " + amount
            left.set(CGFloat(span.start)/CGFloat(total),in:self,animate:animate)
            right.set(CGFloat(span.end)/CGFloat(total),in:self,animate:animate)
        } else { title = "等待输入" }
        let duration = SkipSample.clock(total)
        if let elapsed = sample.elapsed {
            time = "打开时 " + SkipSample.clock(elapsed) + " / " + duration
        } else { time = "原长 " + duration }
        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
        setAccessibilityLabel(title + "，" + time)
        toolTip = editable ? "拖动左端调片头，右端调片尾。竖线是打开面板时的位置。":nil
        needsDisplay = true
    }

    private var editable: Bool { duration>1000 && (windowState == 0 || windowState == 1) }
    private var travel: CGFloat { max(1,bounds.width-40) }
    private func endpoints() -> (CGFloat,CGFloat) {
        let a = 20 + min(1,max(0,left.value))*travel
        let b = max(a,20 + min(1,max(0,right.value))*travel)
        return (a,b)
    }

    private func pointGrip(_ side: Bool?, held: Bool = false) {
        let amount: CGFloat = held ? 1 : 0.55
        gripA.set(side == true ? amount:0,in:self,curve:AUD_SPRING_PRESS)
        gripB.set(side == false ? amount:0,in:self,curve:AUD_SPRING_PRESS)
        needsDisplay = true
    }
    private func releaseGrip() {
        active = nil
        pointGrip(nil)
    }
    override func viewDidHide() { super.viewDidHide(); releaseGrip() }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect:.zero,options:[.inVisibleRect,.activeInKeyWindow,.mouseEnteredAndExited,.mouseMoved],
                                  owner:self,userInfo:nil)
        addTrackingArea(area)
        tracking = area
    }
    override func resetCursorRects() {
        super.resetCursorRects()
        if editable && bounds.width > 50 {
            addCursorRect(NSRect(x:0,y:20,width:bounds.width,height:32),cursor:.resizeLeftRight)
        }
    }
    override func mouseEntered(with event: NSEvent) { mouseMoved(with:event) }
    override func mouseMoved(with event: NSEvent) {
        guard active == nil, editable else { return }
        let p = convert(event.locationInWindow,from:nil)
        let (a,b) = endpoints()
        pointGrip(p.y >= 20 ? p.x < (a+b)*0.5:nil)
    }
    override func mouseExited(with event: NSEvent) {
        if active == nil { pointGrip(nil) }
    }
    private func begin(_ x: CGFloat) {
        guard editable else { return }
        let (a,b) = endpoints()
        let first = x < (a+b)*0.5
        let centre = first ? a:b
        let inset = max(0,10-(b-a)*0.5)
        active = first
        let held = abs(x-centre+(first ? inset:-inset)) <= 13
        let destination = 20 + CGFloat(first ? cutStart:cutEnd)/CGFloat(duration)*travel
        grab = held ? x-destination:0
        pointGrip(first,held:true)
        if !held { move(x) }
    }
    private func move(_ x: CGFloat) {
        guard let first = active, editable else { return }
        let at = Double((x-20-grab)/travel)
        let other = UInt32((first ? duration-cutEnd:cutStart)/1000)
        let seconds = aud_skip_drag(duration,other,first ? at:1-at)
        if seconds >= 0 { change(first,Int(seconds)) }
    }
    override func mouseDown(with event: NSEvent) {
        let p = convert(event.locationInWindow,from:nil)
        if p.y >= 20 { begin(p.x) }
    }
    override func mouseDragged(with event: NSEvent) { move(convert(event.locationInWindow,from:nil).x) }
    override func mouseUp(with event: NSEvent) {
        move(convert(event.locationInWindow,from:nil).x)
        releaseGrip()
    }

    func previewGrip() {
        guard CommandLine.arguments.contains("--offline-smoke") else { return }
        let (a,_) = endpoints()
        begin(a)
        move(a+travel*0.125)
        releaseGrip()
    }

    override func draw(_ dirtyRect: NSRect) {
        let font = NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .medium)
        let attrs: [NSAttributedString.Key:Any] = [.font:font,.foregroundColor:Palette.secondary]
        let width = (time as NSString).size(withAttributes:attrs).width
        (time as NSString).draw(at:NSPoint(x:bounds.width-width,y:1),withAttributes:attrs)
        (title as NSString).draw(in:NSRect(x:0,y:0,width:max(1,bounds.width-width-5),height:18),withAttributes:[
            .font:NSFont.monospacedDigitSystemFont(ofSize:13,weight:.semibold),
            .foregroundColor:warning ? Palette.danger:Palette.accent])
        let (a,b) = endpoints()
        guard bounds.width >= 96, bounds.width < 2000 else { return }
        if Glass.clear && editable {
            let scale = min(2,window?.backingScaleFactor ?? 1)
            let spec = AudGlassTrim(width:UInt32((bounds.width*scale).rounded()),height:UInt32((32*scale).rounded()),
                                    scale:Float(scale),start:Float(left.value),end:Float(right.value),
                                    pin:Float(point ?? -1),left:Float(gripA.value),right:Float(gripB.value),
                                    dark:Glass.dark(self) ? 1:0,state:windowState)
            if let image = GlassScene.trim(spec) {
                Glass.paint(image,in:NSRect(x:0,y:20,width:bounds.width,height:32))
                return
            }
        }
        let rail = NSRect(x:20,y:31,width:travel,height:10)
        let shape = NSBezierPath(roundedRect:rail,xRadius:5,yRadius:5)
        Palette.secondary.withAlphaComponent(0.21).setFill()
        shape.fill()
        guard valid else { return }
        NSGraphicsContext.saveGraphicsState()
        shape.addClip()
        Palette.track.setFill()
        NSRect(x:a,y:rail.minY,width:b-a,height:rail.height).fill()
        NSGraphicsContext.restoreGraphicsState()
        if let point {
            let x = 20 + min(1,max(0,point))*travel
            let mark = NSRect(x:x-2.5,y:rail.midY-8,width:5,height:16)
            Palette.paper.setFill()
            NSBezierPath(roundedRect:mark,xRadius:2.5,yRadius:2.5).fill()
            Palette.ink.setFill()
            NSBezierPath(roundedRect:mark.insetBy(dx:1.5,dy:1.5),xRadius:1,yRadius:1).fill()
        }
        if editable {
            let extra = max(0,10-(b-a)*0.5)
            for x in [a-extra,b+extra] {
                let grip = NSBezierPath(roundedRect:NSRect(x:x-7,y:25,width:14,height:22),xRadius:6,yRadius:6)
                Palette.paper.setFill()
                grip.fill()
                Palette.accent.setStroke()
                grip.lineWidth = 1.5
                grip.stroke()
                Palette.accent.setFill()
                for dx: CGFloat in [-2,1] { NSRect(x:x+dx,y:32,width:1.5,height:8).fill() }
            }
        }
    }
}
