import AppKit

/// A window over the current transcript or chapter list. Browsing
/// changes only the window. Activating a line uses its original media time.
@MainActor
final class ListeningRoom: NSView {
    let art = CoverArt()
    private lazy var backlight = CoverBacklight(art,room:true)
    private(set) lazy var playbackKey = CoverPlaybackKey(art)
    func setJacket(_ scene: GlassScene?) { art.jacket = scene; reading.invalidateLight() }
    private let byline = CoverByline(frame:.zero)
    let source = DeskButton(title:"离线收听",target:nil,action:nil,kind:.inverse,glyph:"hard-drive",height:27,size:12)
    private let title = NSTextField(labelWithString: "")
    private let credits = NSTextField(labelWithString: "")
    private let heading = DeskButton(title: "", target: nil, action: nil, kind: .inverse, glyph: "audio-lines")
    private let change = ShelfChoices(["字幕","章节"],size:14)
    private let previous = DeskButton(title:"向前浏览",target:nil,action:nil,kind:.inverse,glyph:"chevron-left")
    private let next = DeskButton(title:"向后浏览",target:nil,action:nil,kind:.inverse,glyph:"chevron-right")
    let jump = DeskButton(title:"跳到指定时间",target:nil,action:nil,kind:.inverse,glyph:"clock")
    private let arrows = GlassLens()
    private let edit = DeskButton(title: "管理字幕", target: nil, action: nil, kind: .inverse, glyph: "book-open")
    private let locate = DeskButton(title: "回到当前", target: nil, action: nil, kind: .glass)
    private let reading = ReadingStage(frame:.zero)
    private var active = false
    private var playing = false
    private var lastSource = false
    private let album: Album
    private var file: Transcript?
    private var preferText = true
    private var hasText: Bool { active && file?.lines.isEmpty == false && file?.preview == false }
    private var useText: Bool { hasText && preferText }
    private var count: Int { useText ? file?.lines.count ?? 0 : album.chapters.count }
    private var current = -1
    private var anchor = 0
    private var browsing: Int?
    private var position: Int64 = 0
    private var lastID = ""
    private var focus: Int { min(max(0,count-1),browsing ?? anchor) }
    private var preview: Bool { browsing != nil || current < 0 }
    private var progress: CGFloat = 0
    private var wheel: CGFloat = 0
    var hear: (_ time: Int64, _ caption: Bool) -> Void = { _,_ in }
    var manage: () -> Void = {}
    var seek: (Int64) -> Void = { _ in }
    var showsText: Bool { useText }
    var browsedLine: Int? { browsing }
    var secondaryControls: [NSView] { [previous,jump,next,edit,source] }
    var destination: Int64 { browsing.map { startTime($0) } ?? position }
    override var acceptsFirstResponder: Bool { true }
    override var isFlipped: Bool { true }

    init(_ album: Album, artwork: NSImage?) {
        self.album = album
        super.init(frame: .zero)
        isHidden = true
        art.corner = 16
        art.border = true
        art.image = artwork
        source.isHidden = true
        source.iconSize = 13
        source.iconInk = Palette.mint
        source.inset = 9
        source.gap = 5
        source.radius = 14
        source.opticalRole = .inverse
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
        change.action = #selector(changeSource)
        change.setAccessibilityLabel("专注收听内容")
        previous.action = #selector(browsePrevious)
        next.action = #selector(browseNext)
        for button in [previous,next,jump] {
            button.target = self
            button.iconOnly = true
            button.iconSize = 16
            button.inset = 0
        }
        jump.toolTip = "按时间跳转 (⌘J)"
        jump.setAccessibilityLabel("按时间跳转")
        locate.opticalRole = .selection
        locate.iconInk = Palette.mint
        edit.target = self
        edit.action = #selector(showEditor)
        locate.target = self
        locate.action = #selector(follow)
        for item in [edit,locate] { item.inset = 12; item.radius = 17 }
        locate.toolTip = "回到当前播放位置 (⌘L)"
        byline.addSubview(title)
        byline.addSubview(credits)
        art.byline = byline
        for v: NSView in [backlight,art,playbackKey,byline,change,heading,reading,previous,jump,next,locate,edit,source] {
            addSubview(v)
        }
        reading.activate = { [weak self] index in self?.choose(index) }
        reading.inspect = { [weak self] index in
            guard let self, !isHidden else { return }
            if window?.isKeyWindow == true && window?.firstResponder !== self { window?.makeFirstResponder(self) }
            browsing = index
            wheel = 0
            refresh()
            layoutSubtreeIfNeeded()
        }
        reading.seek = { [weak self] index,at in
            guard let self, !isHidden, active, !preview, index==current, index>=0, index<count,
                  at>=startTime(index), at<endTime(index) else { return }
            seek(at)
        }
    }
    required init?(coder: NSCoder) { return nil }

