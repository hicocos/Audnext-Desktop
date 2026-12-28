import AppKit
import QuartzCore

final class ContinueCard: NSView, GlassSource {
    private var coverBytes: Data?
    private var job: Task<Void,Never>?
    private var painted: GlassScene?
    private var previousScene: GlassScene?
    private var requestedRatio: Float = 0
    private var requestedDark = false
    private let dissolve = GlassSpring()
    private var wheel: CGFloat = 0
    private var committed = false
    private var tracking: NSTrackingArea?
    private let reflection = GlassFeedback()
    private let bevel = GlassLens()
    private let peek = FeaturePeek(frame:.zero)
    private var origin: NSPoint?
    private var slide: CGFloat = 0
    private var step = 0
    var neighbor: (Int) -> String? = { _ in nil }


    var glassPlane: GlassPlane? {
        if Glass.clear, let painted { return GlassPlane(scene: painted,frame:bounds) }
        guard let scene = Glass.scene(3) else { return nil }
        let width = bounds.height * 2.69565
        let visible = min(width, bounds.width * 0.67)
        return GlassPlane(scene: scene, frame: NSRect(x: bounds.width - (width + visible) * 0.5,
                                                      y: 0, width: width, height: bounds.height))
    }
    let artwork = CoverArt()
    let name = NSTextField(labelWithString: "")
    let detail = NSTextField(labelWithString: "")
    let heading = NSTextField(labelWithString: "接着听")
    let progress = DownloadMeter()
    let play = DeskButton(title: "继续收听", target: nil, action: nil, kind: .light, glyph: "play-fill", height: 35, size: 14)
    let more = DeskButton(title: "查看专辑", target: nil, action: nil, kind: .glass, height: 35, size: 14)
    let previous = DeskButton(title: "", target: nil, action: nil, kind: .inverse, glyph: "chevron-left", height: 29)
    let next = DeskButton(title: "", target: nil, action: nil, kind: .inverse, glyph: "chevron-right", height: 29)
    let counter = NSTextField(labelWithString: "")
    private let pager = PaintedView(Palette.color(0x102C38).withAlphaComponent(0.68), radius: 15)
    private let bay = Artwork.image("Bay")
    private let signal = Artwork.icon("audio-lines", 16)
    override var isFlipped: Bool { true }
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.cornerRadius = 18
        layer?.masksToBounds = true
        artwork.border = true
        artwork.addGestureRecognizer(NSClickGestureRecognizer(target:self,action:#selector(openDetails)))
        dissolve.settled = { [weak self] in self?.previousScene = nil }
        previous.pressDirection = -1
        next.pressDirection = 1
        heading.font = .systemFont(ofSize: 13, weight: .semibold)
        heading.textColor = Palette.mint
        name.textColor = .white
        detail.textColor = Palette.color(0xDEF2F3)
        counter.font = .monospacedDigitSystemFont(ofSize: 12, weight: .medium)
        counter.textColor = .white
        counter.alignment = .center
        progress.luminous = true
        play.iconSize = 13
        play.opticalRole = .pearl
        for field in [name, detail] {
            field.lineBreakMode = .byTruncatingTail
        }
        for button in [play, more, previous, next] { button.radius = 18 }
        for button in [previous, next] {
            button.iconSize = 13
            let label = button === previous ? "上一本" : "下一本"
            button.toolTip = label
            button.setAccessibilityLabel(label)
            pager.addSubview(button)
        }
        pager.opticalRole = .inverse
        more.opticalRole = .inverse
        pager.addSubview(counter)
        for v: NSView in [artwork, heading, name, progress, detail, play, more, pager, peek] { addSubview(v) }
    }
    required init?(coder: NSCoder) { return nil }

    func configure(_ book: Book, at index: Int, count: Int, step: Int = 0) {
        stopTurn()
        setAccessibilityHelp(count>1 ? "在横幅上左右拖动，或按方向键切换书目" : nil)
        job?.cancel()
        coverBytes = nil
        requestedRatio = 0
        artwork.jacket = nil
        artwork.placeholder = (book.title,Palette.bookplate(book.id))
        artwork.image = nil
        artwork.toolTip = "查看专辑 · " + book.title
        heading.stringValue = book.local.state == 4 ? book.localHeading : book.group == 3 ? "系列续听" : book.group == 2 ? "最近上架" : "接着听"
        name.stringValue = book.title
        name.toolTip = book.title
        present(book,nil)
        play.title = book.progress > 0 ? "继续收听" : "开始收听"
        play.setAccessibilityLabel(play.title + " · " + book.title)
        play.isHidden = !book.quickPlay
        play.isEnabled = book.quickPlay
        pager.isHidden = count < 2
        counter.stringValue = "\(index + 1) / \(count)"
        needsLayout = true
        needsDisplay = true
        if step != 0, Glass.moves, window?.isVisible == true {
            for (view, distance) in [(artwork as NSView,24), (name,17), (detail,12), (progress,9), (counter,6)] {
                let shift = CABasicAnimation(keyPath: "transform.translation.x")
                shift.fromValue = step * distance
                shift.toValue = 0
                shift.duration = 0.27
                shift.timingFunction = CAMediaTimingFunction(controlPoints: 0.18,0.78,0.35,1)
                view.layer?.add(shift,forKey:"turn")
                fade(view,duration:0.19)
            }
        }
    }

    func present(_ book: Book, _ mark: ShelfMark?) {
        if book.local.state == 4 { heading.stringValue = book.localHeading }
        let text = mark?.summary ?? (book.local.state == 4 ? book.localDetail : book.subtitle)
        if detail.stringValue != text {
            detail.stringValue = text
            detail.toolTip = book.local.state == 4 ? book.subtitle : text
        }
        progress.isHidden = mark?.fraction == nil && book.progress < 0
        let fraction = mark?.fraction ?? (CGFloat(max(0,book.progress)) / 10000)
        if progress.fraction != fraction { progress.fraction = fraction }
    }

    @objc private func openDetails() { if more.isEnabled { more.performClick(nil) } }
    private func fade(_ view: NSView, duration: Double) {
        guard Glass.moves else { return }
        let opacity = CABasicAnimation(keyPath:"opacity")
        opacity.fromValue = 0.32
        opacity.toValue = 1
        opacity.duration = duration
        view.layer?.add(opacity,forKey:"arrival")
    }

    func setCover(_ image: NSImage, bytes: Data, animate: Bool) {
        coverBytes = bytes
        requestedRatio = 0
        artwork.image = image
        if animate { fade(artwork,duration:0.18) }
        prepare()
    }
    func reset() {
        stopTurn()
        reflection.stop()
        bevel.clear()
        job?.cancel()
        job = nil
        requestedRatio = 0
        painted = nil
        previousScene = nil
        coverBytes = nil
        artwork.jacket = nil
        artwork.image = nil
        artwork.placeholder = nil
        artwork.toolTip = nil
    }
    override func viewDidHide() {
        super.viewDidHide()
        stopTurn()
        reflection.stop()
        bevel.clear()
        job?.cancel()
        requestedRatio = 0
        previousScene = nil
        wheel = 0
        committed = false
    }
    override func viewDidUnhide() {
        super.viewDidUnhide()
        prepare()
    }
    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsLayout = true
    }
    private func prepare() {
        guard Glass.clear else {
            bevel.clear()
            reflection.stop()
            job?.cancel()
            requestedRatio = 0
            painted = nil
            previousScene = nil
            artwork.jacket = nil
            return
        }
        guard !isHiddenOrHasHiddenAncestor, bounds.height > 1, bounds.width >= bounds.height else { return }
        let ratio = Float((bounds.width / bounds.height * 100).rounded()/100)
        let dark = Glass.dark(self)
        guard ratio != requestedRatio || dark != requestedDark else { return }
        guard let bay = Glass.scene(3) else { return }
        requestedRatio = ratio
        requestedDark = dark
        job?.cancel()
        let old = artwork.jacket
        let png = coverBytes
        job = Task { [weak self] in
            try? await Task.sleep(nanoseconds:32_000_000)
            guard !Task.isCancelled else { return }
            let result = await Task.detached(priority:.userInitiated) { () -> (GlassScene?,GlassScene?) in
                let jacket = old ?? GlassScene(album:png)
                return (jacket,bay.banner(cover:jacket,ratio:ratio,dark:dark))
            }.value
            guard let self, !Task.isCancelled, Glass.clear, !isHiddenOrHasHiddenAncestor else { return }
            job = nil
            artwork.jacket = result.0
            if let scene = result.1 {
                dissolve.set(0,in:self,animate:false)
                previousScene = painted
                painted = scene
                dissolve.set(1,in:self,animate:previousScene != nil && !inLiveResize)
            }
            more.needsDisplay = true
            play.needsDisplay = true
            pager.needsDisplay = true
            needsDisplay = true
        }
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect:.zero,options:[.inVisibleRect,.activeInKeyWindow,.mouseEnteredAndExited,.mouseMoved],
                                  owner:self,userInfo:nil)
        addTrackingArea(area)
        tracking = area
    }
    override func mouseEntered(with event: NSEvent) { mouseMoved(with:event) }
    override func mouseMoved(with event: NSEvent) {
        guard Glass.clear else { return }
        let point = convert(event.locationInWindow,from:nil)
        let controls: [NSView] = [artwork,play,more,pager]
        let lit = !controls.contains { !$0.isHidden && $0.frame.contains(point) }
        reflection.track(self,event:lit ? event:nil)
    }
    override func mouseExited(with event: NSEvent) { reflection.track(self,event:nil) }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        if let window {
            NotificationCenter.default.removeObserver(self,name:NSWindow.didResignKeyNotification,object:window)
        }
        if let newWindow {
            NotificationCenter.default.addObserver(self,selector:#selector(resigned(_:)),
                name:NSWindow.didResignKeyNotification,object:newWindow)
        }
        super.viewWillMove(toWindow:newWindow)
    }
    @objc private func resigned(_ note: Notification) {
        stopTurn()
        reflection.stop()
        needsDisplay = true
    }
    override func resetCursorRects() {
        super.resetCursorRects()
        if !pager.isHidden {
            let x = max(max(play.frame.maxX,more.frame.maxX),name.frame.maxX) + 5
            if x < bounds.maxX {
                addCursorRect(NSRect(x:x,y:1,width:bounds.maxX-x,height:max(1,pager.frame.minY-2)),cursor:.openHand)
            }
        }
        if !artwork.frame.isEmpty { addCursorRect(artwork.frame,cursor:.pointingHand) }
    }
    override var acceptsFirstResponder: Bool { true }
    override func mouseDown(with event: NSEvent) {
        let at = convert(event.locationInWindow,from:nil)
        guard !pager.isHidden, !artwork.frame.contains(at), !pager.frame.contains(at),
              neighbor(1) != nil else { super.mouseDown(with:event); return }
        window?.makeFirstResponder(self)
        startTurn(at)
    }
    override func mouseDragged(with event: NSEvent) {
        guard origin != nil else { super.mouseDragged(with:event); return }
        moveTurn(convert(event.locationInWindow,from:nil))
        if Glass.clear { reflection.track(self,event:event) }
    }
    override func mouseUp(with event: NSEvent) {
        guard origin != nil else { super.mouseUp(with:event); return }
        moveTurn(convert(event.locationInWindow,from:nil))
        stopTurn(commit:true,animate:true)
        reflection.track(self,event:nil)
    }

    private func startTurn(_ point: NSPoint) {
        origin = point
        step = 0
        slide = 0
    }
    private func moveTurn(_ point: NSPoint) {
        guard let origin else { return }
        let dx = point.x-origin.x
        let dy = point.y-origin.y
        let direction = dx < 0 ? 1 : -1
        guard abs(dx)>5, abs(dx)>abs(dy)*1.15, abs(dy)<bounds.height,
              let title = neighbor(direction) else {
            step = 0
            peek.dismiss(animated:true)
            shift(0,animate:false)
            return
        }
        let amount = min(1,(abs(dx)-5)/57)
        step = amount >= 1 ? direction:0
        peek.show(title,step:direction,fraction:amount)
        let distance = min(16,max(0,artwork.frame.minX-8))
        shift(Glass.moves ? -CGFloat(direction)*amount*distance:0,animate:false)
    }
    // Keep the actions and pager still during a drag. Only the artwork
    // and printed information move, with less travel deeper in the card.
    private func shift(_ offset: CGFloat, animate: Bool) {
        guard offset != slide else { return }
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        for (view, depth) in [(artwork as NSView,CGFloat(1)),(name,0.73),(detail,0.54),(progress,0.39)] {
            guard let layer = view.layer else { continue }
            let old = layer.presentation()?.transform.m41 ?? slide*depth
            layer.removeAnimation(forKey:"turn")
            layer.transform = CATransform3DMakeTranslation(offset*depth,0,0)
            if animate && Glass.moves {
                let settle = CABasicAnimation(keyPath:"transform.translation.x")
                settle.fromValue = old
                settle.toValue = offset*depth
                settle.duration = 0.22
                settle.timingFunction = CAMediaTimingFunction(name:.easeOut)
                layer.add(settle,forKey:"turn")
            }
        }
        CATransaction.commit()
        slide = offset
    }
    private func stopTurn(commit: Bool = false, animate: Bool = false) {
        let target = commit && origin != nil ? step:0
        origin = nil
        step = 0
        shift(0,animate:animate && target == 0)
        peek.dismiss(animated:animate)
        if target != 0 { (target > 0 ? next:previous).performClick(nil) }
    }
    func previewTurn() async {
        guard CommandLine.arguments.contains("--download-smoke"),let window else { return }
        let point = NSPoint(x:bounds.width-65,y:bounds.midY)
        startTurn(point)
        moveTurn(NSPoint(x:point.x-76,y:point.y))
        await withCheckedContinuation { done in snapshot(window,"turn") { done.resume() } }
        stopTurn()
    }

    override func keyDown(with event: NSEvent) {
        if origin != nil {
            if event.keyCode == 53 { stopTurn(animate:true) }
            return
        }
        if !pager.isHidden, event.modifierFlags.intersection([.command,.option,.control,.shift]).isEmpty,
           event.keyCode == 123 || event.keyCode == 124 {
            (event.keyCode == 123 ? previous:next).performClick(nil)
        } else { super.keyDown(with: event) }
    }

    override func scrollWheel(with event: NSEvent) {
        guard origin == nil else { return }
        let horizontal = abs(event.scrollingDeltaX)>abs(event.scrollingDeltaY)
        guard !pager.isHidden, horizontal || event.modifierFlags.contains(.shift) else {
            super.scrollWheel(with: event)
            return
        }
        guard event.momentumPhase.isEmpty else { return }
        if event.phase == .began || event.phase.isEmpty { committed = false; wheel = 0 }
        guard !committed else { return }
        wheel += horizontal ? event.scrollingDeltaX:event.scrollingDeltaY
        guard abs(wheel) >= (event.hasPreciseScrollingDeltas ? 38:1) else { return }
        committed = true
        (wheel < 0 ? next:previous).performClick(nil)
    }

    override func layout() {
        super.layout()
        prepare()
        let w = bounds.width, h = bounds.height
        let small = h < 145 || w < 550
        let compact = h < 178
        let inset: CGFloat = small ? 15 : 24
        let artHeight: CGFloat = small ? 92 : compact ? 116 : 144
        let artWidth = round(artHeight * 0.79)
        artwork.frame = NSRect(x: inset, y: floor((h - artHeight) / 2), width: artWidth, height: artHeight)
        let start = artwork.frame.maxX + (small ? 14 : 22)
        let width = max(196, min(w * 0.565 - start, 436))
        let top: CGFloat = small ? 11 : compact ? 13 : 19
        heading.isHidden = small
        heading.frame = NSRect(x: start + 21, y: top, width: width - 21, height: 19)
        name.font = .systemFont(ofSize: min(ReadingStyle.text(small ? 20 : compact ? 22 : 26),
                                            small ? 22 : compact ? 25 : 31), weight: .bold)
        detail.font = .systemFont(ofSize: min(ReadingStyle.text(13), compact ? 14 : 16))
        name.frame = NSRect(x: start - 1, y: top + (small ? 0 : compact ? 21 : 25), width: width, height: small ? 28 : compact ? 30 : 38)
        detail.frame = NSRect(x: start, y: name.frame.maxY + (compact ? 0 : 2), width: width, height: 20)
        progress.frame = NSRect(x: start + 2, y: detail.frame.maxY + (compact ? 5 : 9), width: min(width, 284), height: 4)
        let actionHeight: CGFloat = compact ? 31 : 35
        let y = h - (small ? 11 : compact ? 13 : 21) - actionHeight
        play.frame = NSRect(x: start, y: y, width: 111, height: actionHeight)
        more.frame = NSRect(x: play.isHidden ? start : start + 120, y: y, width: 86, height: actionHeight)
        pager.frame = NSRect(x: w - 115, y: h - 43, width: 102, height: 30)
        let previewWidth = max(164,min(224,round(w*0.34)))
        peek.frame = NSRect(x:w-previewWidth-18,y:max(6,round((h-98)/2)),width:previewWidth,height:74)
        previous.frame = NSRect(x: 1, y: 0, width: 30, height: 30)
        next.frame = NSRect(x: 71, y: 0, width: 30, height: 30)
        counter.frame = NSRect(x: 31, y: 7, width: 40, height: 16)
    }

    override func draw(_ dirtyRect: NSRect) {
        NSBezierPath(rect: bounds).addClip()
        Palette.nightInk.setFill()
        bounds.fill()
        let w = min(bounds.height * 2.69565, bounds.width * 0.67)
        let frame = NSRect(x: bounds.width - w, y: 0, width: w, height: bounds.height)
        if Glass.clear, let painted {
            if let previousScene, dissolve.value < 1 {
                Glass.paint(previousScene.image,in:bounds)
                Glass.paint(painted.image,in:bounds,fraction:min(1,max(0,dissolve.value)))
            } else { Glass.paint(painted.image,in:bounds) }
        } else if let bay, !frame.isEmpty {
            let ratio = min(bay.size.width, bay.size.height * w / bounds.height)
            bay.draw(in: frame, from: NSRect(x: (bay.size.width - ratio) / 2, y: 0, width: ratio, height: bay.size.height),
                     operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
            let solid = NSRect(x: 0, y: 0, width: bounds.width * 0.35, height: bounds.height)
            Palette.nightInk.setFill()
            solid.fill()
            NSGradient(starting: Palette.nightInk, ending: Palette.nightInk.withAlphaComponent(0))?
                .draw(in: NSRect(x: solid.maxX, y: 0, width: bounds.width * 0.31, height: bounds.height), angle: 0)
        }
        if Glass.clear {
            bevel.draw(self,as:.jacket,radius:18)
            reflection.shine(NSBezierPath(roundedRect:bounds,xRadius:18,yRadius:18),radius:18,dark:true)
        }
        if !heading.isHidden, let signal {
            Artwork.draw(signal, rect: NSRect(x: heading.frame.minX - 21, y: heading.frame.minY,
                                              width: 16, height: 16), color: Palette.mint)
        }
    }
}
