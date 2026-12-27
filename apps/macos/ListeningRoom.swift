import AppKit

/// A five-line window over the current transcript or chapter list. Browsing
/// changes only the window. Activating a line uses its original media time.
@MainActor
final class ListeningRoom: NSView {
    let art = CoverArt()
    private lazy var backlight = CoverBacklight(art,room:true)
    private(set) lazy var playbackKey = CoverPlaybackKey(art)
    func setJacket(_ scene: GlassScene?) { art.jacket = scene; reading.needsDisplay = true }
    private let title = NSTextField(labelWithString: "")
    private let credits = NSTextField(labelWithString: "")
    private let heading = DeskButton(title: "", target: nil, action: nil, kind: .inverse, glyph: "audio-lines")
    private let change = DeskButton(title: "", target: nil, action: nil, kind: .glass)
    private let edit = DeskButton(title: "管理字幕", target: nil, action: nil, kind: .inverse, glyph: "book-open")
    private let locate = DeskButton(title: "回到当前", target: nil, action: nil, kind: .glass)
    private let rows = (0..<5).map { _ in RoomLine() }
    private let reading = ReadingHighlight()
    private var firstLine = -1
    private var lastSource = false
    private let album: Album
    private var file: Transcript?
    private var preferText = true
    private var hasText: Bool { file?.lines.isEmpty == false && file?.preview == false }
    private var useText: Bool { hasText && preferText }
    private var count: Int { useText ? file?.lines.count ?? 0 : album.chapters.count }
    private var current = -1
    private var anchor = 0
    private var browsing: Int?
    private var position: Int64 = 0
    private var lastID = ""
    private var wheel: CGFloat = 0
    var hear: (_ time: Int64, _ caption: Bool) -> Void = { _,_ in }
    var manage: () -> Void = {}
    var showsText: Bool { useText }
    override var isFlipped: Bool { true }

    init(_ album: Album, artwork: NSImage?) {
        self.album = album
        super.init(frame: .zero)
        isHidden = true
        art.corner = 16
        art.border = true
        art.image = artwork
        title.stringValue = album.title
        title.toolTip = album.title
        title.textColor = .white
        credits.stringValue = album.credits.components(separatedBy: .newlines).filter { !$0.isEmpty }.joined(separator: "  ·  ")
        credits.toolTip = album.credits
        credits.textColor = .white.withAlphaComponent(0.74)
        credits.font = .systemFont(ofSize: 14, weight: .medium)
        for label in [title, credits] { label.lineBreakMode = .byTruncatingTail }
        heading.iconInk = Palette.mint
        heading.iconSize = 17
        heading.leading = true
        heading.toolTip = "返回当前播放位置"
        heading.target = self
        heading.action = #selector(follow)
        change.target = self
        change.action = #selector(switchSource)
        edit.target = self
        edit.action = #selector(showEditor)
        locate.target = self
        locate.action = #selector(follow)
        for item in [change,edit,locate] { item.inset = 12; item.radius = 17 }
        for v: NSView in [backlight, art, playbackKey, title, credits, heading, change, edit, locate] { addSubview(v) }
        addSubview(reading)
        for row in rows {
            row.target = self
            row.action = #selector(choose(_:))
            addSubview(row)
        }
    }
    required init?(coder: NSCoder) { return nil }

    override func draw(_ dirtyRect: NSRect) {
        guard !Glass.clear || art.jacket == nil, art.alphaValue > 0 else { return }
        let shadow = NSShadow()
        shadow.shadowBlurRadius = 24
        shadow.shadowOffset = NSSize(width: 0, height: -9)
        shadow.shadowColor = .black.withAlphaComponent(0.33)
        NSGraphicsContext.saveGraphicsState()
        shadow.set()
        NSColor.black.withAlphaComponent(0.44).setFill()
        NSBezierPath(roundedRect: art.frame, xRadius: 16, yRadius: 16).fill()
        NSGraphicsContext.restoreGraphicsState()
    }

