import AppKit

/// Keep the system slider's keyboard and accessibility actions. Preview
/// pointer movement in the clock, commit a drag only once on release.
@MainActor
final class Timeline: NSSlider {
    private var tracking: NSTrackingArea?
    fileprivate var marks: [Float] = []
    private let bubble = SeekHint(frame: .zero)
    private(set) var dragging = false
    private(set) var hover: Double?
    var preview: (Int64?) -> Void = { _ in }
    var onSeek: (Int64) -> Void = { _ in }
    var mediaKey = ""
    var emphasized: Bool { dragging || hover != nil || window?.firstResponder === self }

    override init(frame: NSRect) {
        super.init(frame: frame)
        cell = TrackCell()
        isContinuous = true
        minValue = 0
        maxValue = 1
        target = self
        action = #selector(changed)
        setAccessibilityLabel("收听位置")
        setContentHuggingPriority(.init(10), for: .horizontal)
    }
    required init?(coder: NSCoder) { return nil }
    override var intrinsicContentSize: NSSize { NSSize(width: 100, height: 22) }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: .zero, options: [.inVisibleRect, .activeInKeyWindow, .mouseEnteredAndExited, .mouseMoved],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }
    override func mouseEntered(with event: NSEvent) { mouseMoved(with: event) }
    override func mouseMoved(with event: NSEvent) {
        guard isEnabled, !dragging, maxValue > minValue else { return }
        let x = convert(event.locationInWindow, from: nil).x
        let padding = CGFloat(knobThickness) / 2
        let fraction = min(1, max(0, (x-padding) / max(1, bounds.width-2*padding)))
        showPreview(Int64(minValue + Double(fraction) * (maxValue-minValue)))
    }
    override func mouseExited(with event: NSEvent) { clearPreview() }
    func showPreview(_ target: Int64) {
        hover = Double(target)
        preview(target)
        needsDisplay = true
    }
    func showHint(_ album: Album, value: Int64, offset: Int64 = 0) {
        guard isEnabled, !isHiddenOrHasHiddenAncestor, let root = window?.contentView, maxValue > minValue else { return }
        let pad = CGFloat(knobThickness)/2
        let fraction = min(1, max(0, CGFloat((Double(value)-minValue)/(maxValue-minValue))))
        let track = convert(bounds, to: root)
        let anchor = track.minX + pad + (track.width-2*pad) * fraction
        let width = min(284, root.bounds.width-20)
        guard width >= 120 else { return }
        let x = max(10, min(root.bounds.width-width-10, anchor - width/2))
        let y = root.isFlipped ? track.minY-68 : track.maxY+4
        bubble.frame = NSRect(x: round(x), y: round(min(max(6,y),root.bounds.height-70)), width: width, height: 64)
        let at = min(max(0,offset+value), max(0,min(album.duration,offset+Int64(maxValue))-1))
        bubble.set(album, at: at, offset: offset)
        if bubble.superview !== root { root.addSubview(bubble, positioned: .above, relativeTo: nil) }
    }
    override func viewWillMove(toWindow newWindow: NSWindow?) {
        if newWindow == nil { bubble.removeFromSuperview() }
        super.viewWillMove(toWindow: newWindow)
    }
    override func viewDidHide() {
        super.viewDidHide()
        (cell as? TrackCell)?.invalidate()
        if bubble.superview != nil || hover != nil { clearPreview() }
    }
    func clearPreview() {
        bubble.removeFromSuperview()
        hover = nil
        if !dragging { preview(nil) }
        needsDisplay = true
    }
    override func mouseDown(with event: NSEvent) {
        guard isEnabled else { return }
        let key = mediaKey
        dragging = true
        (cell as? TrackCell)?.held(true, in: self)
        super.mouseDown(with: event)
        (cell as? TrackCell)?.held(false, in: self)
        dragging = false
        let destination = Int64(doubleValue)
        clearPreview()
        if isEnabled && mediaKey == key { onSeek(destination) }
    }
    @objc private func changed() {
        if dragging { preview(Int64(doubleValue)) }
        else { onSeek(Int64(doubleValue)) }
    }
    func update(value: Int64, duration: Int64, key: String, chapters: [Chapter], offset: Int64 = 0) {
        if mediaKey != key {
            mediaKey = key
            // Only normalized positions leave this view. A single-track
            // queue displays the chapters within its playback window.
            marks.removeAll(keepingCapacity: true)
            if duration > 0 {
                for chapter in chapters where chapter.offset > offset {
                    let local = chapter.offset - offset
                    if local >= duration { break }
                    marks.append(Float(local) / Float(duration))
                    if marks.count > 512 { marks.removeAll(); break }
                }
            }
            (cell as? TrackCell)?.invalidate()
            needsDisplay = true
            if hover != nil || bubble.superview != nil { clearPreview() }
        }
        guard !dragging else { return }
        let limit = Double(max(1, duration))
        if maxValue != limit { maxValue = limit }
        if doubleValue != Double(value) { doubleValue = Double(value) }
    }
}

