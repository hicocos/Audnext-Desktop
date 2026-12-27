import AppKit

/// Keep the system slider's keyboard and accessibility actions. Preview
/// pointer movement in the clock, commit a drag only once on release.
@MainActor
final class Timeline: NSSlider {
    private var tracking: NSTrackingArea?
    fileprivate var marks: [Float] = []
    fileprivate var pins: [Float] = []
    private var pinTimes: [Int64] = []
    private let bubble = SeekHint(frame: .zero)
    private let skipped = SkipReadout(frame: .zero)
    private(set) var dragging = false
    private(set) var hover: Double?
    var preview: (Int64?) -> Void = { _ in }
    var onSeek: (Int64) -> Void = { _ in }
    private struct FineDrag {
        let key: String
        let x: CGFloat
        let origin, duration: Int64
    }
    private var fine: FineDrag?
    private var actual: Int64 = 0
    private var mediaKey = ""
    func resetMedia() {
        cancelFine()
        mediaKey = ""
        bookID = nil
        marks = []
        pins = []
        pinTimes = []
        keep = nil
        (cell as? TrackCell)?.invalidate()
    }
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
        setAccessibilityHelp("按住 Shift 拖动可从当前时间精调，松开鼠标定位，Esc 取消")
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
    override func mouseExited(with event: NSEvent) { if !dragging { clearPreview(animated: true) } }
    func showPreview(_ target: Int64) {
        hover = Double(target)
        preview(target)
        needsDisplay = true
    }
    func showHint(_ album: Album, value: Int64) {
        guard isEnabled, !isHiddenOrHasHiddenAncestor, let root = window?.contentView, maxValue > minValue else { return }
        let pad = CGFloat(knobThickness)/2
        let fraction = min(1, max(0, CGFloat((Double(value)-minValue)/(maxValue-minValue))))
        let track = convert(bounds, to: root)
        let anchor = track.minX + pad + (track.width-2*pad) * fraction
        let at = span.absolute(value)
        skipped.dismiss()
        let normalized = Float(at - span.start) / Float(span.duration)
        let cut = keep.map { normalized < $0.lowerBound ? "片头" : normalized >= $0.upperBound ? "片尾" : "" } ?? ""
        let point = closestPin(at:at)
        bubble.set(album, at:at, span:span, cut:cut, pin:point, delta:at-span.start-actual, fine:fine?.origin)
        bubble.present(above: self, at: anchor, size: NSSize(width:296,height:fine == nil ? 80:98))
    }
    func acknowledgeSkip(_ direction: Int64, moved: Int64) {
        guard !dragging, hover == nil, window?.isVisible == true, !isHiddenOrHasHiddenAncestor else { return }
        bubble.dismiss()
        skipped.acknowledge(direction, moved: moved, on: self)
    }
    override func viewWillMove(toWindow newWindow: NSWindow?) {
        if let window {
            NotificationCenter.default.removeObserver(self,name:NSWindow.didResignKeyNotification,object:window)
        }
        if let newWindow {
            NotificationCenter.default.addObserver(self,selector:#selector(resigned(_:)),
                name:NSWindow.didResignKeyNotification,object:newWindow)
        } else { cancelFine(); bubble.dismiss(); skipped.dismiss() }
        super.viewWillMove(toWindow: newWindow)
    }
    override func viewDidHide() {
        super.viewDidHide()
        cancelFine()
        (cell as? TrackCell)?.invalidate()
        skipped.dismiss()
        if bubble.superview != nil || hover != nil { clearPreview() }
    }
    func clearPreview(animated: Bool = false) {
        bubble.dismiss(animated: animated)
        if !animated { skipped.dismiss() }
        hover = nil
        if !dragging { preview(nil) }
        needsDisplay = true
    }
    @objc private func resigned(_ note: Notification) {
        cancelFine()
        if !dragging { clearPreview() }
    }
    private func beginFine(_ x: CGFloat) {
        let duration = Int64(maxValue)
        guard !mediaKey.isEmpty, duration > 0 else { return }
        let origin = min(duration-1,max(0,actual))
        fine = FineDrag(key:mediaKey,x:x,origin:origin,duration:duration)
        hover = nil
        dragging = true
        doubleValue = Double(origin)
        (cell as? TrackCell)?.held(true,in:self)
        preview(origin)
    }
    private func moveFine(_ x: CGFloat) {
        guard let fine else { return }
        guard isEnabled, fine.key == mediaKey, fine.duration == Int64(maxValue) else { cancelFine(); return }
        let target = aud_fine_position(fine.duration,fine.origin,Double(x-fine.x))
        if target != Int64(doubleValue) {
            doubleValue = Double(target)
            preview(target)
            needsDisplay = true
        }
    }
    @discardableResult func cancelFine() -> Bool {
        guard fine != nil else { return false }
        self.fine = nil
        dragging = false
        doubleValue = Double(actual)
        (cell as? TrackCell)?.held(false,in:self)
        clearPreview(animated:true)
        return true
    }
    override func cancelOperation(_ sender: Any?) {
        if !cancelFine() { super.cancelOperation(sender) }
    }
    override func keyDown(with event: NSEvent) {
        if fine != nil {
            if event.keyCode == 53 { cancelFine() }
            return
        }
        super.keyDown(with:event)
    }
    override func mouseDragged(with event: NSEvent) {
        guard fine != nil else { super.mouseDragged(with:event); return }
        moveFine(event.locationInWindow.x)
    }
    override func mouseUp(with event: NSEvent) {
        guard fine != nil else { super.mouseUp(with:event); return }
        moveFine(event.locationInWindow.x)
        finishFine()
    }
    private func finishFine() {
        guard let fine else { return }
        let target = Int64(doubleValue)
        if target == fine.origin { cancelFine(); return }
        self.fine = nil
        dragging = false
        (cell as? TrackCell)?.held(false,in:self)
        clearPreview(animated:true)
        onSeek(target)
    }
    override func mouseDown(with event: NSEvent) {
        guard isEnabled else { return }
        if event.modifierFlags.contains(.shift), maxValue > 1, !mediaKey.isEmpty {
            window?.makeFirstResponder(self)
            beginFine(event.locationInWindow.x)
            return
        }
        let key = mediaKey
        dragging = true
        (cell as? TrackCell)?.held(true, in: self)
        super.mouseDown(with: event)
        (cell as? TrackCell)?.held(false, in: self)
        dragging = false
        let destination = Int64(doubleValue)
        clearPreview(animated: mediaKey == key)
        if isEnabled && mediaKey == key { onSeek(destination) }
    }
    // The isolated offline fixture can hold a real slider value across
    // polls without synthesizing a system-wide mouse event.
    func previewDrag(to target: Int64) async {
        guard CommandLine.arguments.contains("--offline-smoke"), isEnabled, let window else { exit(128) }
        let key = mediaKey
        beginFine(60)
        moveFine(114)
        await withCheckedContinuation { done in snapshot(window,"fine") { done.resume() } }
        guard key == mediaKey, fine != nil, Int64(doubleValue) != actual, cancelFine(),
              Int64(doubleValue) == actual else { exit(132) }
        dragging = true
        (cell as? TrackCell)?.held(true, in: self)
        doubleValue = Double(target)
        changed()
        await withCheckedContinuation { done in snapshot(window,"drag") { done.resume() } }
        (cell as? TrackCell)?.held(false, in: self)
        dragging = false
        guard key == mediaKey, Int64(doubleValue) == target, actual != target else { exit(128) }
        clearPreview(animated: true)
        onSeek(target)
    }
    func previewChapter() async {
        guard CommandLine.arguments.contains("--offline-smoke"), let window,
              span.label == "本章", span.start == 8_000, span.end == 16_000,
              Int64(doubleValue) == 4_000, keep != nil else { exit(135) }
        showPreview(500)
        await withCheckedContinuation { done in snapshot(window,"chapter") { done.resume() } }
        clearPreview()
        beginFine(60)
        moveFine(114)
        finishFine()
    }
    @objc private func changed() {
        if dragging { preview(Int64(doubleValue)) }
        else { onSeek(Int64(doubleValue)) }
    }
    // Native sliders are local to the visible interval. Playback, captions
    // and the OS media session always retain absolute book coordinates.
    struct Span: Equatable {
        let start, end: Int64
        let label: String
        var duration: Int64 { max(1, end-start) }
        func absolute(_ local: Int64) -> Int64 { start + min(max(0,local), duration-1) }
        func previewTime(_ ms: Int64) -> String {
            guard duration < 60_000 else { return timestamp(ms) }
            let value = max(0,ms)
            return String(format:"%02lld:%02lld.%03lld",value/60_000,value/1_000%60,value%1_000)
        }
    }
    private(set) var span = Span(start:0,end:1,label:"")
    fileprivate var keep: Range<Float>?
    private var bookID: UUID?