    override func draw(_ dirtyRect: NSRect) {
        let control = previous.isHidden ? jump.frame:previous.frame.union(next.frame)
        arrows.draw(self,rect:control.insetBy(dx:-2,dy:-1),as:.control,radius:18)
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
        source.iconOnly = art.frame.width < 126
        source.frame = NSRect(x:art.frame.minX+9,y:art.frame.minY+9,width:source.iconOnly ? 27:91,height:27)
        title.font = .systemFont(ofSize: tight ? 20 : 24, weight: .bold)
        byline.resting = NSRect(x:origin-1,y:art.frame.maxY+14,width:start-origin-18,height:54)
        title.frame = NSRect(x:0,y:0,width:byline.bounds.width,height:32)
        credits.frame = NSRect(x:0,y:35,width:byline.bounds.width,height:19)
        guard !isHidden else { return }
        let height = min(h,595)
        let top = round((h-height)/2)
        let bottom = top+height-35
        change.frame = NSRect(x:start,y:top,width:128,height:34)
        let headingX = change.isHidden ? start:change.frame.maxX+10
        heading.frame = NSRect(x:headingX,y:top,width:max(1,start+available-headingX),height:34)
        let viewport = NSRect(x:start,y:top+45,width:available,height:max(1,height-90))
        reading.place(in:viewport,count:count,focus:focus,current:current,browsing:browsing,progress:progress) { i in
            if count == 0 { return .init(index:0,title:album.title,start:0,end:album.duration) }
            let text = useText ? (file?.lines[i].text ?? ""):album.chapters[i].name
            return .init(index:i,title:text,start:startTime(i),end:endTime(i))
        }
        previous.frame = NSRect(x:start+2,y:bottom+1,width:34,height:32)
        jump.frame = previous.frame.offsetBy(dx:previous.isHidden ? 0:35,dy:0)
        next.frame = jump.frame.offsetBy(dx:35,dy:0)
        edit.iconOnly = available < 343 && !locate.isHidden
        let editWidth = min(124,edit.intrinsicContentSize.width)
        edit.frame = NSRect(x:start+available-editWidth,y:bottom,width:editWidth,height:34)
        let edge = (next.isHidden ? jump:next).frame.maxX+11
        locate.frame = NSRect(x:edge,y:bottom,width:min(locate.intrinsicContentSize.width,max(0,edit.frame.minX-edge-4)),height:34)
        needsDisplay = true
    }