    override func layout() {
        super.layout()
        let w = bounds.width, h = bounds.height
        guard w > 1, h > 1 else { return }
        let tight = w < 815 || h < 401
        let left = round(w * 0.061)
        let coverHeight = max(80, round(min(h-103, w * 0.357, 455)))
        let coverWidth = round(coverHeight*0.8)
        let start = round(w*0.428)
        let available = max(1, w-start-left*0.68)
        let origin = round((start+left-coverWidth) / 2 - 0.039*w)
        art.frame = NSRect(x: origin, y: round((h-coverHeight-63)/2), width: coverWidth, height: coverHeight)
        backlight.frame = NSRect(x: 0, y: 0, width: start, height: min(h,art.frame.maxY+62))
        backlight.needsDisplay = true
        playbackKey.align()
        title.font = .systemFont(ofSize: tight ? 20 : 24, weight: .bold)
        title.frame = NSRect(x: origin-1, y: art.frame.maxY+14, width: start-origin-18, height: 32)
        credits.frame = NSRect(x: origin-1, y: title.frame.maxY+3, width: title.frame.width, height: 19)
        let height = min(h, 552)
        let top = round((h-height)/2)
        heading.frame = NSRect(x: start, y: top, width: available, height: 32)
        let bottom = top+height-35
        let visible = max(1,rows.filter { !$0.isHidden }.count)
        let stride = min(tight ? 77 : 96, max(32, (height-78)/CGFloat(visible)))
        var y = round(top + (height - stride*CGFloat(visible))/2)
        for row in rows where !row.isHidden {
            row.frame = NSRect(x: start, y: y, width: available, height: stride-2)
            row.large = !tight
            y += stride
        }
        let visibleRows = rows.filter { !$0.isHidden }
        if let top = visibleRows.first?.frame.minY, let last = visibleRows.last?.frame.maxY {
            reading.frame = NSRect(x: start,y: top,width: available,height: last-top)
            let selected = visibleRows.first(where: { $0.current && $0.isEnabled })
            let rect = selected.map { $0.frame.offsetBy(dx: -start,dy: -top) }
            reading.select(rect)
        } else { reading.select(nil) }
        var x = start
        for button in [change,edit,locate] where !button.isHidden {
            let width = button.intrinsicContentSize.width
            button.frame = NSRect(x: x, y: bottom, width: width, height: 33)
            x += width+5
        }
        needsDisplay = true
    }

    func end() {
        isHidden = true
        file = nil
        browsing = nil
        wheel = 0
        lastID = ""
        firstLine = -1
        reading.select(nil)
        rows.forEach { $0.title = ""; $0.toolTip = nil }
    }
    func update(at: Int64, transcript: Transcript?, active: Bool, force: Bool = false) {
        let same = transcript?.token == file?.token
        file = transcript
        if !same { browsing = nil }
        position = at
        edit.isEnabled = active
        var low = 0, high = count
        while low < high {
            let i = low+(high-low)/2
            if start(i) <= at { low = i+1 } else { high = i }
        }
        anchor = max(0,low-1)
        current = low == 0 || at >= endTime(anchor) ? -1 : anchor
        if current >= 0 {
            let begin = start(current)
            let duration = max(1,endTime(current)-begin)
            reading.report(CGFloat(at-begin)/CGFloat(duration))
        }
        let id = "\(useText):\(count):\(current):\(anchor):\(browsing ?? -1)"
        if !force && same && id == lastID { return }
        lastID = id
        let focus = min(max(0,count-1),browsing ?? anchor)
        let first = max(0,min(focus-2,count-rows.count))
        let sameList = same && useText == lastSource && firstLine >= 0
        let shift = sameList ? min(1,max(-1,first-firstLine)) : 0
        if !sameList { reading.select(nil) }
        firstLine = first
        lastSource = useText
        let source = useText ? "字幕跟读" : "章节"
        heading.title = count == 0 ? "专注收听" : "\(source)   \(focus+1) / \(count)"
        locate.isHidden = browsing == nil
        change.isHidden = !hasText
        change.title = useText ? "看章节" : "看字幕"
        edit.title = hasText || file?.preview == true ? "管理字幕" : "导入字幕"
        for (n,row) in rows.enumerated() {
            let index = first+n
            row.isHidden = index >= max(1,count)
            guard !row.isHidden else { continue }
            row.tag = index
            row.isEnabled = count > 0
            let selected = index == current || count == 0
            if sameList && (shift != 0 || selected && !row.current) {
                row.enter(direction: shift)
            }
            row.current = selected
            row.nearby = abs(index-focus) <= 1
            row.title = count == 0 ? album.title : useText ? (file?.lines[index].text ?? "") : album.chapters[index].name
            row.toolTip = row.isEnabled ? "从 " + timestamp(start(index)) + " 听 · " + row.title : nil
            row.setAccessibilityLabel(row.title)
            row.needsDisplay = true
        }
        needsLayout = true
    }

    private func start(_ index: Int) -> Int64 {
        useText ? file?.lines[index].start ?? 0 : album.chapters[index].offset
    }
    private func endTime(_ index: Int) -> Int64 {
        useText ? file?.lines[index].end ?? 0 : album.chapters[index].end
    }
    @objc private func choose(_ row: RoomLine) {
        guard row.tag >= 0, row.tag < count else { return }
        let time = start(row.tag)
        browsing = nil
        hear(time,useText)
    }
    @objc private func showEditor() { manage() }
    @objc func switchSource() { preferText.toggle(); follow() }
    @objc func follow() {
        browsing = nil
        update(at: position,transcript: file,active: edit.isEnabled,force: true)
    }
    override func scrollWheel(with event: NSEvent) {
        guard count > 1 else { return }
        wheel += event.scrollingDeltaY
        if abs(wheel) < (event.hasPreciseScrollingDeltas ? 32 : 1) { return }
        let row = (browsing ?? anchor) + (wheel < 0 ? 1 : -1)
        wheel = 0
        browsing = min(count-1,max(0,row))
        update(at: position,transcript: file,active: edit.isEnabled,force: true)
    }
}