    private func closestPin(at time: Int64) -> Int64? {
        let reach = min(6_000,max(1_000,span.duration/100))
        var nearest: Int64?
        for pin in pinTimes where pin >= span.start && pin < span.end {
            if pin > time + reach { break }
            if abs(pin-time) <= reach, abs(pin-time) < (nearest.map { abs($0-time) } ?? Int64.max) {
                nearest = pin
            }
        }
        return nearest
    }

    @discardableResult
    func update(_ album: Album, at position: Int64, player: PlaybackController, active: Bool) -> Span {
        var next = Span(start: 0, end: max(1,album.duration), label:"")
        if active, player.queue.track != 0, player.segment.upper > player.segment.lower {
            next = Span(start:player.transportStart, end:player.transportEnd, label:"本集")
        } else if active, player.timeMode == 1,
                  let index = album.chapterIndex(at:position) {
            let part = album.chapters[index]
            if position < part.end, part.offset >= 0, part.end <= album.duration {
                next = Span(start:part.offset, end:part.end, label:"本章")
            }
        }
        let local = min(next.duration,max(0,position-next.start))
        let lens = cell as? TrackCell
        let changed = bookID != album.token || span != next || mediaKey.isEmpty
        actual = local
        if changed {
            cancelFine()
            if hover != nil || bubble.superview != nil { clearPreview() }
            if bookID == album.token && !mediaKey.isEmpty && span.label != next.label && !dragging {
                lens?.zoom(in:self)
            }
            bookID = album.token
            mediaKey = "\(album.key):\(album.token):\(next.start):\(next.end):\(next.label)"
            span = next
            marks.removeAll(keepingCapacity:true)
            if next.label.isEmpty && album.chapters.count <= 513 {
                for chapter in album.chapters where chapter.offset > 0 && chapter.offset < next.end {
                    marks.append(Float(chapter.offset) / Float(next.duration))
                    if marks.count > 512 { marks.removeAll(); break }
                }
            }
            setAccessibilityLabel((next.label.isEmpty ? "全书" : next.label) + "播放位置")
            lens?.invalidate()
            needsDisplay = true
            skipped.dismiss()
        }
        let times = active ? player.pins : []
        if changed || pinTimes != times {
            pinTimes = times
            pins = times.compactMap { at -> Float? in
                guard at >= next.start, at < next.end else { return nil }
                return Float(at-next.start)/Float(next.duration)
            }
            let hint = pins.isEmpty ? "" : "，有 \(pins.count) 处书签"
            setAccessibilityHelp("按住 Shift 拖动可从当前时间精调，松开鼠标定位，Esc 取消" + hint)
            lens?.invalidate()
            needsDisplay = true
        }
        let cuts = aud_skip_window(next.duration,player.listening.intro,player.listening.outro)
        let retained: Range<Float>? = !next.label.isEmpty && cuts.state == 1
            ? (Float(cuts.start) / Float(next.duration))..<(Float(cuts.end) / Float(next.duration)) : nil
        if keep != retained {
            keep = retained
            lens?.invalidate()
            needsDisplay = true
        }
        if !dragging {
            if maxValue != Double(next.duration) { maxValue = Double(next.duration) }
            if doubleValue != Double(local) { doubleValue = Double(local) }
        }
        return next
    }
}

