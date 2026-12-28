import AppKit

/// Preserve native editing and keyboard navigation. Return activates the
/// same selected row as a double click, including in a filtered directory.
final class ListeningTable: NSTableView {
    override func keyDown(with event: NSEvent) {
        if (event.keyCode == 36 || event.keyCode == 76), selectedRow >= 0, isEnabled,
           event.modifierFlags.intersection([.option,.command,.control,.shift]).isEmpty,
           let action = doubleAction, !event.isARepeat {
            NSApp.sendAction(action,to: target,from: self)
        } else { super.keyDown(with: event) }
    }
}

final class ReaderWindow: NSWindow {
    var immersive = false { didSet { if oldValue != immersive { Glass.titlebar(self) } } }
    var roomActivity: () -> Void = {}
    var catalogEvent: (NSEvent) -> Bool = { _ in false }
    var space: () -> Bool = { false }
    var escape: () -> Bool = { false }
    override func sendEvent(_ event: NSEvent) {
        if !immersive, isKeyWindow, attachedSheet == nil,
           [.leftMouseDown,.rightMouseDown,.keyDown,.scrollWheel].contains(event.type),
           catalogEvent(event) { return }
        if immersive {
            switch event.type {
            case .mouseMoved,.leftMouseDown,.leftMouseUp,.leftMouseDragged,.rightMouseDown,.scrollWheel,.keyDown:
                roomActivity()
            default: break
            }
        }
        if event.type == .keyDown, event.keyCode == 53 {
            if (firstResponder as? Timeline)?.cancelFine() == true || (firstResponder as? CueRail)?.cancelDrag() == true { return }
        }
        if event.type == .keyDown, isKeyWindow, attachedSheet == nil,
           event.modifierFlags.intersection([.option,.command,.control,.shift]).isEmpty,
           !(firstResponder is NSText), !(firstResponder is NSTextField) {
            if event.keyCode == 49 && !(firstResponder is NSButton || firstResponder is NSSlider) {
                if event.isARepeat || space() { return }
            }
            if event.keyCode == 53 && !event.isARepeat && escape() { return }
        }
        super.sendEvent(event)
    }
}

// Reflect the acknowledged byte count immediately, including a resumed
// transfer. Expose the same percentage to VoiceOver.
final class DownloadMeter: NSView {
    var luminous = false
    var fraction: CGFloat = 0 {
        didSet {
            setAccessibilityValue("\(Int(fraction * 100))%")
            needsDisplay = true
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        let radius = bounds.height / 2
        let track = NSBezierPath(roundedRect: bounds, xRadius: radius, yRadius: radius)
        (luminous ? NSColor.white.withAlphaComponent(0.24) : Palette.rule).setFill()
        track.fill()
        track.addClip()
        (luminous ? Palette.mint : Palette.accent).setFill()
        var fill = bounds
        fill.size.width *= min(1, max(0, fraction))
        fill.fill()
    }
}

// Draw the same adaptive base in the window and in cached view snapshots.
final class LibraryBackground: NSView, GlassSource {
    var login = false
    weak var signInOverlay: NSView?
    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        if window?.contentView === self { Glass.titlebar(window) }
        needsDisplay = true
    }
    var glassPlane: GlassPlane? {
        if signInOverlay?.isHidden == false { return nil }
        if !login { return Glass.wallpaper(self) }
        guard let scene = Glass.scene(2) else { return nil }
        let scale = max(bounds.width / CGFloat(scene.image.width), bounds.height / CGFloat(scene.image.height))
        let w = CGFloat(scene.image.width) * scale, h = CGFloat(scene.image.height) * scale
        let frame = NSRect(x: (bounds.width - w) * 0.35, y: (bounds.height - h) * 0.5, width: w, height: h)
        return GlassPlane(scene: scene, frame: frame)
    }
    override func draw(_ dirtyRect: NSRect) {
        if let plane = glassPlane {
            NSBezierPath(rect: bounds).addClip()
            plane.draw()
            return
        }
        (Glass.solid && !login ? Palette.canvas : Palette.paper).setFill()
        bounds.fill()
    }
}

