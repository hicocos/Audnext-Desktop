import AppKit
import QuartzCore

/// One spare button at each edge lets a sentence leave the window without
/// replacing the text beneath a held pointer. Reuse is by absolute line.
@MainActor
final class ReadingStage: NSView {
    struct Line {
        let index: Int
        let title: String
        let start, end: Int64
    }
    private let rows = (0..<7).map { _ in ReadingLine() }
    private let marker = ReadingMarker()
    private let textLayer = TopAlignedList(frame:.zero)
    private var pull: AudGlassPull?
    private var pullAnchor = -1
    private var beforePull: Int?
    private var wheelDistance: CGFloat?
    private var wheelEnd: Timer?
    private var browsing: Int?
    var inspect: (Int?) -> Void = { _ in }
    private let rail = CueRail(frame:.zero)
    var seek: (Int,Int64) -> Void = { _,_ in }
    private var plan = AudGlassLines()
    private var origin = AudGlassSpring()
    private var emphasis = AudGlassSpring()
    private var focus = -1
    private var buffer: [Line] = []
    private var boundOrigin = -1
    private var count = 0
    private var current = -1
    private var clock: Timer?
    private var last = 0.0
    var activate: (Int) -> Void = { _ in }
    override var isFlipped: Bool { true }

    override init(frame: NSRect) {
        super.init(frame:frame)
        wantsLayer = true
        layer?.masksToBounds = true
        addSubview(marker)
        addSubview(textLayer)
        // Keep the time slider outside this recognizer's view. Only a
        // completed click reaches a sentence button after a pan fails.
        let pan = NSPanGestureRecognizer(target:self,action:#selector(panText(_:)))
        pan.delaysPrimaryMouseButtonEvents = true
        textLayer.addGestureRecognizer(pan)
        for row in rows {
            row.target = self
            row.action = #selector(activateReadingLine(_:))
            textLayer.addSubview(row)
        }
        rail.commit = { [weak self] index,time in self?.seek(index,time) }
        rail.preview = { [weak self] time in self?.marker.previewClock = time }
        addSubview(rail)
    }
    required init?(coder: NSCoder) { return nil }

    @objc private func activateReadingLine(_ sender: ReadingLine) {
        guard let line = sender.item, line.index >= 0, sender.canActivate else { return }
        activate(line.index)
    }

    @objc private func panText(_ recognizer: NSPanGestureRecognizer) {
        let dy = recognizer.translation(in:self).y
        switch recognizer.state {
        case .began:
            if wheelDistance != nil { finishPull(true) }
            beginPull()
            movePull(dy)
        case .changed: movePull(dy)
        case .ended: movePull(dy); finishPull(true)
        case .cancelled,.failed: finishPull(false)
        default: break
        }
    }

    // Trackpad deltas already contain the system's momentum. A short
    // grace period bridges finger-up and the first momentum event.
    func scrollText(_ event:NSEvent) -> Bool {
        guard event.hasPreciseScrollingDeltas,
              !event.phase.isEmpty || !event.momentumPhase.isEmpty else { return false }
        if event.phase == .cancelled || event.momentumPhase == .cancelled {
            if wheelDistance != nil { finishPull(false) }
            return true
        }
        if event.phase == .began, wheelDistance != nil { finishPull(true) }
        if wheelDistance == nil {
            guard pullAnchor<0, event.momentumPhase.isEmpty,
                  abs(event.scrollingDeltaY)>abs(event.scrollingDeltaX) else { return true }
            beginPull()
            guard pullAnchor>=0 else { return true }
            wheelDistance = 0
        }
        let low = -CGFloat(count-1-pullAnchor)*plan.stride - 18
        let high = CGFloat(pullAnchor)*plan.stride + 18
        let distance = min(high,max(low,(wheelDistance ?? 0)+event.scrollingDeltaY))
        wheelDistance = distance
        movePull(distance)
        guard wheelDistance != nil else { return true }
        if event.momentumPhase == .ended { finishPull(true); return true }
        if let wheelEnd { wheelEnd.fireDate = Date(timeIntervalSinceNow:0.105) }
        else {
            let timer = Timer(timeInterval:0.105,repeats:false) { [weak self] _ in
                MainActor.assumeIsolated { _ = self?.finishPull(true) }
            }
            wheelEnd = timer
            RunLoop.main.add(timer,forMode:.common)
        }
        return true
    }

    private func releasePull() {
        wheelEnd?.invalidate()
        wheelEnd = nil
        wheelDistance = nil
        pullAnchor = -1
        pull = nil
        beforePull = nil
    }

    func beginPull() {
        guard count>1, focus>=0, !isHiddenOrHasHiddenAncestor, pullAnchor<0 else { return }
        stop()
        beforePull = browsing
        pullAnchor = focus
    }

    private func present(_ pose: AudGlassPull) {
        origin = AudGlassSpring(value:pose.origin,velocity:0)
        emphasis = AudGlassSpring(value:pose.emphasis,velocity:0)
        displayRows()
    }

    func movePull(_ dy: CGFloat) {
        guard pullAnchor>=0 else { return }
        let pose = aud_glass_pull(plan,Int32(clamping:count),Int32(clamping:pullAnchor),dy,Glass.moves ? 1:0)
        if pose.index<0 { finishPull(false); return }
        pull = pose
        let next = Int(pose.index)
        if browsing != next { inspect(next) }
        else { present(pose) }
    }

    @discardableResult func finishPull(_ accept: Bool) -> Bool {
        guard pullAnchor>=0 else { return false }
        let index = pull.map { Int($0.index) } ?? pullAnchor
        let result = accept && index != pullAnchor ? index:beforePull
        releasePull()
        inspect(result)
        return true
    }

    func reset() {
        stop()
        releasePull()
        browsing = nil
        marker.reset()
        rail.reset()
        focus = -1
        current = -1
        plan = AudGlassLines()
        count = 0
        buffer.removeAll()
        boundOrigin = -1
        for row in rows { row.bind(nil) }
    }

    func checkCueDrag() async { await rail.checkCueDrag() }
    func checkPull() async {
        guard CommandLine.arguments.contains("--offline-smoke"), let window, browsing == 3 else { exit(143) }
        beginPull()
        movePull(-1.52*plan.stride)
        guard browsing == 5, pull?.index == 5 else { exit(143) }
        await withCheckedContinuation { done in snapshot(window,"focuspull") { done.resume() } }
        guard finishPull(false), browsing == 3 else { exit(143) }
        beginPull()
        movePull(-2.16*plan.stride)
        guard finishPull(true), browsing == 5 else { exit(143) }
    }
    func invalidateLight() { marker.needsDisplay = true }

    func place(in area: NSRect, count: Int, focus next: Int, current active: Int,
               browsing: Int?, progress: CGFloat, source: (Int) -> Line) {
        guard next >= 0, next < max(1,count) else { reset(); return }
        if self.count != count { reset() }
        self.browsing = browsing
        let preview = browsing != nil || active < 0
        let layout = aud_glass_lines(area.width,area.height,ReadingStyle.current.percent,
                                     Int32(clamping:count),Int32(clamping:next))
        guard layout.visible > 0 else { reset(); return }
        if layout.visible != plan.visible || layout.stride != plan.stride { releasePull() }
        let first = Int(layout.first), n = Int(layout.visible)
        let h = layout.stride*CGFloat(n)+layout.extra
        let glide = pull == nil && Glass.moves && !isHiddenOrHasHiddenAncestor && window?.isVisible == true &&
            focus >= 0 && plan.visible == layout.visible && plan.stride == layout.stride &&
            abs(Double(next)-emphasis.value) <= 5.25 && abs(Double(first)-origin.value) <= 5.25
        let unchanged = focus == next && current == active
        frame = NSRect(x:area.minX, y:round(area.midY-h/2), width:area.width, height:h)
        marker.frame = bounds
        textLayer.frame = bounds
        current = active
        focus = next
        plan = layout
        self.count = count
        boundOrigin = -1
        // Retain only the small span crossed by a page gesture. Home, End
        // and far seeks jump directly without walking a long transcript.
        let prior = glide ? Int(origin.value.rounded()):first
        let lower = max(0,min(prior,first)-1)
        let upper = min(max(1,count),max(first,prior)+n+1)
        buffer = (lower..<upper).map(source)
        let chosen = count > 0 ? buffer[next-lower]:nil
        marker.select(chosen,at:CGFloat(next-first)*layout.stride,layout:layout,preview:preview)
        if let chosen, !preview, layout.foot>0, bounds.width>235 {
            rail.configure(index:chosen.index,start:chosen.start,end:chosen.end)
            rail.report(progress,animate:unchanged && glide)
        } else { rail.reset() }
        if let pull { present(pull); return }
        if !glide {
            stop()
            origin = AudGlassSpring(value:Double(first),velocity:0)
            emphasis = AudGlassSpring(value:Double(next),velocity:0)
        }
        displayRows()
        if glide, clock == nil, origin.value != Double(first) || emphasis.value != Double(next) {
            last = CACurrentMediaTime()
            let timer = Timer(timeInterval:1.0/60,repeats:true) { [weak self] timer in
                MainActor.assumeIsolated {
                    guard let self else { timer.invalidate(); return }
                    self.step()
                }
            }
            clock = timer
            RunLoop.main.add(timer,forMode:.common)
        }
    }

    func report(_ value: CGFloat, animate: Bool) {
        rail.report(value,animate:animate)
    }
    private func stop() {
        clock?.invalidate()
        clock = nil
    }
    override func viewDidHide() {
        super.viewDidHide()
        stop()
        releasePull()
        marker.reset()
        rail.reset()
    }
    private func step() {
        let now = CACurrentMediaTime()
        let dt = Glass.moves && !isHiddenOrHasHiddenAncestor && window?.isVisible == true ? now-last : -1
        last = now
        origin = aud_glass_step(origin, Double(plan.first), dt, AUD_SPRING_READING)
        emphasis = aud_glass_step(emphasis, Double(focus), dt, AUD_SPRING_READING)
        displayRows()
        if origin.velocity == 0, emphasis.velocity == 0, origin.value == Double(plan.first), emphasis.value == Double(focus) {
            stop()
        }
    }
    private func bindRows() {
        let first = max(0,Int(origin.value.rounded()))
        guard boundOrigin != first else { return }
        boundOrigin = first
        let span = (first-1)..<(first+Int(plan.visible)+1)
        for row in rows {
            if let old = row.item, !span.contains(old.index) { row.bind(nil) }
        }
        for item in buffer where span.contains(item.index) {
            let row = rows[item.index % rows.count]
            row.bind(item)
            row.active = item.index == current
            row.chosen = item.index == focus
            row.isEnabled = count > 0
        }
    }
    private func displayRows() {
        bindRows()
        let distance = max(abs(emphasis.value-Double(focus)),abs(origin.value-Double(plan.first)))
        marker.move(to:(emphasis.value-origin.value)*plan.stride,
                    speed:(emphasis.velocity-origin.velocity)*plan.stride,
                    focus:emphasis, stride:plan.stride, remaining:pull == nil ? distance:1)
        if !rail.isHidden {
            rail.frame = marker.trackRect
            rail.alphaValue = marker.trackAlpha
        }
        for row in rows {
            guard let item = row.item else { continue }
            let line = aud_glass_line(plan,Int32(clamping:item.index),origin.value,emphasis.value)
            row.isHidden = line.opacity < 0.01
            if !row.isHidden { row.position(line,plan:plan,width:bounds.width) }
        }
    }
}

private final class ReadingLine: DeskButton {
    private(set) var item: ReadingStage.Line?
    private var revision = 0
    private var pressed: Int?
    var canActivate: Bool { pressed == nil || pressed == revision }
    var active = false
    var chosen = false
    private var size: CGFloat = 0
    private var strength: CGFloat = 0
    private var foot: CGFloat = 0
    private var ink: CGFloat = 1

