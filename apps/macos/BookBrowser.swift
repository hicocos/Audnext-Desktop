import AppKit
import QuartzCore

@MainActor
final class SectionPicker: NSControl {
    private let titles = ["首页", "专辑收藏", "在听", "书库", "本机下载"]
    private let icons = ["home", "heart", "headphones", "library", "download"]
    private let list = NSStackView()
    private var entries: [DeskButton] = []
    private let highlight = GlassLens()
    private let position = GlassSpring()
    private var targetFrame = NSRect.zero
    private let discover: DeskButton
    private let caption = NSTextField(labelWithString: "   我的书架")
    private var widths: [NSLayoutConstraint] = []
    var selectedSegment = 0 {
        didSet { update(); moveSelection(animated: oldValue != selectedSegment) }
    }
    override var isEnabled: Bool {
        didSet { entries.forEach { $0.isEnabled = isEnabled } }
    }
    init(explore: DeskButton) {
        discover = explore
        super.init(frame: .zero)
        list.orientation = .vertical
        list.alignment = .leading
        list.spacing = 3
        list.translatesAutoresizingMaskIntoConstraints = false
        addSubview(list)
        for i in [0, 3, 2, 1, 4] {
            if i == 2 {
                explore.tag = 5
                explore.selectionBehind = true
                entries.append(explore)
                list.addArrangedSubview(explore)
                list.setCustomSpacing(15, after: explore)
                caption.font = .systemFont(ofSize: 12, weight: .medium)
                caption.textColor = Palette.secondary
                list.addArrangedSubview(caption)
                list.setCustomSpacing(6, after: caption)
            }
            let b = DeskButton(title: titles[i], target: self, action: #selector(selectItem(_:)),
                               kind: .rail, glyph: icons[i], height: 37, size: 14)
            b.tag = i
            b.selectionBehind = true
            let width = b.widthAnchor.constraint(equalToConstant: 170)
            width.isActive = true
            widths.append(width)
            b.setAccessibilityLabel(titles[i])
            entries.append(b)
            list.addArrangedSubview(b)
        }
        NSLayoutConstraint.activate([
            list.leadingAnchor.constraint(equalTo: leadingAnchor),
            list.topAnchor.constraint(equalTo: topAnchor),
            list.trailingAnchor.constraint(equalTo: trailingAnchor),
            list.bottomAnchor.constraint(equalTo: bottomAnchor)
        ])
        update()
    }
    required init?(coder: NSCoder) { return nil }
    override func layout() {
        super.layout()
        moveSelection(animated: false)
    }
    private func moveSelection(animated: Bool) {
        guard let item = entries.first(where: { $0.tag == selectedSegment }) else {
            targetFrame = .zero
            needsDisplay = true
            return
        }
        let frame = item.convert(item.bounds, to: self)
        if frame == targetFrame { return }
        let move = animated && !targetFrame.isEmpty && !isHiddenOrHasHiddenAncestor
        targetFrame = frame
        position.set(frame.midY, in: self, animate: move, curve: AUD_SPRING_NAV)
        needsDisplay = true
    }
    override func draw(_ dirtyRect: NSRect) {
        guard Glass.enabled, let button = entries.first(where: { $0.tag == selectedSegment }) else { return }
        // The stack can move its entries after the parent's layout pass,
        // especially when hiding the group heading in a collapsed sidebar.
        let current = button.convert(button.bounds, to: self)
        guard !current.isEmpty else { return }
        let distance = targetFrame.isEmpty ? 0 : position.value - targetFrame.midY
        let stretch = min(4, abs(position.velocity) * 0.004)
        let frame = current.offsetBy(dx: 0, dy: distance).insetBy(dx: stretch*0.28, dy: -stretch)
        if !highlight.draw(self, rect: frame, as: .selection, radius: frame.height/2) {
            Palette.soft.setFill()
            NSBezierPath(roundedRect: frame, xRadius: frame.height/2, yRadius: frame.height/2).fill()
        }
    }
    func resizeRail(compact: Bool, dense: Bool) {
        for width in widths { width.constant = compact ? 46 : 170 }
        caption.isHidden = compact
        needsDisplay = true
        for b in entries {
            b.iconOnly = compact
            b.leading = !compact
            b.toolTip = compact ? b.title : nil
            b.controlHeight = dense ? 32 : 37
        }
        list.spacing = dense ? 1 : 3
        list.setCustomSpacing(compact ? 9 : dense ? 6 : 15, after: discover)
    }
    func setLabel(_ name: String, forSegment index: Int) {
        guard let button = entries.first(where: { $0.tag == index }), button.title != name else { return }
        button.title = name
        if button.iconOnly { button.toolTip = name }
        button.setAccessibilityLabel(name)
    }
    @objc private func selectItem(_ sender: NSButton) {
        guard isEnabled else { return }
        selectedSegment = sender.tag
        sendAction(action, to: target)
    }
    private func update() {
        for b in entries {
            b.selected = b.tag == selectedSegment
            b.font = .systemFont(ofSize: 14, weight: b.selected ? .semibold : .regular)
            b.setAccessibilityValue(b.selected ? "已选中" : "")
        }
    }
}