/// The playhead owns the progress line, independently of the manually
/// browsed row. Reuse one patch of glass during the vertical spring.
private final class ReadingHighlight: NSView {
    private let lens = GlassLens()
    private let position = GlassSpring()
    private var target: NSRect?
    private var progress: CGFloat = 0
    override var isFlipped: Bool { true }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    func report(_ value: CGFloat) {
        let next = min(1,max(0,value))
        guard abs(next-progress)*max(1,bounds.width) > 0.4 || next == 0 else { return }
        progress = next
        needsDisplay = true
    }
    func select(_ rect: NSRect?) {
        guard target != rect else { return }
        let move = target?.size == rect?.size && !isHiddenOrHasHiddenAncestor
        target = rect
        if let rect {
            position.set(rect.minY,in:self,animate:move,curve:AUD_SPRING_NAV)
        } else {
            position.set(0,in:self,animate:false)
            lens.clear()
        }
        needsDisplay = true
    }
    override func draw(_ dirtyRect: NSRect) {
        guard Glass.enabled, let target, !target.isEmpty,
              let g=NSGraphicsContext.current?.cgContext else { return }
        g.saveGState()
        defer { g.restoreGState() }
        let moving = min(3,abs(position.velocity)*0.003)
        g.translateBy(x: 0,y: position.value-target.minY)
        if moving > 0 {
            g.translateBy(x: target.midX,y: target.midY)
            g.scaleBy(x: 1-moving*0.003,y: 1+moving/target.height)
            g.translateBy(x: -target.midX,y: -target.midY)
        }
        let rect = target.insetBy(dx: 0,dy: 1)
        if !lens.draw(self,rect:rect,as:.reading,radius:18) {
            Palette.color(0x143D45).setFill()
            NSBezierPath(roundedRect: rect,xRadius: 18,yRadius: 18).fill()
        }
        guard rect.height >= 53 else { return }
        var bar = NSRect(x: rect.minX+18,y: rect.maxY-9,width: max(0,rect.width-36),height: 2)
        Palette.mint.withAlphaComponent(0.16).setFill()
        NSBezierPath(roundedRect:bar,xRadius:1,yRadius:1).fill()
        bar.size.width *= progress
        Palette.mint.withAlphaComponent(0.84).setFill()
        NSBezierPath(roundedRect:bar,xRadius:1,yRadius:1).fill()
    }
}

private final class RoomLine: DeskButton {
    private let arrival = GlassSpring()
    private var origin: CGFloat = 0
    func enter(direction: Int) {
        origin = CGFloat(direction) * 16
        arrival.set(1,in:self,animate:false)
        arrival.set(0,in:self,curve:AUD_SPRING_LEAVE)
    }
    var current = false
    var nearby = false
    var large = true { didSet { if large != oldValue { needsDisplay = true } } }
    init() { super.init(title: "", target: nil, action: nil) }
    required init?(coder: NSCoder) { return nil }
    override func draw(_ dirtyRect: NSRect) {
        let hot = isEnabled && (hovering || isHighlighted)
        if hot {
            NSColor.white.withAlphaComponent(isHighlighted ? 0.16 : 0.09).setFill()
            NSBezierPath(roundedRect: bounds,xRadius: 12,yRadius: 12).fill()
        }
        NSGraphicsContext.saveGraphicsState()
        defer { NSGraphicsContext.restoreGraphicsState() }
        if Glass.moves, arrival.value != 0, let g = NSGraphicsContext.current?.cgContext {
            let t = arrival.value
            g.translateBy(x: 12,y: bounds.midY + origin*t*(isFlipped ? 1 : -1))
            let scale = current ? 1-t*0.055 : 1
            g.scaleBy(x: scale,y: scale)
            g.translateBy(x: -12,y: -bounds.midY)
            g.setAlpha(min(1,1-0.26*t))
        }
        let preferred: CGFloat = current ? (large ? 29 : 23) : (large ? 21 : 17)
        let size = min(max(14,(bounds.height-6)/2.65), preferred * CGFloat(ReadingStyle.current.percent)/100)
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineBreakMode = .byTruncatingTail
        let text = title as NSString
        let font = NSFont.systemFont(ofSize: size, weight: current ? .bold : .medium)
        let alpha: CGFloat = current || hot ? 1 : nearby ? 0.72 : 0.52
        let attributes: [NSAttributedString.Key:Any] = [.font:font, .foregroundColor: (current ? Palette.mint : NSColor.white).withAlphaComponent(alpha),
                                                      .paragraphStyle:paragraph]
        let inset: CGFloat = Glass.enabled ? 18 : 12
        let width = bounds.width - 2*inset
        let options: NSString.DrawingOptions = [.usesLineFragmentOrigin, .truncatesLastVisibleLine]
        let measured = text.boundingRect(with: NSSize(width: width, height: .greatestFiniteMagnitude),
                                         options: options, attributes: attributes)
        let extra: CGFloat = current && Glass.enabled && bounds.height > 54 ? 7 : 0
        let height = ceil(min(measured.height,bounds.height-4-extra))
        text.draw(with: NSRect(x: inset, y: round((bounds.height-height+(isFlipped ? -extra:extra))/2), width: width, height: height),
                  options: options, attributes: attributes)
    }
}