    init() {
        super.init(title:"",target:nil,action:nil)
        radius = 17
        isHidden = true
    }
    required init?(coder: NSCoder) { return nil }

    func bind(_ line: ReadingStage.Line?) {
        if item?.index == line?.index, item?.start == line?.start, item?.title == line?.title { return }
        revision += 1
        item = line
        title = line?.title ?? ""
        toolTip = line.map { "从 "+preciseTime($0.start)+" 听 · "+$0.title }
        setAccessibilityLabel(toolTip ?? "")
        if line == nil { isHidden = true }
    }
    override func mouseDown(with event: NSEvent) {
        pressed = revision
        defer { pressed = nil }
        super.mouseDown(with:event)
    }
    func position(_ pose: AudGlassLine, plan: AudGlassLines, width: CGFloat) {
        frame = NSRect(x:0,y:pose.top+1,width:width,height:max(1,pose.height-2))
        strength = pose.weight
        size = plan.body + (plan.headline-plan.body)*pose.weight
        foot = plan.foot * pose.weight
        ink = pose.opacity
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        let hot = isEnabled && (hovering || isHighlighted)
        if hot {
            NSColor.white.withAlphaComponent(isHighlighted ? 0.14:0.075).setFill()
            NSBezierPath(roundedRect:bounds,xRadius:17,yRadius:17).fill()
            drawGlint()
        }
        let inset: CGFloat = bounds.width < 380 ? 15:20
        let width = bounds.width-2*inset
        let height = bounds.height-foot-4
        guard width > 0, height > 0 else { return }
        let text = title as NSString
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineBreakMode = .byWordWrapping
        paragraph.lineBreakStrategy = .standard
        let color = active ? Palette.mint : NSColor.white
        let alpha = hot ? min(1,ink*1.75) : active ? min(1,ink*1.46):ink
        var attributes: [NSAttributedString.Key:Any] = [
            .paragraphStyle:paragraph, .foregroundColor:color.withAlphaComponent(alpha)
        ]
        let options: NSString.DrawingOptions = [.usesLineFragmentOrigin,.truncatesLastVisibleLine]
        func measure(_ fontSize: CGFloat) -> CGFloat {
            attributes[.font] = NSFont.systemFont(ofSize:fontSize,weight:strength > 0.50 ? .bold:.medium)
            return ceil(text.boundingRect(with:NSSize(width:width,height:.greatestFiniteMagnitude),
                                          options:options,attributes:attributes).height)
        }
        // NSTextView truncation and paragraph truncation are different.
        // Measure with wrapping, then truncate only the last visible line.
        var measured = measure(size)
        var applied = size
        if measured > height, chosen, size > 16 {
            applied = max(16,min(size,height/3.95))
            measured = measure(applied)
        }
        // Keep short tails together, including punctuation in nearby lines.
        if measured > applied*1.8 {
            let single = text.size(withAttributes:attributes).width
            let lines: CGFloat = single > 2*width ? 2:1
            if single > lines*width {
                let fit = (width-2)/ceil(single/(applied*lines))
                if fit >= max(14,applied*0.87) { measured = measure(min(applied,fit)) }
            }
        }
        let h = min(measured,height)
        let y = round((bounds.height-h+(isFlipped ? -foot:foot))/2)
        text.draw(with:NSRect(x:inset,y:y,width:width,height:h),options:options,attributes:attributes)
    }
}

/// The glass uses the destination coordinates. The real slider is above
/// the text buttons and only follows the marker during a line change.
private final class ReadingMarker: NSView {
    private let lens = GlassLens()
    private var target = NSRect.zero
    private var position: CGFloat = 0
    private var stretch: CGFloat = 0
    private lazy var rim = GlassScene.readingRim()
    private var light = AudGlassRim()
    private var labelAlpha: CGFloat = 1
    private var foot: CGFloat = 0
    private var preview = false
    private var from = "", to = ""
    private var hours = false
    var previewClock: Int64? { didSet { if oldValue != previewClock { needsDisplay = true } } }
    var trackRect:NSRect {
        let margin:CGFloat = (bounds.width < 380 ? 15:20) + (hours ? 84:64)
        return NSRect(x:margin,y:position+target.height-29,width:max(1,bounds.width-2*margin),height:24)
    }
    var trackAlpha: CGFloat { labelAlpha }
    private func label(_ ms: Int64) -> String {
        let clock = preciseTime(ms)
        return hours ? clock:String(clock.dropFirst(3))
    }
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    func reset() {
        lens.clear()
        target = .zero
        previewClock = nil
        from = ""
        to = ""
        needsDisplay = true
    }