/// Single-choice buttons for search scope and sorting. Preserve arrow keys
/// and expose the selected item to VoiceOver without replacing the text editor.
@MainActor
final class ShelfChoices: NSControl {
    private final class Choice: DeskButton {
        weak var owner: ShelfChoices?
        override func keyDown(with event: NSEvent) {
            if event.modifierFlags.intersection([.control,.command,.option,.shift]).isEmpty {
                if event.keyCode == 123 { owner?.move(from: tag, by: -1); return }
                if event.keyCode == 124 { owner?.move(from: tag, by: 1); return }
            }
            super.keyDown(with: event)
        }
        override func mouseDown(with event: NSEvent) {
            guard isEnabled else { return }
            let host = owner
            host?.begin(at: event.locationInWindow)
            super.mouseDown(with: event)
            host?.finish()
        }
    }
    private let bar = NSStackView()
    private let track = GlassLens()
    private let marker = GlassLens()
    private let left = GlassSpring()
    private let width = GlassSpring()
    private var targetRect = NSRect.zero
    private var buttons: [Choice] = []
    private var hold: Timer?
    private var start: CGFloat = 0
    private var sliding = false
    private let pointSize: CGFloat
    var catalog = false

    var selectedSegment = -1 {
        didSet {
            for item in buttons {
                item.selected = item.tag == selectedSegment
                item.setAccessibilityValue(item.selected ? 1 : 0)
            }
            if !buttons.indices.contains(selectedSegment) {
                stop()
                targetRect = .zero
                needsDisplay = true
            } else if selectedSegment != oldValue { align(animate: true) }
        }
    }
    override var isEnabled: Bool {
        didSet {
            buttons.forEach { $0.isEnabled = isEnabled }
            if !isEnabled { cancelDrag() }
        }
    }
    init(_ labels: [String], size: CGFloat = 13) {
        pointSize = size
        super.init(frame: .zero)
        bar.spacing = 2
        bar.edgeInsets = NSEdgeInsets(top: 2, left: 2, bottom: 2, right: 2)
        bar.translatesAutoresizingMaskIntoConstraints = false
        addSubview(bar)
        NSLayoutConstraint.activate([
            bar.leadingAnchor.constraint(equalTo: leadingAnchor), bar.trailingAnchor.constraint(equalTo: trailingAnchor),
            bar.topAnchor.constraint(equalTo: topAnchor), bar.bottomAnchor.constraint(equalTo: bottomAnchor)
        ])
        setLabels(labels)
    }
    required init?(coder: NSCoder) { return nil }

