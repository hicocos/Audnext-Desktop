import AppKit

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

    var selectedSegment = -1 {
        didSet {
            for item in buttons {
                item.selected = item.tag == selectedSegment
                item.setAccessibilityValue(item.selected ? 1 : 0)
            }
            if selectedSegment != oldValue { align(animate: true) }
        }
    }
    override var isEnabled: Bool {
        didSet {
            buttons.forEach { $0.isEnabled = isEnabled }
            if !isEnabled { stop() }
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
        track.draw(self, as: .control, radius: bounds.height/2)
        guard buttons.indices.contains(selectedSegment) else { return }
        if targetRect.isEmpty { align(animate: false) }
        guard !targetRect.isEmpty else { return }
        let stretch = sliding ? 2.5 : min(4,abs(left.velocity)*0.006)
        let rect = NSRect(x: left.value-stretch,y: targetRect.minY,width: width.value+2*stretch,
                          height: targetRect.height).intersection(bounds)
        guard rect.width >= 1 else { return }
        if !marker.draw(self,rect:rect,as:.selection,radius:rect.height/2) {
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
        guard Glass.enabled, !targetRect.isEmpty else { return }
        start = convert(point, from: nil).x
        let timer = Timer(timeInterval:1.0/60,repeats:true) { [weak self] timer in
            MainActor.assumeIsolated {
                guard let self, let window = self.window else { timer.invalidate(); return }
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
    private func finish() {
        guard hold != nil else { return }
        guard isEnabled, let window, window.isKeyWindow, !isHiddenOrHasHiddenAncestor else { stop(); return }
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
    var image: NSImage? { didSet { needsDisplay = true } }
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
                edge.draw(self, as: .jacket, radius: corner, source: GlassPlane(scene: jacket, frame: visible))
                lighting?.shine(frame, radius: corner, dark: true)
            }
        } else if let icon = Artwork.icon("book-open", 28) {
            Artwork.draw(icon, rect: NSRect(x: bounds.midX-14, y: bounds.midY-14, width: 28, height: 28), color: Palette.mint)
        }
        if border {
            NSColor.white.withAlphaComponent(0.21).setStroke()
            frame.lineWidth = 2
            frame.stroke()
        }
    }
}

final class ContinueCard: NSView, GlassSource {
    var glassPlane: GlassPlane? {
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
        heading.font = .systemFont(ofSize: 13, weight: .semibold)
        heading.textColor = Palette.mint
        name.textColor = .white
        detail.textColor = Palette.color(0xDEF2F3)
        counter.font = .monospacedDigitSystemFont(ofSize: 12, weight: .medium)
        counter.textColor = .white
        counter.alignment = .center
        progress.luminous = true
        play.iconSize = 13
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
        for v: NSView in [artwork, heading, name, progress, detail, play, more, pager] { addSubview(v) }
    }
    required init?(coder: NSCoder) { return nil }

    func configure(_ book: Book, at index: Int, count: Int) {
        heading.stringValue = book.group == 3 ? "系列续听" : book.group == 2 ? "最近上架" : "接着听"
        name.stringValue = book.title
        name.toolTip = book.title
        detail.stringValue = book.subtitle
        detail.toolTip = book.subtitle
        progress.isHidden = book.progress < 0
        progress.fraction = CGFloat(max(0, book.progress)) / 10000
        play.title = book.progress > 0 ? "继续收听" : "开始收听"
        play.setAccessibilityLabel(play.title + " · " + book.title)
        play.isHidden = !book.quickPlay
        play.isEnabled = book.quickPlay
        pager.isHidden = count < 2
        counter.stringValue = "\(index + 1) / \(count)"
        needsLayout = true
        needsDisplay = true
    }

    override func layout() {
        super.layout()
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
        if let bay, !frame.isEmpty {
            let ratio = min(bay.size.width, bay.size.height * w / bounds.height)
            bay.draw(in: frame, from: NSRect(x: (bay.size.width - ratio) / 2, y: 0, width: ratio, height: bay.size.height),
                     operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
            let solid = NSRect(x: 0, y: 0, width: bounds.width * 0.35, height: bounds.height)
            Palette.nightInk.setFill()
            solid.fill()
            NSGradient(starting: Palette.nightInk, ending: Palette.nightInk.withAlphaComponent(0))?
                .draw(in: NSRect(x: solid.maxX, y: 0, width: bounds.width * 0.31, height: bounds.height), angle: 0)
        }
        if !heading.isHidden, let signal {
            Artwork.draw(signal, rect: NSRect(x: heading.frame.minX - 21, y: heading.frame.minY,
                                              width: 16, height: 16), color: Palette.mint)
        }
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
    enum Intent { case refresh, search, catalog, transfers, reset, login }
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
        for item: NSView in [plate,loading,title,detail,button] { addArrangedSubview(item) }
        setCustomSpacing(15,after: detail)
        isHidden = true
    }
    required init?(coder: NSCoder) { return nil }

    func clear() {
        loading.stopAnimation(nil)
        isHidden = true
        detail.stringValue = ""
        detail.toolTip = nil
        title.stringValue = ""
    }
    func wait(_ note: String = "") {
        plate.isHidden = true
        loading.isHidden = false
        loading.startAnimation(nil)
        title.stringValue = "正在读取书架…"
        detail.stringValue = note
        detail.isHidden = note.isEmpty
        button.isHidden = true
        isHidden = false
    }
    func show(_ heading: String, _ body: String, _ action: Intent, icon: String, compact: Bool = false) {
        intent = action
        loading.stopAnimation(nil)
        loading.isHidden = true
        plate.isHidden = compact
        glyph.image = Artwork.icon(icon,24)
        title.stringValue = heading
        detail.stringValue = body
        detail.toolTip = body
        detail.isHidden = body.isEmpty || compact
        switch action {
        case .refresh: button.title = "重新加载"
        case .catalog: button.title = "去书库看看"
        case .search: button.title = "重新搜索"
        case .transfers: button.title = "下载管理"
        case .reset: button.title = "清除搜索和筛选"
        case .login: button.title = "返回登录"
        }
        button.isHidden = false
        isHidden = false
    }
    @objc private func activate() { perform(intent) }
}