/// Use the same track geometry and keyboard behavior in audio tool popovers.
final class MixerSlider: NSSlider {
    var graduations: UInt32 = 20
    private(set) var trackingPointer = false
    var endedTracking: (() -> Void)?
    var keyboardStep: Double = 0
    override func keyDown(with event: NSEvent) {
        guard keyboardStep > 0, isEnabled, !trackingPointer,
              event.modifierFlags.isDisjoint(with: [.command, .control, .option, .shift]) else {
            super.keyDown(with: event)
            return
        }
        let next: Double
        switch event.keyCode {
        case 123,125: next = doubleValue - keyboardStep
        case 124,126: next = doubleValue + keyboardStep
        case 115: next = minValue
        case 119: next = maxValue
        default: super.keyDown(with: event); return
        }
        doubleValue = min(maxValue,max(minValue,next))
        _ = sendAction(action,to:target)
    }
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
        trackingPointer = true
        defer { trackingPointer = false; endedTracking?() }
        (cell as? TrackCell)?.held(true, in: self)
        super.mouseDown(with: event)
        (cell as? TrackCell)?.held(false, in: self)
    }
}

/// The native slider is measured in milliseconds relative to one cue.
/// The text can be rebound during a drag. Never apply the old mouse-up to
/// the new time range, even if both slots have the same duration.
final class CueRail: NSSlider {
    private var area: NSTrackingArea?
    private var first: Int64 = 0
    private var limit: Int64 = 0
    private var identity = -1
    private var held = false
    private var actual: CGFloat = 0
    private let progress = GlassSpring()
    fileprivate var pointed: Double?
    fileprivate var phase: CGFloat { held ? CGFloat(doubleValue/max(1,maxValue)) : progress.value }
    var preview: (Int64?) -> Void = { _ in }
    var commit: (Int,Int64) -> Void = { _,_ in }

