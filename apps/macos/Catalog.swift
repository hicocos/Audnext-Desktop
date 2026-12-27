import AppKit
import QuartzCore

/// The standard field editor draws all text, selection, IME and focusable
/// controls. The surface beneath it samples just the bundled wallpaper.
@MainActor
final class CatalogField: NSView {
    private let input: NSSearchField
    private var tracking: NSTrackingArea?
    private let focus = GlassSpring(), pointer = GlassSpring(), light = GlassSpring()
    private var clock: Timer?
    private var wave: CFTimeInterval = 0
    private var editing = false
    private var cached: CGImage?
    private var stamp: [CGFloat] = []
    override var isFlipped: Bool { true }

    init(_ search: NSSearchField) {
        input = search
        super.init(frame: .zero)
        search.setAccessibilityLabel("搜索书名、作者或演播者")
        search.isBezeled = false
        search.drawsBackground = false
        search.focusRingType = .none
        search.font = .systemFont(ofSize: 14)
        search.textColor = Palette.ink
        search.entryHint = "搜书名、作者或粘贴书籍链接"
        if let cell = search.cell as? NSSearchFieldCell { cell.searchButtonCell = nil }
        search.translatesAutoresizingMaskIntoConstraints = false
        addSubview(search)
        NSLayoutConstraint.activate([
            heightAnchor.constraint(equalToConstant:42),
            search.leadingAnchor.constraint(equalTo:leadingAnchor,constant:40),
            search.trailingAnchor.constraint(equalTo:trailingAnchor,constant:-10),
            search.centerYAnchor.constraint(equalTo:centerYAnchor)
        ])
        for name in [NSControl.textDidBeginEditingNotification, NSControl.textDidEndEditingNotification,
                     NSControl.textDidChangeNotification] {
            NotificationCenter.default.addObserver(self, selector:#selector(edited(_:)),name:name,object:search)
        }
    }
    required init?(coder: NSCoder) { return nil }

    @objc private func edited(_ notification: Notification) {
        if notification.name == NSControl.textDidBeginEditingNotification {
            editing = true
            sweep()
        } else if notification.name == NSControl.textDidEndEditingNotification { editing = false }
        needsDisplay = true
    }
    override func mouseDown(with event: NSEvent) { window?.makeFirstResponder(input) }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect:.zero,options:[.inVisibleRect,.activeInKeyWindow,.mouseEnteredAndExited,.mouseMoved],
                                  owner:self,userInfo:nil)
        tracking = area
        addTrackingArea(area)
    }
    override func mouseEntered(with event: NSEvent) { mouseMoved(with:event) }
    override func mouseMoved(with event: NSEvent) {
        guard Glass.clear, Glass.moves else { return }
        let x = convert(event.locationInWindow,from:nil).x / max(1,bounds.width)
        pointer.set(min(1,max(0,x)),in:self,animate:light.value > 0.02,curve:AUD_SPRING_LIGHT)
        light.set(1,in:self,curve:AUD_SPRING_LIGHT)
    }
    override func mouseExited(with event: NSEvent) { light.set(0,in:self,curve:AUD_SPRING_LEAVE) }
    override func viewDidHide() {
        super.viewDidHide()
        clock?.invalidate()
        clock = nil
        cached = nil
        stamp = []
        editing = false
        light.set(0,in:self,animate:false)
        focus.set(0,in:self,animate:false)
    }

    func sweep() {
        guard Glass.moves, Glass.clear else { return }
        wave = CACurrentMediaTime()
        if clock != nil { return }
        let timer = Timer(timeInterval:1.0 / 60,repeats:true) { [weak self] timer in
            MainActor.assumeIsolated {
                guard let self else { timer.invalidate(); return }
                if CACurrentMediaTime() - self.wave >= 0.47 || self.isHiddenOrHasHiddenAncestor ||
                    !Glass.clear || !Glass.moves || self.window?.isVisible != true {
                    timer.invalidate()
                    self.clock = nil
                }
                self.needsDisplay = true
            }
        }
        clock = timer
        RunLoop.main.add(timer,forMode:.common)
    }

    private func texture(_ selected: Bool) -> CGImage? {
        guard Glass.clear, let root = window?.contentView, let plane = Glass.wallpaper(root),
              !plane.frame.isEmpty, bounds.width >= 48 else { return nil }
        let point = root.convert(bounds,from:self)
        let phase = clock == nil ? 0 : min(1,max(0,CACurrentMediaTime()-wave)/0.47)
        let active = clock != nil || [focus,light,pointer].contains { $0.velocity != 0 }
        let scale: CGFloat = active ? 1 : min(2,window?.backingScaleFactor ?? 1)
        let night = Glass.dark(self)
        let focusLevel: CGFloat = Glass.moves ? focus.value : selected ? 1:0
        let glow: CGFloat = Glass.moves ? light.value:0
        let key: [CGFloat] = [point.minX,point.minY,point.width,point.height,plane.frame.width,
                              plane.frame.height,scale,night ? 1:0,focusLevel,pointer.value,glow,CGFloat(phase)]
        if key == stamp, let cached { return cached }
        let spec = AudGlassLens(width: UInt32((bounds.width*scale).rounded()),height: UInt32((bounds.height*scale).rounded()),
                                scale: Float(scale),left: Float(point.minX-plane.frame.minX),
                                top: Float(root.isFlipped ? point.minY-plane.frame.minY:plane.frame.maxY-point.maxY),
                                scene_width: Float(plane.frame.width),scene_height: Float(plane.frame.height),
                                radius: 21, inset:0,role:10,dark:night ? 1:0)
        let state = AudFinderLight(focus:Float(focusLevel),pointer:Float(pointer.value),hover:Float(glow),wave:Float(phase))
        cached = plane.scene.finder(spec,state)
        stamp = key
        return cached
    }

    override func draw(_ dirtyRect: NSRect) {
        let selected = editing || input.currentEditor() != nil
        focus.set(selected ? 1:0,in:self,animate:Glass.clear)
        if let image = texture(selected) {
            Glass.paint(image,in:bounds)
        } else {
            let path = NSBezierPath(roundedRect:bounds.insetBy(dx:1,dy:1),xRadius:20,yRadius:20)
            (selected ? Palette.paper:Palette.chip).setFill()
            path.fill()
            (selected ? Palette.accent:Palette.line).setStroke()
            path.lineWidth = selected ? 1.8:1
            path.stroke()
        }
        if let icon = Artwork.icon("search",18) {
            let k = Glass.moves && Glass.clear ? focus.value:0
            NSGraphicsContext.saveGraphicsState()
            let t = NSAffineTransform()
            t.translateX(by:24,yBy:bounds.midY)
            t.rotate(byDegrees:-8*k)
            t.scale(by:1+0.10*k)
            t.concat()
            Artwork.draw(icon,rect:NSRect(x:-9,y:-9,width:18,height:18),color:selected ? Palette.accent:Palette.secondary)
            NSGraphicsContext.restoreGraphicsState()
        }
        if !selected, input.stringValue.isEmpty, bounds.width >= 322 {
            let rect = NSRect(x:bounds.maxX-52,y:bounds.midY-10,width:36,height:20)
            let rim = NSBezierPath(roundedRect:rect,xRadius:6,yRadius:6)
            Palette.chip.withAlphaComponent(0.58).setFill()
            rim.fill()
            Palette.line.setStroke()
            rim.stroke()
            let attrs: [NSAttributedString.Key:Any] = [.font:NSFont.systemFont(ofSize:11,weight:.medium),
                                                       .foregroundColor:Palette.secondary]
            let label = "⌘ F" as NSString
            let size = label.size(withAttributes:attrs)
            label.draw(at:NSPoint(x:floor(rect.midX-size.width/2),y:floor(rect.midY-size.height/2)),withAttributes:attrs)
        }
    }
}