final class PaintedView: NSView {
    let surface: NSColor
    let rounding: CGFloat
    var opticalRole: Glass.Role?
    var opticalInset: CGFloat = 0
    var classicOnly = false
    private let lens = GlassLens()
    init(_ surface: NSColor, radius: CGFloat = 0) {
        self.surface = surface
        rounding = radius
        super.init(frame: .zero)
    }
    required init?(coder: NSCoder) { return nil }
    override func draw(_ dirtyRect: NSRect) {
        if Glass.enabled && classicOnly { return }
        if let role = opticalRole,
           lens.draw(self, as: role, radius: rounding, inset: opticalInset) { return }
        surface.setFill()
        let r = opticalRole == .rail && !Glass.clear ? 0 : rounding
        NSBezierPath(roundedRect: bounds, xRadius: r, yRadius: r).fill()
    }
}

/// Draw the native table selection with the same contrast as the sidebar.
final class ListeningRow: NSTableRowView {
    override var interiorBackgroundStyle: NSView.BackgroundStyle { .normal }
    override func drawSelection(in dirtyRect: NSRect) {
        if Glass.clear, enclosingScrollView is ListeningScroll { return }
        let pill = NSBezierPath(roundedRect: bounds.insetBy(dx: 1, dy: 2), xRadius: 10, yRadius: 10)
        Palette.soft.setFill()
        pill.fill()
        if NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast {
            Palette.accent.setStroke()
            pill.stroke()
        }
    }
}

/// One event path for reused grid tiles and table rows. Keep the button
/// visible on a selected item so it is also discoverable without a mouse.
@MainActor
final class BookActions: NSObject {
    enum Command: Int { case play, detail, favorite, downloads }
    let play = ShelfPlayButton(title: "", target: nil, action: nil, kind: .main, glyph: "play-fill", height: 36)
    let more = ShelfMenuButton(title: "", target: nil, action: nil, kind: .round, glyph: "more-horizontal")
    let heart = ShelfMenuButton(title:"",target:nil,action:nil,kind:.round,glyph:"heart")
    private var saved: Bool?
    private let options = NSMenu()
    private weak var host: NSView?
    private var current = false
    private weak var detail: NSTextField?
    private weak var meter: DownloadMeter?
    private var badge: ShelfBadge?
    private var badgeWidth: NSLayoutConstraint?
    private var completed = false
    private var live = ""
    private var duration = ""
    private var itemID = ""
    private var credits = ""
    private var playable = false
    private var menuOpen = false
    private var directDetail = false
    private var enabled = false
    private var inside = false
    var onHover: ((Bool) -> Void)?
    var selected = false { didSet { reveal() } }
    var performAction: (Command) -> Void = { _ in }