    func shortcuts(_ keys: [String]) {
        for (button,key) in zip(buttons,keys) { button.setAccessibilityHelp("搜索" + button.title + " (" + key + ")") }
    }
    func setLabels(_ labels: [String]) {
        if buttons.map({ $0.title }) == labels { return }
        stop()
        targetRect = .zero
        for button in buttons { bar.removeArrangedSubview(button); button.removeFromSuperview() }
        buttons = labels.enumerated().map { index, label in
            let item = Choice(title: label, target: self, action: #selector(pick(_:)),
                              kind: Glass.enabled ? .plain : .soft, height: 29, size: pointSize)
            item.tag = index
            item.owner = self
            item.inset = pointSize > 13 ? 15:11
            item.isEnabled = isEnabled
            item.selectionBehind = true
            item.setAccessibilityRole(.radioButton)
            item.setAccessibilityValue(index == selectedSegment ? 1:0)
            item.selected = index == selectedSegment
            bar.addArrangedSubview(item)
            return item
        }
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let kind: DeskButton.Kind = Glass.enabled ? .plain : .soft
        for item in buttons where item.kind != kind { item.kind = kind }
        if !sliding { align(animate: false) }
    }
    override func viewDidHide() {
        super.viewDidHide()
        stop()
        track.clear()
        marker.clear()
        targetRect = .zero
    }
    private func align(animate: Bool) {
        guard buttons.indices.contains(selectedSegment), !sliding else { return }
        let item = buttons[selectedSegment]
        let next = item.convert(item.bounds, to: self)
        guard !next.isEmpty, next != targetRect || animate else { return }
        let glide = animate && !targetRect.isEmpty && !isHiddenOrHasHiddenAncestor
        targetRect = next
        left.set(next.minX, in: self, animate: glide, curve: AUD_SPRING_NAV)
        width.set(next.width, in: self, animate: glide, curve: AUD_SPRING_NAV)
        needsDisplay = true
    }
    override func draw(_ dirtyRect: NSRect) {
        guard Glass.enabled, !bounds.isEmpty else { return }
        track.draw(self, as: catalog ? .browseTrack:.control, radius: bounds.height/2)
        guard buttons.indices.contains(selectedSegment) else { return }
        if targetRect.isEmpty { align(animate: false) }
        guard !targetRect.isEmpty else { return }
        let stretch = sliding ? 2.5 : min(4,abs(left.velocity)*0.006)
        let rect = NSRect(x: left.value-stretch,y: targetRect.minY,width: width.value+2*stretch,
                          height: targetRect.height).intersection(bounds)
        guard rect.width >= 1 else { return }
        if !marker.draw(self,rect:rect,as:catalog ? .scopeLens:.selection,radius:rect.height/2) {
            Palette.soft.setFill()
            NSBezierPath(roundedRect:rect,xRadius:rect.height/2,yRadius:rect.height/2).fill()
        }
        Palette.accent.withAlphaComponent(Glass.dark(self) ? 0.45:0.24).setStroke()
        NSBezierPath(roundedRect:rect.insetBy(dx:0.5,dy:0.5),xRadius:rect.height/2,yRadius:rect.height/2).stroke()
    }
    private func move(from index: Int, by delta: Int) {
        guard isEnabled, !buttons.isEmpty else { return }
        let next = buttons[(index+delta+buttons.count)%buttons.count]
        window?.makeFirstResponder(next)
        pick(next)
    }
    @objc private func pick(_ sender: NSButton) {
        guard isEnabled, !sliding, selectedSegment != sender.tag else { return }
        selectedSegment = sender.tag
        sendAction(action, to: target)
    }

    // NSButton owns capture. Observe the cursor only during its tracking
    // loop. Crossing a scope never starts a query until the user releases.
    private func begin(at point: NSPoint) {
        cancelDrag()
        guard Glass.enabled, !targetRect.isEmpty else { return }
        start = convert(point, from: nil).x
        let timer = Timer(timeInterval:1.0/60,repeats:true) { [weak self] timer in
            MainActor.assumeIsolated {
                guard let self, let window = self.window, window.isKeyWindow, self.isEnabled, Glass.enabled,
                      !self.isHiddenOrHasHiddenAncestor else {
                    self?.cancelDrag()
                    timer.invalidate()
                    return
                }
                self.preview(self.convert(window.mouseLocationOutsideOfEventStream, from: nil))
            }
        }
        hold = timer
        RunLoop.main.add(timer, forMode: .common)
    }
    private func preview(_ point: NSPoint) {
        guard abs(point.x-start) > 4 || sliding else { return }
        sliding = true
        let item = buttons.first { $0.convert($0.bounds,to:self).contains(point) }
        let w = item?.bounds.width ?? targetRect.width
        let x = min(bounds.width-w-2,max(2,point.x-w/2))
        if abs(x-left.value) > 0.1 || width.value != w {
            left.set(x,in:self,animate:false)
            width.set(w,in:self,animate:false)
            needsDisplay = true
        }
    }
    private func stop() {
        hold?.invalidate()
        hold = nil
        sliding = false
    }
    private func cancelDrag() {
        let moved = sliding
        stop()
        if moved {
            targetRect = .zero
            align(animate:false)
        }
    }
    private func finish() {
        guard hold != nil else { return }
        guard isEnabled, let window, window.isKeyWindow, !isHiddenOrHasHiddenAncestor else { cancelDrag(); return }
        let point = convert(window.mouseLocationOutsideOfEventStream,from:nil)
        preview(point)
        let moved = sliding
        stop()
        if moved, let item = buttons.first(where: { $0.convert($0.bounds,to:self).contains(point) }),
           item.tag != selectedSegment {
            pick(item)
        } else { align(animate:true) }
    }
}

