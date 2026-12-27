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
    private var title = ""
    private var time = ""
    private var point: CGFloat?
    private var valid = false
    private var warning = false

    override var isFlipped: Bool { true }
    override var intrinsicContentSize: NSSize { NSSize(width: 290,height: 40) }

    func show(_ sample: SkipSample, window span: AudSkipWindow?) {
        let total = max(1,sample.duration)
        let animate = valid && window?.isVisible == true && !isHiddenOrHasHiddenAncestor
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
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        let font = NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .medium)
        let attrs: [NSAttributedString.Key:Any] = [.font:font,.foregroundColor:Palette.secondary]
        let width = (time as NSString).size(withAttributes:attrs).width
        (time as NSString).draw(at:NSPoint(x:bounds.width-width,y:1),withAttributes:attrs)
        (title as NSString).draw(in:NSRect(x:0,y:0,width:max(1,bounds.width-width-5),height:18),withAttributes:[
            .font:NSFont.monospacedDigitSystemFont(ofSize:13,weight:.semibold),
            .foregroundColor:warning ? Palette.danger:Palette.accent])
        let rail = NSRect(x:0,y:25,width:bounds.width,height:9)
        let shape = NSBezierPath(roundedRect:rail,xRadius:4.5,yRadius:4.5)
        Palette.secondary.withAlphaComponent(0.21).setFill()
        shape.fill()
        guard valid else { return }
        let first = min(1,max(0,left.value))
        let last = min(1,max(first,right.value))
        let w = bounds.width
        let active = NSRect(x: w*first,y:rail.minY,width:w*(last-first),height:rail.height)
        NSGraphicsContext.saveGraphicsState()
        shape.addClip()
        if Glass.clear && !active.isEmpty {
            NSGradient(starting:Palette.track,ending:Palette.track.blended(withFraction:0.22,of:Palette.mint) ?? Palette.track)?
                .draw(in:active,angle:0)
        } else {
            Palette.track.setFill()
            active.fill()
        }
        NSGraphicsContext.restoreGraphicsState()
        if let point {
            let x = min(w-2.5,max(2.5,w*point))
            let mark = NSRect(x:x-2.5,y:rail.midY-8,width:5,height:16)
            Palette.paper.setFill()
            NSBezierPath(roundedRect:mark,xRadius:2.5,yRadius:2.5).fill()
            Palette.ink.setFill()
            NSBezierPath(roundedRect:mark.insetBy(dx:1.5,dy:1.5),xRadius:1,yRadius:1).fill()
        }
    }
}