    func attach(to view: NSView, artwork: NSView, cover: ShelfCover, tile: Bool,
                detail: NSTextField, meter: DownloadMeter) {
        self.detail = detail
        self.meter = meter
        play.cover = cover
        cover.play = play
        host = view
        let area = NSTrackingArea(rect: .zero, options: [.inVisibleRect, .activeInKeyWindow, .mouseEnteredAndExited],
                                  owner: self, userInfo: nil)
        view.addTrackingArea(area)
        more.target = self
        more.action = #selector(showMenu)
        more.setAccessibilityLabel("更多操作")
        more.toolTip = "更多操作"
        play.target = self
        play.action = #selector(start)
        play.isHidden = true
        play.controlHeight = tile ? 36 : 32
        play.iconSize = tile ? 16 : 15
        play.translatesAutoresizingMaskIntoConstraints = !tile
        view.addSubview(play)
        heart.target = self
        heart.action = #selector(saveBook)
        heart.wantsLayer = true
        heart.isHidden = true
        heart.controlHeight = tile ? 28:34
        heart.iconSize = tile ? 15:18
        heart.translatesAutoresizingMaskIntoConstraints = !tile
        view.addSubview(heart)
        guard tile else { return }
        heart.cover = cover
        cover.saveKey = heart
        heart.kind = .inverse
        heart.opticalRole = .readout
        more.cover = cover
        cover.secondary = more
        more.kind = .inverse
        more.controlHeight = 31
        more.iconSize = 16
        more.radius = 15.5
        more.opticalRole = .readout
        more.wantsLayer = true
        more.isHidden = true
        more.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(more)
        let badge = ShelfBadge()
        self.badge = badge
        badge.cover = cover
        cover.badge = badge
        badge.translatesAutoresizingMaskIntoConstraints = false
        badge.setAccessibilityElement(false)
        view.addSubview(badge)
        let width = badge.widthAnchor.constraint(equalToConstant:76)
        badgeWidth = width
        NSLayoutConstraint.activate([
            heart.topAnchor.constraint(equalTo:artwork.topAnchor,constant:7),
            heart.trailingAnchor.constraint(equalTo:artwork.trailingAnchor,constant:-7),
            heart.widthAnchor.constraint(equalToConstant:28),
            more.leadingAnchor.constraint(equalTo:artwork.leadingAnchor,constant:9),
            more.bottomAnchor.constraint(equalTo:artwork.bottomAnchor,constant:-11),
            more.widthAnchor.constraint(equalToConstant:31),
            badge.leadingAnchor.constraint(equalTo:artwork.leadingAnchor,constant:8),
            badge.topAnchor.constraint(equalTo:artwork.topAnchor,constant:8),
            width,
            badge.heightAnchor.constraint(equalToConstant:24),
            play.trailingAnchor.constraint(equalTo: artwork.trailingAnchor, constant: -9),
            play.bottomAnchor.constraint(equalTo: artwork.bottomAnchor, constant: -9)
        ])
    }
    func configure(_ book: Book, active: Bool, state: Int32, enabled: Bool = true, catalog: Bool = false) {
        if !enabled || itemID != book.id {
            options.cancelTrackingWithoutAnimation()
            menuOpen = false
        }
        credits = book.subtitle
        if itemID != book.id {
            itemID = book.id
            inside = false
            if let host, let window = host.window, window.isKeyWindow, !host.isHiddenOrHasHiddenAncestor {
                inside = host.visibleRect.contains(host.convert(window.mouseLocationOutsideOfEventStream, from:nil))
            }
            play.reveal(false)
            play.showPlayback(-1)
            badge?.update("",active:false,animated:false)
            onHover?(inside)
        }
        current = active
        completed = catalog && book.completed && !active
        badge?.permitsPlaceholder = completed
        badgeWidth?.constant = completed ? 52:76
        duration = book.duration >= 3_600_000_000 ? "\(book.duration/3_600_000) 小时" :
            book.duration > 0 ? timestamp(book.duration) : ""
        live = active ? (state == 3 ? "已暂停" : state == 1 ? "缓冲中" : "正在听") : ""
        detail?.textColor = active ? Palette.accent:Palette.secondary
        if !active {
            let short = badge != nil ? book.byline:nil
            detail?.displayMatches(short ?? book.subtitle,ranges:short == nil ? book.creditMatches:book.bylineMatches)
            detail?.toolTip = book.subtitle
            meter?.isHidden = book.completed || book.shelfFraction <= 0 || book.shelfFraction >= 10000
            meter?.fraction = CGFloat(max(0, book.shelfFraction)) / 10000
            host?.needsLayout = true
        }
        playable = enabled && book.quickPlay
        let pause = active && state != 3
        let label = pause ? "暂停收听" : active || book.progress > 0 ? "继续收听" : "立即播放"
        play.showPlayback(active ? state:0)
        play.toolTip = label + " · " + book.title
        play.setAccessibilityLabel(play.toolTip)
        self.enabled = enabled
        saved = catalog && enabled ? book.favorite:nil
        if let saved {
            heart.glyph = saved ? "heart-fill":"heart"
            let tint = badge == nil ? Palette.favoriteInk : Palette.color(0xFF91AA)
            heart.iconInk = saved && !NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast ? tint:nil
            heart.toolTip = (saved ? "取消收藏 · ":"加入收藏 · ") + book.title
            heart.setAccessibilityLabel(heart.toolTip)
            heart.setAccessibilityValue(saved ? 1:0)
        }
        directDetail = badge != nil && book.favorite == nil && book.local.state == 0
        more.glyph = directDetail ? "book-open":"more-horizontal"
        more.toolTip = (directDetail ? "专辑详情":"更多操作") + " · " + book.title
        more.setAccessibilityLabel(more.toolTip)
        options.removeAllItems()
        if playable { add(label, .play) }
        if book.local.state == 0 || book.local.resolved != 0 { add("专辑详情",.detail) }
        if book.local.state != 0 { add("管理这本书",.downloads) }
        if let saved = book.favorite { add(saved ? "取消收藏" : "加入收藏", .favorite) }
        host?.menu = enabled ? options : nil
        reveal()
    }
    private func add(_ title: String, _ command: Command) {
        let item = NSMenuItem(title: title, action: #selector(run(_:)), keyEquivalent: "")
        item.target = self
        item.representedObject = itemID
        item.tag = command.rawValue
        options.addItem(item)
    }
    func present(_ mark: ShelfMark) {
        guard current else { return }
        if detail?.stringValue != mark.line {
            detail?.stringValue = mark.line
        }
        let hint = credits.isEmpty ? mark.summary : credits + "\n" + mark.summary
        if detail?.toolTip != hint { detail?.toolTip = hint }
        let hidden = mark.fraction == nil
        if meter?.isHidden != hidden {
            meter?.isHidden = hidden
            host?.needsLayout = true
        }
        if let meter, let fraction = mark.fraction, abs(meter.fraction-fraction) > 0.00001 {
            meter.fraction = fraction
        }
    }
    private func reveal() {
        play.reveal(playable && (inside || current || selected))
        let showHeart = saved != nil && (badge == nil || saved == true || inside || current || selected || menuOpen)
        heart.isHidden = !showHeart
        let showTime = !showHeart || ReadingStyle.width >= 120
        let text = completed ? "已听完" : !showTime ? "" : current ? live : (inside || selected || menuOpen) ? duration : ""
        badge?.update(text,active:current)
        let show = enabled && (badge == nil || inside || selected || menuOpen)
        if more.isHidden == show {
            more.isHidden = !show
            if show, badge != nil, Glass.moves {
                let enter = CABasicAnimation(keyPath:"opacity")
                enter.fromValue = 0.22
                enter.toValue = 1
                enter.duration = 0.17
                more.layer?.add(enter,forKey:"audnext.unfold")
            }
        }
    }
    @objc func mouseEntered(with event: NSEvent) { inside = true; reveal(); onHover?(true) }
    @objc func mouseExited(with event: NSEvent) { inside = false; reveal(); onHover?(false) }
    @objc private func start() { if playable { performAction(.play) } }
    @objc private func saveBook() {
        if saved != nil && enabled { performAction(.favorite) }
    }
    func acknowledgeSave() {
        guard Glass.moves, !heart.isHidden else { return }
        let reset = CAKeyframeAnimation(keyPath:"transform.scale")
        reset.duration = 0.24
        reset.values = saved == true ? [0.76,1.22,1.0]:[1.08,0.76,1.0]
        reset.timingFunction = CAMediaTimingFunction(name:.easeOut)
        heart.layer?.add(reset,forKey:"audnext.catalog.favorite")
    }
    @objc private func run(_ item: NSMenuItem) {
        guard enabled, item.representedObject as? String == itemID else { return }
        if let command = Command(rawValue:item.tag) { performAction(command) }
    }
    @objc private func showMenu() {
        guard enabled else { return }
        if directDetail { performAction(.detail); return }
        menuOpen = true
        defer { menuOpen = false; reveal() }
        options.popUp(positioning:nil,at:NSPoint(x:0,y:more.bounds.maxY),in:more)
    }
}

final class BookCell: NSTableCellView {
    private var arrivalInset: CGFloat = 0