/// A non-interactive overlay inside the current window. A separate panel
/// would take focus from the slider and interfere with thumb tracking.
private final class SeekHint: NSView {
    private var name = ""
    private var detail = ""
    private var fraction: CGFloat = 0
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    func set(_ album: Album, at time: Int64, offset: Int64) {
        name = album.title
        detail = timestamp(max(0,time-offset))
        fraction = CGFloat(time) / CGFloat(max(1,album.duration))
        if let i = album.chapterIndex(at: time), time < album.chapters[i].end {
            let chapter = album.chapters[i]
            let start = max(offset, chapter.offset)
            name = "\(i+1)   \(chapter.name)"
            detail += "   ·   本章 " + timestamp(max(0,time-start))
            fraction = CGFloat(time-start) / CGFloat(max(1,chapter.end-start))
        }
        needsDisplay = true
    }
    override func draw(_ dirtyRect: NSRect) {
        let card = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 13, yRadius: 13)
        Palette.color(0x102F3B).setFill()
        card.fill()
        NSColor.white.withAlphaComponent(0.24).setStroke()
        card.stroke()
        if let icon = Artwork.icon("audio-lines",16) {
            Artwork.draw(icon,rect: NSRect(x: 14, y: 10, width: 16, height: 16),color: Palette.mint)
        }
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingTail
        (name as NSString).draw(in: NSRect(x: 37,y: 9,width: bounds.width-51,height: 21),
            withAttributes: [.font: NSFont.systemFont(ofSize: 14,weight: .semibold),
                             .foregroundColor: NSColor.white,.paragraphStyle: style])
        (detail as NSString).draw(in: NSRect(x: 15,y: 31,width: bounds.width-30,height: 20),
            withAttributes: [.font: NSFont.monospacedDigitSystemFont(ofSize: 12,weight: .regular),
                             .foregroundColor: Palette.mint,.paragraphStyle: style])
        var track = NSRect(x: 15, y: 52, width: bounds.width-30, height: 2)
        NSColor.white.withAlphaComponent(0.23).setFill()
        track.fill()
        track.size.width *= min(1,max(0,fraction))
        Palette.mint.setFill()
        track.fill()
    }
}

/// Use the same track geometry and keyboard behavior in audio tool popovers.
final class MixerSlider: NSSlider {
    var graduations: UInt32 = 20
    private var tracking: NSTrackingArea?
    fileprivate var pointed = false

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: .zero, options: [.inVisibleRect, .activeInKeyWindow, .mouseEnteredAndExited],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }
    override func mouseEntered(with event: NSEvent) { pointed = true; needsDisplay = true }
    override func mouseExited(with event: NSEvent) { pointed = false; needsDisplay = true }
    override func viewDidHide() {
        super.viewDidHide()
        pointed = false
        (cell as? TrackCell)?.invalidate()
    }
    override init(frame: NSRect) {
        super.init(frame: frame)
        cell = TrackCell()
    }
    required init?(coder: NSCoder) { return nil }
    override var intrinsicContentSize: NSSize { NSSize(width: 100, height: 23) }
    override func mouseDown(with event: NSEvent) {
        guard isEnabled else { return }
        (cell as? TrackCell)?.held(true, in: self)
        super.mouseDown(with: event)
        (cell as? TrackCell)?.held(false, in: self)
    }
}

private final class TrackCell: NSSliderCell {
    private let opening = GlassSpring()
    private let emphasis = GlassSpring()
    private let follow = GlassSpring()
    private var pressed = false
    private var showingGlass = false
    private var previous: CGImage?
    private var stamp: [Float] = []