/// Animate the incoming view directly. Never retain text or pictures from
/// a superseded query in an outgoing snapshot.
@MainActor
func revealCatalog(_ view: NSView, direction: Int = 0, picker: Bool = false) {
    view.layer?.removeAnimation(forKey:"audnext.catalog.arrival")
    guard Glass.moves, !view.isHiddenOrHasHiddenAncestor, let layer = view.layer else { return }
    let shift = CABasicAnimation(keyPath:"transform.translation")
    let dy: CGFloat = picker ? -8 : direction == 0 ? 9:0
    shift.fromValue = NSValue(point:NSPoint(x:CGFloat(direction)*16,y:view.isFlipped ? dy:-dy))
    shift.toValue = NSValue(point:.zero)
    shift.duration = 0.25
    let fade = CABasicAnimation(keyPath:"opacity")
    fade.fromValue = 0.4
    fade.toValue = 1
    fade.duration = 0.17
    let group = CAAnimationGroup()
    group.animations = [shift,fade]
    group.timingFunction = CAMediaTimingFunction(controlPoints:0.21,0.87,0.33,1.0)
    group.duration = shift.duration
    layer.add(group,forKey:"audnext.catalog.arrival")
}

extension NSTextField {
    /// These spans were calculated on exactly the original string, before
    /// NSString applies glyph shaping or truncation. No server HTML is used.
    func displayMatches(_ text: String, ranges: [NSRange]) {
        guard !ranges.isEmpty, !NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast else {
            stringValue = text
            return
        }
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingTail
        let content = NSMutableAttributedString(string:text,attributes:[
            .font:font ?? NSFont.systemFont(ofSize:14),
            .foregroundColor:textColor ?? Palette.ink,.paragraphStyle:style])
        for range in ranges where NSMaxRange(range) <= content.length {
            content.addAttributes([.backgroundColor:Palette.matchPaper,.foregroundColor:Palette.matchInk],range:range)
        }
        attributedStringValue = content
    }
}