    /// Clip long text against the trailing actions while the selected
    /// jacket is crossing this row. Layout remains native and selectable.
    func followCover(overhang: CGFloat = 0, reveal: CGFloat = 1) {
        let limit = min(162,max(0,bounds.width-380))
        let inset = min(limit,max(0,overhang))
        let alpha = reveal * min(1,max(0,1-(overhang-limit)/30))
        for view in [name,detail,completion] as [NSView] { view.alphaValue = alpha }
        if abs(arrivalInset-inset) >= 0.1 || inset == 0 && arrivalInset != 0 {
            arrivalInset = inset
            needsLayout = true
        }
    }
    let actions = BookActions()
    let time = NSTextField(labelWithString: "")
    let art = ShelfCover()
    let completion = DownloadMeter()
    let name = NSTextField(labelWithString: "")
    let detail = NSTextField(labelWithString: "")

    init(key: NSUserInterfaceItemIdentifier) {
        super.init(frame: .zero)
        identifier = key
        art.corner = 6
        name.font = .systemFont(ofSize: 15, weight: .semibold)
        detail.font = .systemFont(ofSize: 13)
        detail.textColor = Palette.secondary
        name.textColor = Palette.ink
        time.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        time.textColor = Palette.secondary
        time.setContentHuggingPriority(.required, for: .horizontal)
        time.setContentCompressionResistancePriority(.required, for: .horizontal)
        for label in [name, detail] {
            label.lineBreakMode = .byTruncatingTail
            label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        }
        for v: NSView in [art,name,detail,completion,time,actions.more] { addSubview(v) }
        actions.attach(to:self,artwork:art,cover:art,tile:false,detail:detail,meter:completion)
        time.alignment = .right
    }
    override var isFlipped: Bool { true }
    override func layout() {
        super.layout()
        let y = round(bounds.midY), right = bounds.width-12
        art.frame = NSRect(x: 9,y: y-30,width: 48,height: 60).insetBy(dx:-ShelfCover.margin,dy:-ShelfCover.margin)
        actions.play.frame = NSRect(x: art.frame.midX-16,y: y-16,width: 32,height: 32)
        actions.more.frame = NSRect(x: right-34,y: y-17,width: 34,height: 34)
        actions.heart.frame = NSRect(x:right-76,y:y-17,width:34,height:34)
        let end = !actions.heart.isHidden ? actions.heart.frame.minX-12 : actions.more.isHidden ? right : actions.more.frame.minX-12
        time.frame = NSRect(x: end-86,y: y-9,width: 86,height: 18)
        let start: CGFloat = art.isHidden ? 10 : 72 + arrivalInset
        let width = max(12,end-start-(time.isHidden ? 0 : 97))
        let top = ceil(ReadingStyle.text(15))+5
        let bottom = ceil(ReadingStyle.text(13))+5
        let h = top+bottom+(completion.isHidden ? 5 : 13)
        name.frame = NSRect(x: start,y: y-round(h/2),width: width,height: top)
        detail.frame = NSRect(x: start,y: name.frame.maxY+4,width: width,height: bottom)
        completion.frame = NSRect(x: start+2,y: detail.frame.maxY+4,width: min(width,148),height: 3)
    }