    override init(frame: NSRect) {
        super.init(frame:frame)
        cell = TrackCell()
        isHidden = true
        minValue = 0
        target = self
        action = #selector(adjust)
        setAccessibilityLabel("当前行收听位置")
        setAccessibilityHelp("拖动后松开定位，按 Esc 取消。左右键步进，按住 Shift 精调")
    }
    required init?(coder:NSCoder) { return nil }

    func configure(index:Int, start:Int64, end:Int64) {
        if index == identity && first == start && limit == end { return }
        reset()
        guard end>start else { return }
        identity = index
        first = start
        limit = end
        maxValue = Double(max(1,end-start-1))
        isHidden = false
        isEnabled = end-start>1
    }
    func reset() {
        cancelDrag()
        identity = -1
        first = 0
        limit = 0
        actual = 0
        progress.set(0,in:self,animate:false)
        isHidden = true
        (cell as? TrackCell)?.invalidate()
    }
    func report(_ value: CGFloat, animate: Bool) {
        guard identity >= 0 else { return }
        let next = min(1,max(0,value))
        let ease = animate && next >= actual && next-actual<0.32 && !isHiddenOrHasHiddenAncestor
        actual = next
        if !held {
            doubleValue = min(maxValue,Double(next)*Double(limit-first))
            progress.set(next,in:self,animate:ease,curve:AUD_SPRING_READING)
            needsDisplay = true
        }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let area { removeTrackingArea(area) }
        let track = NSTrackingArea(rect:.zero,options:[.inVisibleRect,.activeInKeyWindow,.mouseEnteredAndExited,.mouseMoved],
                                   owner:self,userInfo:nil)
        addTrackingArea(track)
        area = track
    }
    override func viewWillMove(toWindow newWindow:NSWindow?) {
        if let window { NotificationCenter.default.removeObserver(self,name:NSWindow.didResignKeyNotification,object:window) }
        if let newWindow {
            NotificationCenter.default.addObserver(self,selector:#selector(loseWindow(_:)),
                name:NSWindow.didResignKeyNotification,object:newWindow)
        } else { cancelDrag() }
        super.viewWillMove(toWindow:newWindow)
    }
    @objc private func loseWindow(_ note: Notification) { cancelDrag() }
    override func viewDidHide() {
        super.viewDidHide()
        cancelDrag()
        (cell as? TrackCell)?.invalidate()
    }