/// Person results have their own cell type. They never acquire playback
/// state, even if the site uses the same identifier in two namespaces.
final class ContributorCell: NSTableCellView {
    private let portrait = Portrait()
    private let name = NSTextField(labelWithString:"")
    private let count = NSTextField(labelWithString:"")
    private let open = DeskButton(title:"查看作品",target:nil,action:nil,kind:.soft,glyph:"book-open",height:33,size:13)
    private var choose: () -> Void = {}
    static let key = NSUserInterfaceItemIdentifier("contributor")
    override var isFlipped: Bool { true }

    override init(frame: NSRect) {
        super.init(frame:frame)
        identifier = Self.key
        open.target = self
        open.action = #selector(activate)
        open.iconSize = 15
        name.lineBreakMode = .byTruncatingTail
        name.textColor = Palette.ink
        count.textColor = Palette.secondary
        count.lineBreakMode = .byTruncatingTail
        for child in [portrait,name,count,open] as [NSView] { addSubview(child) }
    }
    required init?(coder: NSCoder) { return nil }
    @objc private func activate() { choose() }
    func display(_ person: Book, image: NSImage?, choose: @escaping () -> Void) {
        self.choose = choose
        name.font = .systemFont(ofSize:ReadingStyle.text(15),weight:.semibold)
        name.displayMatches(person.title,ranges:person.titleMatches)
        name.toolTip = person.title
        count.font = .systemFont(ofSize:ReadingStyle.text(13))
        count.stringValue = person.subtitle
        open.setAccessibilityLabel("查看作品 · " + person.title)
        portrait.update(id:person.id,name:person.title,image:image)
        needsLayout = true
    }
    func show(_ image: NSImage) { portrait.photo = image }

    override func layout() {
        super.layout()
        let mid = round(bounds.midY)
        portrait.frame = NSRect(x:7,y:mid-28,width:56,height:56)
        open.frame = NSRect(x:bounds.width-120,y:mid-16,width:105,height:33)
        let w = max(20,open.frame.minX-94)
        let line = ceil(ReadingStyle.text(15))+5
        name.frame = NSRect(x:77,y:mid-line-2,width:w,height:line)
        count.frame = NSRect(x:77,y:mid+2,width:w,height:line)
    }

    private final class Portrait: NSView {
        var photo: NSImage? { didSet { needsDisplay = true } }
        private var seed: UInt32 = 0
        private var initial = ""
        private var orb: CGImage?
        override var isFlipped: Bool { true }
        func update(id: String, name: String, image: NSImage?) {
            let key = id.utf8.reduce(UInt32(2166136261)) { ($0 ^ UInt32($1)) &* 16777619 }
            if key != seed { seed = key; orb = nil }
            initial = String(name.trimmingCharacters(in:.whitespacesAndNewlines).prefix(1))
            photo = image
        }
        override func draw(_ dirtyRect: NSRect) {
            let circle = bounds.insetBy(dx:3,dy:3).offsetBy(dx:0,dy:-1)
            let outline = NSBezierPath(ovalIn:circle)
            if Glass.clear {
                if orb == nil { orb = GlassScene.portrait(seed) }
                if let orb { Glass.paint(orb,in:bounds) }
            } else {
                Palette.primary.setFill()
                outline.fill()
            }
            if let photo, photo.size.width > 0, photo.size.height > 0 {
                NSGraphicsContext.saveGraphicsState()
                outline.addClip()
                let factor = max(circle.width/photo.size.width,circle.height/photo.size.height)
                let size = NSSize(width:factor*photo.size.width,height:factor*photo.size.height)
                let rect = NSRect(x:circle.midX-size.width/2,y:circle.midY-size.height/2,width:size.width,height:size.height)
                photo.draw(in:rect,from:.zero,operation:.sourceOver,fraction:1,respectFlipped:true,hints:nil)
                NSGraphicsContext.restoreGraphicsState()
                NSColor.white.withAlphaComponent(0.55).setStroke()
                outline.stroke()
            } else {
                let text = initial as NSString
                let attrs: [NSAttributedString.Key:Any] = [.font:NSFont.systemFont(ofSize:21,weight:.semibold),.foregroundColor:NSColor.white]
                let size = text.size(withAttributes:attrs)
                text.draw(at:NSPoint(x:floor(circle.midX-size.width/2),y:floor(circle.midY-size.height/2)),withAttributes:attrs)
            }
        }
    }
}