    func updateProgress(_ book: Book) {
        completion.isHidden = book.completed || book.shelfFraction <= 0 || book.shelfFraction >= 10000
        completion.fraction = CGFloat(max(0, book.shelfFraction)) / 10000
        time.isHidden = book.duration <= 0 && book.localBadge == nil
        time.textColor = book.local.state >= 5 || book.local.due != 0 ? Palette.danger : book.local.state > 0 ? Palette.accent : Palette.secondary
        time.stringValue = book.localBadge ?? (book.duration > 0 ? timestamp(book.duration) : "")
        time.toolTip = book.localBadge == nil ? nil : book.subtitle
        completion.setAccessibilityLabel((book.local.state > 0 && book.local.state <= 3 ? "下载进度 · " : "收听进度 · ") + book.title)
        detail.displayMatches(book.subtitle,ranges:book.creditMatches)
        detail.toolTip = book.subtitle
        needsLayout = true
    }

    required init?(coder: NSCoder) { return nil }
}

final class ChapterCell: NSTableCellView {
    let name = NSTextField(labelWithString: "")
    let time = NSTextField(labelWithString: "")

    init(key: NSUserInterfaceItemIdentifier) {
        super.init(frame: .zero)
        identifier = key
        name.lineBreakMode = .byTruncatingTail
        name.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        time.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        time.textColor = .secondaryLabelColor
        for label in [name, time] {
            label.translatesAutoresizingMaskIntoConstraints = false
            addSubview(label)
            label.centerYAnchor.constraint(equalTo: centerYAnchor).isActive = true
        }
        NSLayoutConstraint.activate([
            name.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 8),
            name.trailingAnchor.constraint(equalTo: time.leadingAnchor, constant: -14),
            time.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10)
        ])
    }

    required init?(coder: NSCoder) { return nil }
}