    override func viewWillMove(toWindow newWindow: NSWindow?) {
        if let window { NotificationCenter.default.removeObserver(self,name:NSWindow.didResignKeyNotification,object:window) }
        if let newWindow {
            NotificationCenter.default.addObserver(self,selector:#selector(lostFocus(_:)),name:NSWindow.didResignKeyNotification,object:newWindow)
        }
        super.viewWillMove(toWindow:newWindow)
    }

    @objc private func lostFocus(_ note:Notification) { reading.finishPull(false) }

    func end() {
        isHidden = true
        file = nil
        browsing = nil
        wheel = 0
        active = false
        lastID = ""
        arrows.clear()
        reading.reset()
    }

    func update(at: Int64, transcript: Transcript?, active: Bool, playing: Bool, force: Bool = false) {
        guard !isHidden else { return }
        let previousSource = lastSource
        let sameFile = transcript?.token == file?.token && transcript?.shift == file?.shift
        file = transcript
        self.active = active
        self.playing = playing
        let same = previousSource == useText && (!useText || sameFile)
        if !same {
            browsing = nil
            wheel = 0
            reading.reset()
        }
        if let chosen = browsing, chosen >= count { browsing = nil }
        position = at
        edit.isEnabled = active
        var low = 0, high = count
        while low < high {
            let i = low+(high-low)/2
            if startTime(i) <= at { low = i+1 } else { high = i }
        }
        anchor = max(0,low-1)
        let following = useText && low < count ? startTime(low) : -1
        let fraction = active && low > 0 ?
            aud_glass_cue_fraction(at,startTime(anchor),endTime(anchor),following) : -1
        current = fraction < 0 ? -1:anchor
        progress = preview ? 0:fraction
        let id = "\(useText):\(hasText):\(count):\(current):\(anchor):\(browsing ?? -1):\(active)"
        if !force && same && id == lastID {
            if !preview { reading.report(progress,animate:playing) }
            return
        }
        let switchPage = !lastID.isEmpty && previousSource != useText
        lastID = id
        lastSource = useText
        let tabVisible = !change.isHidden
        // A freshly loaded transcript has no previous visible tab to slide from.
        if !tabVisible || !hasText {
            change.isHidden = true
            change.selectedSegment = useText ? 0:1
            change.isHidden = !hasText
        } else { change.selectedSegment = useText ? 0:1 }
        let source = browsing == nil ? (hasText ? "" : "章节   ") : "浏览   "
        heading.title = count == 0 ? "专注收听" : "\(source)\(focus+1) / \(count)"
        heading.glyph = browsing == nil ? "audio-lines":"clock"
        heading.setAccessibilityLabel(heading.title + "，回到当前播放位置")
        heading.toolTip = "回到当前播放位置 (⌘L)"
        locate.isHidden = browsing == nil
        previous.isHidden = count < 2
        next.isHidden = count < 2
        previous.isEnabled = focus > 0
        next.isEnabled = focus+1 < count
        let unit = useText ? "句":"章"
        previous.toolTip = "浏览上一"+unit+" (↑)"
        next.toolTip = "浏览下一"+unit+" (↓)"
        previous.setAccessibilityLabel("浏览上一"+unit)
        next.setAccessibilityLabel("浏览下一"+unit)
        edit.title = hasText || file?.preview == true ? "管理字幕":"导入字幕"
        needsLayout = true
        if switchPage { Glass.reveal(reading,from:useText ? -20:20) }
    }
    private func startTime(_ index: Int) -> Int64 {
        useText ? file?.lines[index].start ?? 0 : album.chapters[index].offset
    }
    private func endTime(_ index: Int) -> Int64 {
        useText ? file?.lines[index].end ?? 0 : album.chapters[index].end
    }

    private func choose(_ index: Int) {
        guard index >= 0, index < count, !isHidden else { return }
        let time = startTime(index)
        settleBrowse()
        browsing = nil
        wheel = 0
        hear(time,useText)
    }
    @objc private func showEditor() { manage() }
    @objc private func changeSource() {
        preferText = change.selectedSegment == 0
        follow()
    }
    func checkCueDrag() async { await reading.checkCueDrag() }
    func checkPull() async { await reading.checkPull() }
    func switchSource() { preferText.toggle(); follow() }
    func settleBrowse() { reading.finishPull(true) }
    func cancelPull() -> Bool { reading.finishPull(false) }
    @objc func follow() {
        reading.finishPull(false)
        wheel = 0
        browsing = nil
        refresh()
    }
    private func refresh() {
        update(at:position,transcript:file,active:active,playing:playing,force:true)
    }
    @objc private func browsePrevious() { browse(-1) }
    @objc private func browseNext() { browse(1) }

    func browse(_ steps: Int) {
        guard count > 1, !isHidden else { return }
        reading.finishPull(true)
        let value = min(count-1,max(0,focus+steps))
        guard value != focus else { return }
        browsing = value
        refresh()
    }

    func handleKey(_ event: NSEvent) -> Bool {
        guard !isHidden, event.modifierFlags.intersection([.command,.option,.control,.shift]).isEmpty else { return false }
        switch event.keyCode {
        case 126: browse(-1)
        case 125: browse(1)
        case 116: browse(-4)
        case 121: browse(4)
        case 115: browse(-count)
        case 119: browse(count)
        case 36,76:
            guard browsing != nil else { return false }
            if !event.isARepeat { choose(focus) }
        default: return false
        }
        return true
    }

    override func scrollWheel(with event: NSEvent) {
        guard count > 1, !isHidden else { return }
        if reading.scrollText(event) { return }
        if event.phase == .began { wheel = 0 }
        let unit: CGFloat = event.hasPreciseScrollingDeltas ? 40:1
        wheel += event.scrollingDeltaY
        if abs(wheel) < unit { return }
        let steps = min(3,max(-3,Int(wheel/unit)))
        wheel = wheel.truncatingRemainder(dividingBy:unit)
        window?.makeFirstResponder(self)
        browse(-steps)
    }
}