/// While a search is pending the lens scans the spines. At rest the
/// illustration only tracks the pointer and has no background timers.
final class SearchIllustration: NSView {
    private let slide = GlassSpring(), lift = GlassSpring()
    private var tracking: NSTrackingArea?
    private var texture: CGImage?
    private var pose = NSPoint(x:-5,y:-5)
    private var night = false
    private var clock: Timer?
    private var began: CFTimeInterval = 0
    var scanning = false {
        didSet {
            if scanning == oldValue { return }
            stop()
            if scanning {
                began = CACurrentMediaTime()
                start()
            }
            needsDisplay = true
        }
    }
    private func start() {
        guard clock == nil, scanning, Glass.clear, Glass.moves, !isHiddenOrHasHiddenAncestor,
              CACurrentMediaTime()-began < 7.8 else { return }
        let timer = Timer(timeInterval:1.0/25,repeats:true) { [weak self] timer in
            MainActor.assumeIsolated {
                guard let self else { timer.invalidate(); return }
                if !self.scanning || !Glass.moves || !Glass.clear || self.isHiddenOrHasHiddenAncestor ||
                    self.window?.isVisible != true || CACurrentMediaTime()-self.began >= 7.8 {
                    self.stop()
                }
                self.needsDisplay = true
            }
        }
        clock = timer
        RunLoop.main.add(timer,forMode:.common)
    }
    private func stop() {
        clock?.invalidate()
        clock = nil
        texture = nil
    }
    override func viewDidUnhide() {
        super.viewDidUnhide()
        start()
    }
    override var isFlipped: Bool { true }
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
        guard !scanning, Glass.clear, Glass.moves else { return }
        let p = convert(event.locationInWindow,from:nil)
        let dx = (p.x-bounds.midX)/max(1,bounds.width*0.35)
        let dy = (p.y-bounds.midY)/max(1,bounds.height*0.43)
        slide.set(min(1,max(-1,dx)),in:self,curve:AUD_SPRING_NAV)
        lift.set(min(1,max(-1,dy)),in:self,curve:AUD_SPRING_NAV)
    }
    override func mouseExited(with event: NSEvent) {
        slide.set(0,in:self)
        lift.set(0,in:self)
    }
    override func viewDidHide() {
        super.viewDidHide()
        stop()
        slide.set(0,in:self,animate:false)
        lift.set(0,in:self,animate:false)
        texture = nil
    }
    override func draw(_ dirtyRect: NSRect) {
        let next = Glass.clear && Glass.moves ? NSPoint(x:slide.value,y:lift.value):.zero
        let scan = clock != nil && Glass.clear && Glass.moves ? Float(CACurrentMediaTime()-began) : nil
        if scan != nil || texture == nil || next != pose || night != Glass.dark(self) {
            night = Glass.dark(self)
            pose = next
            texture = GlassScene.searchArt(pose,night:night,scan:scan)
        }
        if let texture { Glass.paint(texture,in:bounds) }
    }
}

/// The main four local filters are directly selectable. Keep the full set
/// and the sorting choices in native menus with keyboard and VoiceOver.
@MainActor
final class CatalogMenu: DeskButton {
    private let labels: [String]
    private let sorting: Bool
    private var index = 0
    var onPick: (UInt32) -> Void = { _ in }