    private func point(_ event:NSEvent) {
        guard identity>=0, isEnabled else { return }
        let pad = CGFloat(knobThickness)/2
        let x = convert(event.locationInWindow,from:nil).x
        let t = min(1,max(0,(x-pad)/max(1,bounds.width-2*pad)))
        let value = (Double(t)*maxValue).rounded()
        pointed = value
        if held { doubleValue = value }
        preview(first+Int64(value))
        needsDisplay = true
    }
    override func mouseEntered(with event:NSEvent) { point(event) }
    override func mouseMoved(with event:NSEvent) { point(event) }
    override func mouseExited(with event:NSEvent) {
        if !held { pointed = nil; preview(nil); needsDisplay = true }
    }
    override func mouseDown(with event:NSEvent) {
        guard isEnabled, identity>=0 else { return }
        window?.makeFirstResponder(self)
        held = true
        point(event)
        (cell as? TrackCell)?.held(true,in:self)
    }
    override func mouseDragged(with event:NSEvent) { if held { point(event) } }
    override func mouseUp(with event:NSEvent) {
        guard held else { return }
        let y = convert(event.locationInWindow,from:nil).y
        if y < -32 || y > bounds.height+32 { cancelDrag(); return }
        point(event)
        let target = first+Int64(doubleValue)
        cancelDrag()
        if target>=first && target<limit { commit(identity,target) }
    }
    @discardableResult func cancelDrag() -> Bool {
        let dragging = held
        held = false
        if dragging { (cell as? TrackCell)?.held(false,in:self) }
        pointed = nil
        preview(nil)
        if dragging { report(actual,animate:false) }
        needsDisplay = true
        return dragging
    }
    override func keyDown(with event:NSEvent) {
        if held { if event.keyCode == 53 { cancelDrag() }; return }
        if event.modifierFlags.intersection([.control,.command,.option]).isEmpty {
            let step: Double = event.modifierFlags.contains(.shift) ? 100 : (maxValue < 60_000 ? 1_000:5_000)
            if event.keyCode == 123 || event.keyCode == 124 {
                doubleValue = min(maxValue,max(0,doubleValue+(event.keyCode == 123 ? -step:step)))
                adjust()
                return
            }
            if event.keyCode == 125 || event.keyCode == 126 { nextResponder?.keyDown(with:event); return }
        }
        super.keyDown(with:event)
    }
    func checkCueDrag() async {
        guard CommandLine.arguments.contains("--offline-smoke"), let window, !isHidden,
              isEnabled, identity>=0, limit>first else { exit(140) }
        let original = identity
        held = true
        doubleValue = (maxValue*0.75).rounded()
        pointed = doubleValue
        (cell as? TrackCell)?.held(true,in:self)
        preview(first+Int64(doubleValue))
        await withCheckedContinuation { done in snapshot(window,"focusscrub") { done.resume() } }
        guard original==identity, cancelDrag(), pointed == nil else { exit(140) }
    }
    @objc private func adjust() {
        let target = first+Int64(doubleValue.rounded())
        guard identity>=0, target>=first, target<limit else { return }
        commit(identity,target)
    }
}

private final class TrackCell: NSSliderCell {
    private let opening = GlassSpring()
    private let emphasis = GlassSpring()
    private let follow = GlassSpring()
    private let zooming = GlassSpring()
    private var beforeZoom: CGFloat = 0
    private var shown: CGFloat = 0

    func zoom(in slider: NSSlider) {
        guard Glass.moves, Glass.clear, !pressed, !slider.isHiddenOrHasHiddenAncestor, slider.window != nil else { return }
        beforeZoom = shown
        zooming.set(1,in:slider,animate:false)
        zooming.set(0,in:slider,curve:AUD_SPRING_NAV)
    }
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
        opening.set(down ? 1 : 0, in: slider, curve: down ? AUD_SPRING_PRESS : AUD_SPRING_CONTROL)
        slider.needsDisplay = true
    }

    private func drawGlass(_ slider: NSSlider) -> Bool {
        guard Glass.clear, isEnabled else { invalidate(); return false }
        let bounds = slider.bounds
        guard bounds.width >= 44, bounds.height >= 12 else { return false }
        let time = slider as? Timeline
        let mixer = slider as? MixerSlider
        let cue = slider as? CueRail
        let hovered = pressed || time?.emphasized == true || mixer?.pointed == true ||
            (mixer != nil && slider.window?.firstResponder === slider) ||
            cue?.pointed != nil || (cue != nil && slider.window?.firstResponder === slider)
        emphasis.set(hovered ? 1 : 0, in: slider, curve: AUD_SPRING_LIGHT)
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
        if pressed || time?.hover != nil || !Glass.moves {
            zooming.set(0,in:slider,animate:false)
        }
        let amount = min(1,max(0,zooming.value))
        shown = fraction + (beforeZoom-fraction)*amount
        spec.value = Float(cue?.phase ?? shown)
        spec.preview = -1
        if let at = time?.hover ?? cue?.pointed, !pressed { spec.preview = Float((at-minValue)/max(1,maxValue-minValue)) }
        spec.hover = Float(emphasis.value)
        spec.press = Float(max(opening.value,1.6*amount*(1-amount)))
        spec.velocity = Float(min(1,max(-1,(fraction-follow.value)*frame.width/62)))
        spec.dark = Glass.dark(slider) ? 1 : 0
        spec.steps = mixer?.graduations ?? 0
        let key: [Float] = [Float(spec.width),Float(spec.height),spec.scale,spec.padding,
            (spec.value*Float(spec.width)*8).rounded(), spec.preview, spec.hover,
            spec.press, spec.velocity, Float(spec.dark), Float(spec.steps)]
        if previous == nil || stamp != key {
            previous = GlassScene.track(spec, marks:time?.marks ?? [], pins:time?.pins ?? [], keep:time?.keep, cue:cue != nil)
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