/// Crop to the cover frame while keeping the printed art in proportion.
final class CoverArt: NSView {
    var flightBand: CGImage?
    weak var backlight: CoverBacklight?
    weak var playbackKey: CoverPlaybackKey?
    weak var byline: CoverByline?
    var image: NSImage? { didSet { needsDisplay = true } }
    var placeholder: (title: String, ink: NSColor)?
    var corner: CGFloat = 10
    var border = false
    private var tracking: NSTrackingArea?
    private var lighting: GlassFeedback?
    private var edge: GlassLens?
    var jacket: GlassScene? {
        didSet {
            guard jacket !== oldValue else { return }
            edge?.clear()
            edge = jacket == nil ? nil : GlassLens()
            backlight?.reset()
            playbackKey?.needsDisplay = true
            lighting?.stop()
            lighting = jacket == nil ? nil : GlassFeedback()
            updateTrackingAreas()
            needsDisplay = true
        }
    }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking {
            removeTrackingArea(tracking)
            self.tracking = nil
        }
        guard jacket != nil else { return }
        let area = NSTrackingArea(rect: .zero, options: [.inVisibleRect,.activeInKeyWindow,.mouseEnteredAndExited,.mouseMoved],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }
    override func mouseEntered(with event: NSEvent) { lighting?.track(self,event: event) }
    override func mouseMoved(with event: NSEvent) { lighting?.track(self,event: event) }
    override func mouseExited(with event: NSEvent) { lighting?.track(self,event: nil) }
    override func viewDidHide() {
        super.viewDidHide()
        lighting?.stop()
        edge?.clear()
    }
    override func draw(_ dirtyRect: NSRect) {
        let frame = NSBezierPath(roundedRect: bounds, xRadius: corner, yRadius: corner)
        frame.addClip()
        NSColor.black.withAlphaComponent(0.15).setFill()
        frame.fill()
        if let image, image.size.width > 0, image.size.height > 0, !image.isTemplate {
            let scale = max(bounds.width / image.size.width, bounds.height / image.size.height)
            let w = image.size.width * scale, h = image.size.height * scale
            let visible = NSRect(x: bounds.midX-w/2, y: bounds.midY-h/2, width: w, height: h)
            image.draw(in: visible, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
            if Glass.clear, let jacket, let edge {
                lighting?.refract(self,art:bounds,source:visible,scene:jacket)
                edge.draw(self, as: .jacket, radius: corner, source: GlassPlane(scene: jacket, frame: visible))
                lighting?.shine(frame, radius: corner, dark: true)
            }
        } else if let placeholder {
            placeholder.ink.setFill()
            frame.fill()
            NSColor.black.withAlphaComponent(0.16).setFill()
            NSRect(x: 0,y: 0,width: 6,height: bounds.height).fill()
            let text = NSMutableParagraphStyle()
            text.lineBreakMode = .byTruncatingTail
            let font = NSFont.systemFont(ofSize: bounds.width < 90 ? 13:16,weight:.semibold)
            let rect = NSRect(x: 13,y: bounds.height-52,width: max(1,bounds.width-22),height: 41)
            (placeholder.title as NSString).draw(with: rect,
                options: [.usesLineFragmentOrigin,.truncatesLastVisibleLine],
                attributes: [.font:font,.paragraphStyle:text,.foregroundColor:NSColor.white])
            if let icon = Artwork.icon("library",16) {
                Artwork.draw(icon,rect:NSRect(x:bounds.width-24,y:9,width:16,height:16),color:.white,opacity:0.80)
            }
        } else if let icon = Artwork.icon("book-open", 28) {
            Artwork.draw(icon, rect: NSRect(x: bounds.midX-14, y: bounds.midY-14, width: 28, height: 28), color: Palette.mint)
        }
        if let flightBand, Glass.clear { Glass.paint(flightBand,in:bounds) }
        if border {
            NSColor.white.withAlphaComponent(0.21).setStroke()
            frame.lineWidth = 2
            frame.stroke()
        }
    }
}

/// The book title follows the lower edge until the shared cover lands.
/// Keep layout coordinates separate so a resize can end a flight safely.
final class CoverByline: NSView {
    override var isFlipped: Bool { true }
    private var shift: CGFloat = 0
    var resting: NSRect = .zero {
        didSet { frame = resting.offsetBy(dx:0,dy:shift) }
    }
    func follow(overhang:CGFloat = 0, reveal:CGFloat = 1) {
        shift = min(16,max(0,overhang)+6*(1-reveal))
        frame = resting.offsetBy(dx:0,dy:shift)
        alphaValue = reveal*min(1,max(0,1-overhang/16))
    }
}

/// A separate, non-interactive layer keeps the contact shadow and coloured
/// reflections out of both the cover and the neighbouring text.
@MainActor
final class CoverBacklight: NSView {
    private weak var art: CoverArt?
    private let role: Glass.Role
    private let lens = GlassLens()
    private let reflection: OutputReflection
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    init(_ cover: CoverArt, room: Bool = false) {
        role = room ? .roomLight : .albumLight
        reflection = OutputReflection(art:cover,room:room)
        art = cover
        super.init(frame: .zero)
        cover.backlight = self
        addSubview(reflection)
        setAccessibilityElement(false)
    }
    required init?(coder: NSCoder) { return nil }