    func select(_ line: ReadingStage.Line?, at y: CGFloat, layout: AudGlassLines, preview: Bool) {
        guard let line else { reset(); return }
        target = NSRect(x:0,y:y+2,width:bounds.width,height:layout.stride+layout.extra-4)
        self.preview = preview
        foot = layout.foot
        hours = line.end >= 3_600_000
        from = label(line.start)
        to = label(line.end)
        needsDisplay = true
    }

    func move(to y: CGFloat, speed: CGFloat, focus:AudGlassSpring, stride:CGFloat, remaining: CGFloat) {
        light = aud_glass_rim_pose(target.width,focus.velocity,remaining,focus.value,stride)
        labelAlpha = max(0,1-remaining*7)
        position = y+2
        stretch = min(4,abs(speed)*0.003)
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        guard !target.isEmpty, let g = NSGraphicsContext.current?.cgContext else { return }
        g.saveGState()
        defer { g.restoreGState() }
        let offset = position-target.minY
        g.translateBy(x:0,y:offset)
        let open = light.above + light.below
        if stretch > 0 || open > 0 {
            g.translateBy(x:target.midX,y:target.midY+(light.below-light.above)*0.5)
            g.scaleBy(x:1-stretch*0.003,y:1+(stretch+open)/target.height)
            g.translateBy(x:-target.midX,y:-target.midY)
        }
        if !lens.draw(self,rect:target,as:preview ? .previewLine:.reading,radius:21) {
            Palette.color(preview ? 0x233852:0x143D45).setFill()
            NSBezierPath(roundedRect:target,xRadius:21,yRadius:21).fill()
        }
        if Glass.clear, Glass.moves, light.opacity>0.01, target.height>45, let rim {
            let strip = NSRect(x:target.minX+light.x,y:target.minY,width:light.width,height:18)
            Glass.paint(rim,in:strip,fraction:light.opacity)
            g.saveGState()
            g.translateBy(x:2*target.midX,y:2*target.midY)
            g.scaleBy(x:-1,y:-1)
            Glass.paint(rim,in:strip,fraction:light.opacity*0.53)
            g.restoreGState()
        }
        guard foot > 0, target.width > 155 else { return }
        let y = target.maxY-17
        let inset: CGFloat = bounds.width < 380 ? 15:20
        let color = preview ? Palette.color(0xC7E3FF):Palette.mint
        // Dim the outgoing timestamp while the new line grows into place.
        let alpha = labelAlpha
        let a: [NSAttributedString.Key:Any] = [
            .font:NSFont.monospacedDigitSystemFont(ofSize:11.5,weight:.medium),
            .foregroundColor:color.withAlphaComponent(0.87*alpha)
        ]
        if preview {
            if let icon = Artwork.icon("play-fill",11) {
                Artwork.draw(icon,rect:NSRect(x:inset,y:y-5.5,width:11,height:11),color:color,opacity:alpha)
            }
            (("从 "+from+" 听") as NSString).draw(at:NSPoint(x:inset+17,y:y-8),withAttributes:a)
            return
        }
        let shown = previewClock.map(label) ?? from
        let right = (to as NSString).size(withAttributes:a).width
        (shown as NSString).draw(at:NSPoint(x:inset,y:y-7),withAttributes:a)
        (to as NSString).draw(at:NSPoint(x:bounds.width-inset-right,y:y-7),withAttributes:a)
    }
}