    init(sorting: Bool) {
        self.sorting = sorting
        labels = sorting ? ["最近添加","占用空间","许可到期","书名","最近收听"] :
            ["全部下载","可离线收听","下载任务","需处理","3 天内到期","本机可接着听","本机未开始","本机已播至结尾"]
        super.init(title:"",target:nil,action:nil,kind:.soft,glyph:sorting ? "arrow-up-down":"filter",height:33,size:13)
        target = self
        action = #selector(showMenu)
        iconSize = 14
        opticalRole = .browseTrack
        gap = 6
        inset = 11
        setAccessibilityRole(.popUpButton)
        selectItem(at:0)
    }
    required init?(coder: NSCoder) { return nil }
    func selectItem(at n: Int) {
        guard labels.indices.contains(n) else { return }
        index = n
        selected = !sorting && n >= 4
        let text = sorting ? labels[n] : selected ? labels[n].replacingOccurrences(of:"本机",with:"") : "更多筛选"
        if title != text {
            title = text
            invalidateIntrinsicContentSize()
        }
        toolTip = (sorting ? "本机下载排序 · " : "下载状态筛选 · ") + labels[n]
        setAccessibilityLabel(toolTip)
        setAccessibilityValue(labels[n])
        needsDisplay = true
    }
    @objc private func showMenu() {
        let menu = NSMenu()
        for (i,label) in labels.enumerated() {
            if !sorting && i == 4 { menu.addItem(.separator()) }
            let item = menu.addItem(withTitle:label,action:#selector(pick(_:)),keyEquivalent:"")
            item.target = self
            item.state = i == index ? .on : .off
            item.tag = i
        }
        menu.popUp(positioning:nil,at:NSPoint(x:0,y:isFlipped ? bounds.maxY : 0),in:self)
    }
    @objc private func pick(_ item: NSMenuItem) {
        guard isEnabled, labels.indices.contains(item.tag), item.tag != index else { return }
        onPick(UInt32(item.tag))
    }
}

/// One click still toggles the layout. The adjacent arrow selects the
/// density directly, including when the current results are a list.
@MainActor
final class CatalogLayoutButton: NSView {
    private let toggle: DeskButton
    private let more = DeskButton(title:"",target:nil,action:nil,kind:.round,height:25)
    private let lens = GlassLens()
    private var grid = false
    var choose: (Int) -> Void = { _ in }
    var enabled = true {
        didSet { toggle.isEnabled = enabled; more.isEnabled = enabled }
    }
    var expanded = false {
        didSet {
            guard expanded != oldValue else { return }
            more.isHidden = !expanded
            invalidateIntrinsicContentSize()
            needsLayout = true
            needsDisplay = true
        }
    }
    init(toggle: DeskButton) {
        self.toggle = toggle
        super.init(frame:.zero)
        setContentHuggingPriority(.required,for:.horizontal)
        setContentCompressionResistancePriority(.required,for:.horizontal)
        more.image = NSImage(systemSymbolName:"chevron.down",accessibilityDescription:nil)
        more.imagePosition = .imageOnly
        more.iconSize = 11
        more.target = self
        more.action = #selector(open)
        more.isHidden = true
        more.setAccessibilityRole(.popUpButton)
        more.setAccessibilityLabel("列表和封面大小")
        addSubview(toggle)
        addSubview(more)
    }
    required init?(coder: NSCoder) { return nil }
    override var intrinsicContentSize: NSSize { NSSize(width:expanded ? 62:34,height:34) }
    override func layout() {
        super.layout()
        toggle.frame = NSRect(x:0,y:0,width:34,height:34)
        more.frame = NSRect(x:35,y:4,width:25,height:26)
    }
    override func draw(_ dirtyRect: NSRect) {
        guard expanded else { lens.clear(); return }
        if !lens.draw(self,as:.browseTrack,radius:17) {
            Palette.chip.setFill()
            NSBezierPath(roundedRect:bounds,xRadius:9,yRadius:9).fill()
        }
        Palette.secondary.withAlphaComponent(0.24).setFill()
        NSRect(x:34,y:10,width:1,height:14).fill()
    }
    func update(grid: Bool) {
        self.grid = grid
        let current = grid ? [UInt32(100):"紧凑封面",124:"标准封面",156:"大封面"][ReadingStyle.current.cover] : nil
        let text = current ?? "列表"
        more.toolTip = "列表和封面大小 · " + text
        more.setAccessibilityValue(text)
    }
    @objc private func open() {
        guard enabled, expanded else { return }
        let menu = NSMenu()
        for (label,width) in [("列表",0),("紧凑封面",100),("标准封面",124),("大封面",156)] {
            if width == 100 { menu.addItem(.separator()) }
            let item = menu.addItem(withTitle:label,action:#selector(selectSize(_:)),keyEquivalent:"")
            item.target = self
            item.tag = width
            item.state = width == (grid ? Int(ReadingStyle.current.cover):0) ? .on:.off
        }
        menu.popUp(positioning:nil,at:NSPoint(x:0,y:0),in:self)
    }
    @objc private func selectSize(_ sender: NSMenuItem) {
        guard enabled, expanded, sender.tag != (grid ? Int(ReadingStyle.current.cover):0) else { return }
        choose(sender.tag)
    }
}