    func reset() {
        lens.clear()
        reflection.reset()
        needsDisplay = true
    }
    override func layout() {
        super.layout()
        reflection.frame = bounds
        reflection.needsDisplay = true
    }
    func respond(_ history:UInt64) { reflection.respond(history) }
    override func viewDidHide() {
        super.viewDidHide()
        reset()
    }
    override func draw(_ dirtyRect: NSRect) {
        guard Glass.clear, let art, let jacket = art.jacket, !art.bounds.isEmpty else {
            lens.clear()
            return
        }
        let plane = GlassPlane(scene: jacket, frame: convert(art.bounds, from: art))
        lens.draw(self, as: role, radius: art.corner, source: plane)
    }
}

/// The optical mask is cached at layout time. Only layer opacity responds
/// to the eight level samples already delivered with the playback status.
private final class OutputReflection: NSView {
    private weak var art: CoverArt?
    private let room: Bool
    private let lens = GlassLens()
    override var isFlipped: Bool { true }
    init(art:CoverArt,room:Bool) {
        self.art = art
        self.room = room
        super.init(frame:.zero)
        wantsLayer = true
        alphaValue = 0
        setAccessibilityElement(false)
    }
    required init?(coder:NSCoder) { return nil }
    func reset() {
        lens.clear()
        layer?.removeAnimation(forKey:"audnext.unfold")
        alphaValue = 0
        needsDisplay = true
    }
    func respond(_ history: UInt64) {
        guard let layer else { return }
        let live = history != 0 && Glass.clear && Glass.moves && art?.jacket != nil &&
            !isHiddenOrHasHiddenAncestor && window?.occlusionState.contains(.visible) == true
        let value = live ? CGFloat(aud_glass_light_level(history)):0
        guard live ? abs(value-alphaValue)>0.008:alphaValue>0 else { return }
        let from = CGFloat(layer.presentation()?.opacity ?? layer.opacity)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        alphaValue = value
        if live {
            let ease = CABasicAnimation(keyPath:"opacity")
            ease.fromValue = from
            ease.toValue = value
            ease.duration = value>from ? 0.21:0.42
            ease.timingFunction = CAMediaTimingFunction(name:.easeOut)
            layer.add(ease,forKey:"audnext.unfold")
        } else { layer.removeAnimation(forKey:"audnext.unfold") }
        CATransaction.commit()
    }
    override func draw(_ dirtyRect:NSRect) {
        guard Glass.clear, Glass.moves, let art, let jacket = art.jacket else {
            lens.clear()
            return
        }
        let plane = GlassPlane(scene:jacket,frame:convert(art.bounds,from:art))
        lens.draw(self,as:.soundLight,radius:art.corner,inset:room ? 1:0,source:plane)
    }
}

final class TopAlignedList: NSView {
    override var isFlipped: Bool { true }
}
final class TopAlignedClip: NSClipView {
    override var isFlipped: Bool { true }
}

@MainActor
final class ShelfMessage: NSStackView {
    enum Intent { case refresh, search, catalog, transfers, reset, login, removeFilter, books, people, library }
    private let illustration = SearchIllustration(frame:.zero)
    private let edit = DeskButton(title:"换个关键词",target:nil,action:nil,kind:.soft)
    private var artWidth: NSLayoutConstraint!
    private var showsArt = false
    private let plate = PaintedView(Palette.soft, radius: 26)
    private let glyph = NSImageView()
    private let loading = NSProgressIndicator()
    private let title = NSTextField(labelWithString: "")
    private let detail = NSTextField(wrappingLabelWithString: "")
    private let button = DeskButton(title: "", target: nil, action: nil, kind: .soft)
    private var intent: Intent = .refresh
    var perform: (Intent) -> Void = { _ in }
    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        orientation = .vertical
        alignment = .centerX
        spacing = 10
        loading.style = .spinning
        loading.controlSize = .regular
        loading.isDisplayedWhenStopped = false
        plate.widthAnchor.constraint(equalToConstant: 52).isActive = true
        plate.heightAnchor.constraint(equalToConstant: 52).isActive = true
        glyph.contentTintColor = Palette.accent
        glyph.imageScaling = .scaleProportionallyUpOrDown
        glyph.frame = NSRect(x: 14,y: 14,width: 24,height: 24)
        plate.addSubview(glyph)
        title.font = .systemFont(ofSize: 18, weight: .semibold)
        title.textColor = Palette.ink
        detail.textColor = Palette.secondary
        detail.font = .systemFont(ofSize: 13)
        detail.alignment = .center
        detail.maximumNumberOfLines = 3
        detail.preferredMaxLayoutWidth = 380
        detail.widthAnchor.constraint(lessThanOrEqualToConstant: 384).isActive = true
        button.inset = 15
        button.target = self
        button.action = #selector(activate)
        edit.target = self
        edit.action = #selector(revise)
        button.kind = .primary
        edit.isHidden = true
        let actions = NSStackView(views:[button,edit])
        actions.setHuggingPriority(.required,for:.horizontal)
        actions.spacing = 9
        artWidth = illustration.widthAnchor.constraint(equalToConstant:180)
        artWidth.isActive = true
        illustration.heightAnchor.constraint(equalTo:illustration.widthAnchor,multiplier:0.60).isActive = true
        illustration.setAccessibilityElement(false)
        for item: NSView in [plate,illustration,loading,title,detail,actions] { addArrangedSubview(item) }
        setCustomSpacing(15,after: detail)
        isHidden = true
    }
    required init?(coder: NSCoder) { return nil }