    func invalidate() {
        previous = nil
        stamp = []
    }

    private var fraction: CGFloat {
        CGFloat(min(1, max(0, (doubleValue-minValue)/max(1,maxValue-minValue))))
    }

    func held(_ down: Bool, in slider: NSSlider) {
        pressed = down
        follow.set(fraction, in: slider, animate: false)
        opening.set(down ? 1 : 0, in: slider)
        slider.needsDisplay = true
    }

    private func drawGlass(_ slider: NSSlider) -> Bool {
        guard Glass.clear, isEnabled else { invalidate(); return false }
        let bounds = slider.bounds
        guard bounds.width >= 44, bounds.height >= 12 else { return false }
        let time = slider as? Timeline
        let mixer = slider as? MixerSlider
        let hovered = pressed || time?.emphasized == true || mixer?.pointed == true
        emphasis.set(hovered ? 1 : 0, in: slider)
        follow.set(fraction, in: slider, animate: pressed)
        let scale = min(2, slider.window?.backingScaleFactor ?? 1, 8192/bounds.width)
        guard scale >= 0.5 else { return false }
        let height = min(24, bounds.height)
        let frame = NSRect(x: 0, y: bounds.midY - height/2, width: bounds.width, height: height)
        var spec = AudGlassTrack()
        spec.width = UInt32((frame.width * scale).rounded())
        spec.height = UInt32((frame.height * scale).rounded())
        spec.scale = Float(scale)
        spec.padding = Float(knobThickness)/2
        spec.value = Float(fraction)
        spec.preview = -1
        if let at = time?.hover, !pressed { spec.preview = Float((at-minValue)/max(1,maxValue-minValue)) }
        spec.hover = Float(emphasis.value)
        spec.press = Float(opening.value)
        spec.velocity = Float(min(1,max(-1,(fraction-follow.value)*frame.width/62)))
        spec.dark = Glass.dark(slider) ? 1 : 0
        spec.steps = mixer?.graduations ?? 0
        let key: [Float] = [Float(spec.width),Float(spec.height),spec.scale,spec.padding,
            (spec.value*Float(spec.width)*8).rounded(), spec.preview, spec.hover,
            spec.press, spec.velocity, Float(spec.dark), Float(spec.steps)]
        if previous == nil || stamp != key {
            previous = GlassScene.track(spec, marks: time?.marks ?? [])
            stamp = key
        }
        guard let previous else { return false }
        Glass.paint(previous, in: frame)
        return true
    }

    override func drawBar(inside rect: NSRect, flipped: Bool) {
        guard let slider = controlView as? NSSlider else { return }
        showingGlass = drawGlass(slider)
        if showingGlass { return }
        let inset = CGFloat(knobThickness) / 2
        let height: CGFloat = (slider as? Timeline)?.emphasized != false ? 5 : 3
        let track = NSRect(x: inset, y: slider.bounds.midY-height/2,
                           width: max(1, slider.bounds.width-2*inset), height: height)
        let path = NSBezierPath(roundedRect: track, xRadius: height/2, yRadius: height/2)
        Palette.line.setFill()
        path.fill()
        NSGraphicsContext.saveGraphicsState()
        path.addClip()
        var fill = track
        if let hover = (slider as? Timeline)?.hover {
            fill.size.width *= CGFloat((hover-minValue) / max(1,maxValue-minValue))
            Palette.track.withAlphaComponent(0.24).setFill()
            fill.fill()
        }
        fill.size.width = max(0, knobRect(flipped: flipped).midX-track.minX)
        Palette.track.withAlphaComponent(isEnabled ? 1 : 0.4).setFill()
        fill.fill()
        NSGraphicsContext.restoreGraphicsState()
    }
    override func drawKnob(_ rect: NSRect) {
        guard let slider = controlView as? NSSlider else { return }
        if showingGlass { return }
        let radius: CGFloat = (slider as? Timeline)?.emphasized != false ? 6.5 : 4.5
        let dot = NSRect(x: rect.midX-radius, y: slider.bounds.midY-radius, width: 2*radius, height: 2*radius)
        Palette.track.withAlphaComponent(isEnabled ? 1 : 0.4).setFill()
        NSBezierPath(ovalIn: dot).fill()
    }
}