    func clear() {
        illustration.scanning = false
        showsArt = false
        loading.stopAnimation(nil)
        isHidden = true
        detail.stringValue = ""
        detail.toolTip = nil
        title.stringValue = ""
    }
    func wait(_ note: String = "", searching: Bool = false, catalog: String? = nil) {
        showsArt = catalog != nil
        edit.isHidden = true
        plate.isHidden = true
        title.stringValue = catalog ?? (searching ? "正在搜索…":"正在读取书架…")
        detail.stringValue = note
        detail.isHidden = note.isEmpty
        button.isHidden = true
        isHidden = false
        illustration.scanning = showsArt
        sizeArt((superview?.frame.height ?? 600)-210)
        if !showsArt {
            loading.isHidden = false
            loading.startAnimation(nil)
        }
        if showsArt { revealCatalog(self) }
    }
    func sizeArt(_ available: CGFloat) {
        let waiting = illustration.scanning
        let visible = showsArt && Glass.enabled && available >= (waiting ? 140:200)
        artWidth.constant = available >= 255 ? 180:116
        illustration.isHidden = !visible
        if waiting {
            loading.isHidden = visible
            if visible { loading.stopAnimation(nil) }
            else { loading.startAnimation(nil) }
        } else if showsArt { plate.isHidden = visible }
    }
    func show(_ heading: String, _ body: String, _ action: Intent, icon: String, compact: Bool = false,
              editQuery: Bool = false, resetLabel: String = "清空关键词") {
        intent = action
        illustration.scanning = false
        edit.isHidden = !editQuery
        showsArt = !compact && (icon == "search" || action == .library || action == .people || action == .removeFilter)
        loading.stopAnimation(nil)
        loading.isHidden = true
        plate.isHidden = compact
        sizeArt((superview?.frame.height ?? 600)-210)
        glyph.image = Artwork.icon(icon,24)
        title.stringValue = heading
        detail.stringValue = body
        detail.isHidden = body.isEmpty || compact
        switch action {
        case .refresh: button.title = "重新加载"
        case .catalog: button.title = "去书库看看"
        case .search: button.title = "重新搜索"
        case .transfers: button.title = "下载管理"
        case .reset: button.title = resetLabel
        case .removeFilter: button.title = "清除筛选"
        case .books: button.title = "在书目中搜索"
        case .people: button.title = "返回人物列表"
        case .library: button.title = "切换书库"
        case .login: button.title = "返回登录"
        }
        button.isHidden = false
        isHidden = false
    }
    @objc private func revise() { perform(.search) }
    @objc private func activate() { perform(intent) }
}
