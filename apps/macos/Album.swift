import AppKit

func timestamp(_ ms: Int64) -> String {
    let seconds = max(0, ms) / 1000
    return String(format: "%02lld:%02lld:%02lld", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

private final class AlbumBackdrop: NSView {
    var rgb: UInt32 = 0x228d93
    private let lens = GlassLens()
    override var isFlipped: Bool { true }
    override func draw(_ dirtyRect: NSRect) {
        let shade = Palette.color(Int(rgb))
        let radius: CGFloat = Glass.enabled ? 26 : 19
        let card = NSBezierPath(roundedRect: bounds, xRadius: radius, yRadius: radius)
        if !lens.draw(self, as: .album, radius: radius) {
            Palette.rail.setFill()
            card.fill()
        }
        NSGradient(colors: [shade.withAlphaComponent(0.18),shade.withAlphaComponent(0.02)])?.draw(in: card, angle: 95)
    }
}

@MainActor
final class AlbumPanel: NSView, GlassSource, NSTableViewDataSource, NSTableViewDelegate {
    private let shelf: Shelf
    private var album: Album
    private var supplement: Task<Void, Never>?
    private let verify: Bool
    private let offline: Bool
    private var transfer: Task<Void, Never>?
    private var licenceRefresh: Task<Void,Never>?
    private var download: DownloadSnapshot
    private var testingDownload = false
    private var capturedTransfer = false
    private var changingDownload = false
    private let leave: (Error?) -> Void
    private let controller: PlaybackController
    private(set) var follows: Bool
    private lazy var mini = DeskButton(title: "迷你播放器", target: self, action: #selector(showMini), kind: .plain, glyph: "picture-in-picture")
    private lazy var love = DeskButton(title: "收藏当前音频", target: self, action: #selector(likeCurrent), kind: .plain, glyph: "heart")
    private lazy var effects = DeskButton(title: "音效", target: self, action: #selector(chooseSound), kind: .soft, glyph: "equalizer")
    private lazy var more = DeskButton(title: "更多", target: self, action: #selector(moreTools), kind: .plain, glyph: "more-horizontal")
    private lazy var instant = BookmarkButton(title: "在播放处加书签", target: self, action: #selector(markNow), kind: .plain, glyph: "bookmark")
    private lazy var marks = DeskButton(title: "书签", target: self, action: #selector(bookmarks), kind: .plain, glyph: "notebook")
    private lazy var queue = DeskButton(title: "队列", target: self, action: #selector(openQueue), kind: .plain, glyph: "playlist")
    private lazy var level = VolumeButton(controller)
    private lazy var segment = RepeatButton(controller)
    private lazy var timer = SleepButton(controller, iconOnly: false)
    private lazy var skip = SkipButton(shelf, album: album, offline: offline)
    private var current: Int64 = 0
    private var state: Int32 = 0
    private var testStep = 0
    private var testFrames: UInt64 = 0
    private var selected = -1
    private var closing = false
    private let backdrop = AlbumBackdrop()
    private lazy var focusButton = DeskButton(title: "专注收听", target: self, action: #selector(toggleFocus), kind: .soft, glyph: "headphones")
    private lazy var room = ListeningRoom(album,artwork: artwork.image)
    private lazy var roomArt = album.backdrop.flatMap { NSImage(data: $0) }
    private lazy var roomGlass = GlassScene(album: album.backdrop)
    private var colourTask: Task<Void,Never>?
    private var paletteMode: UInt32?
    private var colourField: GlassScene?
    // Keep at most the adjacent layout, scoped to this album panel.
    private var alternate: (style:UInt32, field:GlassScene)?
    private var underlay: GlassScene?
    private let tintAmount = GlassSpring()
    private let consoleLens = GlassLens()
    private let transportLens = GlassLens()
    private let transportLight = TransportLight()
    private let toolsLens = GlassLens()
    var glassPlane: GlassPlane? {
        guard Glass.clear, !closing else {
            if paletteMode != nil { discardColour() }
            return nil
        }
        let style: UInt32 = focusing ? 2 : Glass.dark(self) ? 1 : 0
        guard let tide = Glass.scene(style == 0 ? 0 : 1) else { return nil }
        if paletteMode != style {
            colourTask?.cancel()
            underlay = nil
            tintAmount.set(1,in:self,animate:false)
            let ready = alternate?.style == style ? alternate?.field:nil
            if let current = paletteMode, let old = colourField { alternate = (current,old) }
            else if ready != nil { alternate = nil }
            colourField = ready
            paletteMode = style
            if ready == nil, let png = album.artwork {
                let existing = artwork.jacket
                colourTask = Task { [weak self] in
                    let result = await Task.detached(priority: .userInitiated) { () -> (GlassScene?,GlassScene?) in
                        guard let cover = existing ?? GlassScene(album: png) else { return (nil,nil) }
                        return (cover,tide.coloured(by: cover, style: style))
                    }.value
                    guard let self, !Task.isCancelled, !closing, Glass.clear, paletteMode == style else { return }
                    colourTask = nil
                    artwork.jacket = result.0
                    room.setJacket(result.0)
                    colourField = result.1
                    if result.1 != nil, Glass.moves, window?.isVisible == true {
                        tintAmount.settled = nil
                        tintAmount.set(0,in:self,animate:false)
                        underlay = (focusing ? roomGlass:nil) ?? tide
                        tintAmount.settled = { [weak self] in self?.underlay = nil }
                        tintAmount.set(1,in:self,curve:AUD_SPRING_NAV)
                    }
                    backdrop.needsDisplay = true
                    needsDisplay = true
                }
            }
        }
        let scene = colourField ?? (focusing ? roomGlass : nil) ?? tide
        return GlassPlane(scene: scene, frame: bounds)
    }

    private func discardColour() {
        colourTask?.cancel()
        colourTask = nil
        paletteMode = nil
        alternate = nil
        tintAmount.set(1,in:self,animate:false)
        underlay = nil
        colourField = nil
        artwork.jacket = nil
        room.setJacket(nil)
        toolsLens.clear()
        consoleLens.clear()
    }
    private var returnToEditor = false
    private var focusing: Bool { !room.isHidden }
    private var lastInput: TimeInterval = 0
    private var resting = false
    override var acceptsFirstResponder: Bool { true }
    private let scroll = ListeningScroll()
    private let emptyDirectory = NSTextField(labelWithString: "")
    private let divider = PaintedView(Palette.rule)
    private let artwork = CoverArt()
    private lazy var backlight = CoverBacklight(artwork)
    private lazy var artworkKey = CoverPlaybackKey(artwork)
    private let travel = CoverTransition(frame: .zero)
    private var previewPosition: Int64?
    private var narrowLayout: Bool?
    override var isFlipped: Bool { true }
    override func draw(_ dirtyRect: NSRect) {
        if Glass.enabled {
            if let source = glassPlane {
                if let underlay, Glass.moves, tintAmount.value < 1 {
                    Glass.paint(underlay.image,in:bounds)
                    Glass.paint(source.scene.image,in:source.frame,fraction:max(0,tintAmount.value))
                } else { source.draw() }
            } else { Palette.canvas.setFill(); bounds.fill() }
            let pad: CGFloat = bounds.width < 902 ? 8 : 13
            let start = slider.frame.minY - 9
            let rect = NSRect(x: pad, y: start, width: bounds.width - 2*pad, height: bounds.height-start)
            consoleLens.draw(self, rect: rect, as: .player, radius: 26, inset: 6)
            let transport = previousChapter.frame.union(nextChapter.frame).insetBy(dx: -9, dy: -11)
            transportLens.draw(self, rect: transport, as: .transport, radius: 26, inset: 3)
            if !timer.isHidden, !more.isHidden {
                let tools = timer.frame.union(more.frame).insetBy(dx: -5, dy: -4)
                toolsLens.draw(self, rect: tools, as: .control, radius: tools.height/2)
            }
        } else if focusing {
            if paletteMode != nil { discardColour() }
            Palette.color(0x102632).setFill()
            bounds.fill()
            if !NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast {
                roomArt?.draw(in: bounds, from: .zero, operation: .sourceOver, fraction: 1,
                              respectFlipped: true, hints: [.interpolation: NSImageInterpolation.high.rawValue])
            }
        } else {
            if paletteMode != nil { discardColour() }
            Palette.paper.setFill()
            bounds.fill()
        }
    }
    private let byline = CoverByline(frame:.zero)
    private let bookName = NSTextField(labelWithString: "")
    private let bookCredits = NSTextField(labelWithString: "")
    private let pages = ShelfChoices(["目录","简介"],size:14)
    private let notes = AlbumNotes(frame:.zero)
    private var inNotes: Bool { pages.selectedSegment == 1 }
    private var summaryLine: String {
        let line = String(album.summary.prefix(100)).components(separatedBy:.newlines).first ?? ""
        return line.isEmpty ? "专辑信息" : line
    }
    private let chapters = ListeningTable()
    private var locator: ChapterLocator?
    private lazy var directory = ChapterBrowser(album.chapters,duration:album.duration)
    private lazy var actionsButton = DeskButton(title: "章节操作", target: self, action: #selector(chapterActions), kind: .plain, glyph: "more-horizontal")
    private lazy var elapsed = DeskButton(title: "", target: self, action: #selector(cycleTime), kind: .caption)
    private lazy var fullInfo = DeskButton(title: "专辑简介", target: self, action: #selector(showInfo), kind: .link, glyph: "book-open")
    private let status = NSTextField(labelWithString: "")
    private let bars = OutputBars()
    private let downloadInfo = NSTextField(wrappingLabelWithString: "")
    private let downloadPlate = PaintedView(Palette.rail.withAlphaComponent(0.52),radius:16)
    private let downloadSeal = TransferSeal()
    private let downloadTitle = NSTextField(labelWithString:"")
    private lazy var manage = DeskButton(title:"下载管理",target:self,action:#selector(openTransfers),
                                         kind:.soft,glyph:"hard-drive",height:31,size:13)
    private let progress = DownloadMeter(frame: .zero)
    private lazy var shared = DeskButton(title: "", target: self, action: #selector(openSharedTime), kind: .link)
    private lazy var save = DeskButton(title: "下载专辑", target: self, action: #selector(toggleDownload), kind: .soft, glyph: "download")
    private lazy var remove = DeskButton(title: "移除", target: self, action: #selector(confirmRemoval), kind: .plain)
    private lazy var captions = CaptionView(controller, album: album)
    private lazy var readButton = DeskButton(title: "字幕跟读", target: self, action: #selector(readAlong), kind: .soft, glyph: "book-open")
    private let slider = Timeline()
    private lazy var speed = RateButton(controller, transport: false)
    private lazy var syncButton = SyncButton(shelf, global: false)
    private lazy var back = DeskButton(title: "返回书架", target: self, action: #selector(closePanel), kind: .plain, glyph: "arrow-left")
    private lazy var play = DeskButton(title: "播放", target: self, action: #selector(toggle), kind: .main, glyph: "play-fill")
    private lazy var previousChapter = DeskButton(title: "上一章", target: self, action: #selector(toPrevious), kind: .round, glyph: "skip-back-fill")
    private lazy var nextChapter = DeskButton(title: "下一章", target: self, action: #selector(toNext), kind: .round, glyph: "skip-forward-fill")
    private var playingRow = -1
    private lazy var rewind = DeskButton(title: "快退", target: self, action: #selector(earlier), kind: .round)
    private lazy var advance = DeskButton(title: "快进", target: self, action: #selector(later), kind: .round)
    private lazy var pick = DeskButton(title: "播放选中", target: self, action: #selector(chapter), kind: .soft, glyph: "play-fill")
    private lazy var stop = DeskButton(title: "停止", target: self, action: #selector(stopPlaying), kind: .round, glyph: "stop-fill")

    init(shelf: Shelf, album: Album, offline: Bool, controller: PlaybackController, verify: Bool, leave: @escaping (Error?) -> Void) {
        self.controller = controller
        self.follows = album.current && controller.active
        self.shelf = shelf
        self.album = album
        self.offline = offline
        self.download = album.download
        self.verify = verify
        self.leave = leave
        super.init(frame: .zero)
        install()
        if !offline { loadSupplement() }
    }

    // Do not replace the panel or its token when a delayed image arrives.
    private func loadSupplement() {
        supplement = Task { [weak self, shelf, token = album.token, key = album.key] in
            do {
                while !Task.isCancelled {
                    try await Task.sleep(nanoseconds: 120_000_000)
                    let (update, pending) = try await shelf.pollAlbum(token, key: key)
                    guard !Task.isCancelled, let self, !closing, self.album.token == token else { return }
                    if let update {
                        if update.rule.state >= 0 { skip.reflect(update.rule) }
                        if album.artwork != update.artwork {
                            discardColour()
                            album.artwork = update.artwork
                            album.tint = update.tint
                            album.backdrop = update.backdrop
                            backdrop.rgb = update.tint
                            artwork.image = update.artwork.flatMap { NSImage(data: $0) }
                            room.art.image = artwork.image
                            roomArt = update.backdrop.flatMap { NSImage(data: $0) }
                            roomGlass = GlassScene(album: update.backdrop)
                            backdrop.needsDisplay = true
                            needsDisplay = true
                        }
                    }
                    if !pending { return }
                }
            } catch {
                guard !Task.isCancelled, let self, !closing else { return }
                leave(error)
            }
        }
    }

    required init?(coder: NSCoder) { return nil }

    override func layout() {
        super.layout()
        let w = bounds.width, h = bounds.height
        guard w > 0, h > 0 else { return }
        let narrow = w < 902
        let short = h < 600
        let pad: CGFloat = narrow ? 18 : 27
        let top: CGFloat = short ? 50 : 63
        let footer: CGFloat = Glass.enabled ? (short ? 96 : 111) : (short ? 94 : 109)
        let contentHeight = max(1, h - top - footer - 9)
        let side = round(max(200, min(w * 0.323, 368)))
        if narrowLayout != narrow {
            narrowLayout = narrow
            directory.smallWidth(narrow)
            skip.compactLabel = narrow
            for item in [timer, actionsButton] {
                item.iconOnly = narrow
            }
        }
        let headerY = round(top/2) - 17
        back.frame = NSRect(x: pad-9, y: headerY, width: 108, height: 34)
        var right = w-pad
        for b in [more, syncButton, effects, marks, love, skip, timer] as [DeskButton] where !b.isHidden {
            let width: CGFloat = b === effects ? 78 : b === skip ? min(narrow ? 117 : 206,b.intrinsicContentSize.width) :
                               b === timer && !narrow ? min(139,b.intrinsicContentSize.width) : 34
            right -= width
            b.frame = NSRect(x: right, y: headerY, width: width, height: 34)
            right -= narrow ? 3 : 6
        }
        let focusWidth: CGFloat = narrow && !shared.isHidden ? 34 : 116
        focusButton.iconOnly = focusWidth == 34
        focusButton.frame = NSRect(x: pad+109, y: headerY, width: focusWidth, height: 34)
        if !shared.isHidden {
            let start = focusButton.frame.maxX + 8
            shared.frame = NSRect(x: start, y: headerY, width: max(0,min(197,right-start-6)), height: 34)
        }
        backdrop.frame = NSRect(x: pad, y: top, width: side, height: contentHeight)
        layoutBookInfo(side, contentHeight)
        let start = backdrop.frame.maxX + pad
        let space = w-start-pad
        let heading = directory.heading
        pages.frame = NSRect(x:start,y:top,width:128,height:34)
        readButton.iconOnly = space < 385
        let readWidth: CGFloat = readButton.iconOnly ? 34:110
        readButton.frame = NSRect(x: w-pad-readWidth, y: top, width: readWidth, height: 34)
        let meta = pages.frame.maxX + 13
        heading.frame = NSRect(x: meta,y: top+9,width: max(0, readButton.frame.minX-meta-6),height:21)
        let barY = top+43
        directory.tools.frame = NSRect(x: start, y: barY, width: space, height: 34)
        let bottom = top+contentHeight
        notes.frame = NSRect(x:start,y:barY,width:space,height:max(1,bottom-barY))
        let toolWidth: CGFloat = narrow ? 34 : 107
        actionsButton.frame = NSRect(x: w-pad-toolWidth, y: bottom-34, width: toolWidth, height: 34)
        pick.frame = NSRect(x: actionsButton.frame.minX-116, y: bottom-34, width: 111, height: 34)
        queue.frame = NSRect(x: start, y: bottom-34, width: max(72,min(178,pick.frame.minX-start-6)), height: 34)
        scroll.frame = NSRect(x: start, y: barY+43, width: space, height: max(25, bottom-41-barY-43))
        divider.frame = NSRect(x: start, y: scroll.frame.minY-3, width: space, height: 1)
        emptyDirectory.frame = NSRect(x: start, y: scroll.frame.midY-10, width: space, height: 24)
        captions.frame = NSRect(x: pad, y: top, width: w-2*pad, height: contentHeight)
        room.frame = captions.frame
        layoutPlayback(w, h, pad, footer)
        if Glass.enabled { needsDisplay = true }
    }

    private func layoutBookInfo(_ side: CGFloat, _ height: CGFloat) {
        let tight = height < 418
        let shallow = height < 313
        let inset: CGFloat = side < 270 ? 12:18
        let available = side-2*inset
        let bottom = height - (tight ? 9:14)
        let compact = available < 260
        let actWidth:CGFloat = save.isHidden ? 0:compact ? 98:107
        let removeWidth:CGFloat = remove.isHidden ? 0:47
        let mini = available < 210 && actWidth > 0
        manage.iconOnly = mini
        manage.title = compact && actWidth > 0 ? "管理":"下载管理"
        let manageWidth:CGFloat = mini ? 31 : compact && actWidth > 0 ? 66:103
        let x = round((side-actWidth-removeWidth-manageWidth-6)/2)
        save.frame = NSRect(x:x,y:bottom-31,width:actWidth,height:31)
        manage.frame = NSRect(x:x+actWidth+3,y:bottom-31,width:manageWidth,height:31)
        remove.frame = NSRect(x:manage.frame.maxX+3,y:bottom-31,width:removeWidth,height:31)
        // The same well holds the acknowledgement, rate and expiry notice.
        // Reserve the track even before the first network chunk arrives.
        let wellHeight: CGFloat = shallow ? 44:55
        let y0 = bottom - 36 - wellHeight
        downloadPlate.frame = NSRect(x:inset-5,y:y0,width:available+10,height:wellHeight)
        let badge: CGFloat = available < 217 || shallow ? 0:55
        downloadSeal.isHidden = badge == 0
        downloadSeal.frame = NSRect(x:inset-3,y:y0+round((wellHeight-44)/2)-1,width:55,height:44)
        let start = inset + (badge > 0 ? badge:6)
        let width = side - inset - start - 5
        let textY0 = y0 + (shallow ? 2:7)
        downloadTitle.frame = NSRect(x:start,y:textY0,width:width,height:18)
        downloadTitle.font = .systemFont(ofSize:compact ? 12:13,weight:.semibold)
        downloadInfo.frame = NSRect(x:start,y:textY0+19,width:width,height:16)
        downloadInfo.maximumNumberOfLines = 1
        downloadInfo.preferredMaxLayoutWidth = width
        progress.frame = NSRect(x:start,y:y0+wellHeight-7,width:width,height:4)
        let rule = y0 - (tight ? 4:8)
        let header: CGFloat = tight ? 14:22
        let gap: CGFloat = tight ? 11:16
        let creditHeight: CGFloat = album.credits.isEmpty || shallow ? 0:21
        let linkHeight: CGFloat = shallow ? 0:28
        let text = 31 + creditHeight + linkHeight
        let space = rule - header - gap - text - (tight ? 4:8)
        let bookHeight = max(52,min(floor(space),366,round(side * 0.98)))
        let bookWidth = round(bookHeight * 0.80)
        let y = header + max(0,round((space-bookHeight)*0.48))
        artwork.frame = NSRect(x:round((side-bookWidth)/2),y:y,width:bookWidth,height:bookHeight)
        backlight.frame = NSRect(x:0,y:0,width:side,height:min(height,artwork.frame.maxY+54))
        backlight.needsDisplay = true
        artworkKey.align()
        let textY = artwork.frame.maxY + gap
        byline.resting = NSRect(x:inset,y:textY,width:available,height:text)
        bookName.frame = NSRect(x:0,y:0,width:available,height:31)
        bookCredits.isHidden = creditHeight == 0
        bookCredits.frame = NSRect(x:0,y:bookName.frame.maxY,width:available,height:creditHeight)
        fullInfo.isHidden = shallow
        fullInfo.frame = NSRect(x:0,y:bookCredits.frame.maxY,width:available,height:linkHeight)
    }

    private func layoutPlayback(_ w: CGFloat, _ h: CGFloat, _ pad: CGFloat, _ footer: CGFloat) {
        let y = round(h - footer * (Glass.enabled ? 0.45 : 0.42))
        let narrow = w < 902
        let gap: CGFloat = narrow ? 40 : 49
        let side: CGFloat = narrow ? 32 : 36
        let trackPad = Glass.enabled ? pad + 5 : pad - 5
        slider.frame = NSRect(x: trackPad, y: h-footer + (Glass.enabled ? 5 : 0), width: w-2*trackPad, height: 23)
        for (index, button) in [previousChapter,rewind,play,advance,nextChapter].enumerated() {
            let width: CGFloat = button === play ? 48 : 36
            button.frame = NSRect(x: round(w/2)+CGFloat(index-2)*gap-width/2, y: y-width/2, width: width, height: width)
        }
        transportLight.frame = previousChapter.frame.union(nextChapter.frame).insetBy(dx: -9, dy: -11)
        let line = max(1, previousChapter.frame.minX - pad - 12)
        let offset: CGFloat = bars.isHidden || line < 150 ? 0 : OutputBars.width+7
        bars.frame = offset == 0 ? .zero : NSRect(x:pad,y:y-21,width:OutputBars.width,height:17)
        status.frame = NSRect(x:pad+offset,y:y-23,width:line-offset,height:21)
        elapsed.frame = NSRect(x: pad+1, y: y, width: line, height: 23)
        var right = w-pad
        for button in [mini, stop, instant, segment, level] as [DeskButton] where !button.isHidden {
            right -= side
            button.frame = NSRect(x: right, y: y-side/2, width: side, height: side)
            right -= narrow ? 1 : 4
        }
        speed.frame = NSRect(x: right-61, y: y-15, width: 58, height: 30)
    }

    func applyDisplay() {
        bookName.font = .systemFont(ofSize: min(25,ReadingStyle.text(22)), weight: .bold)
        needsLayout = true
        bookCredits.font = .systemFont(ofSize: min(17, ReadingStyle.text(13)))
        fullInfo.font = .systemFont(ofSize:min(16,ReadingStyle.text(13)),weight:.medium)
        notes.display(album)
        chapters.rowHeight = max(53, ReadingStyle.text(32) + 15)
        chapters.reloadData()
    }

    private func install() {
        let title = bookName
        title.stringValue = album.title
        title.lineBreakMode = .byTruncatingTail
        title.textColor = Palette.ink
        let credits = bookCredits
        credits.stringValue = album.credits.components(separatedBy: .newlines).filter { !$0.isEmpty }.joined(separator: "  ·  ")
        backdrop.rgb = album.tint
        artwork.corner = 11
        for field in [title, credits, downloadInfo] {
            field.alignment = .center
            field.maximumNumberOfLines = 1
            field.lineBreakMode = .byTruncatingTail
            if field !== title { field.textColor = Palette.secondary }
        }
        pages.setAccessibilityLabel("专辑详情")
        pages.selectedSegment = 0
        pages.action = #selector(switchPage)
        pages.target = self
        fullInfo.setAccessibilityHelp("查看完整书名、演职人员和简介")
        fullInfo.setAccessibilityLabel("查看专辑简介")
        fullInfo.title = summaryLine
        fullInfo.iconSize = 13
        fullInfo.inset = 8
        fullInfo.gap = 5
        artwork.image = album.artwork.flatMap { NSImage(data: $0) }
        artwork.addGestureRecognizer(NSClickGestureRecognizer(target: self, action: #selector(showInfo)))
        for key in [artworkKey,room.playbackKey] {
            key.target = self
            key.action = #selector(toggle)
        }
        room.art.addGestureRecognizer(NSClickGestureRecognizer(target:self,action:#selector(toggle)))
        scroll.rowLight = GlassFeedback()
        scroll.prepareVerticalList()
        chapters.style = .plain
        chapters.backgroundColor = .clear
        chapters.headerView = nil
        applyDisplay()
        let heading = directory.heading
        readButton.opticalRole = .control
        focusButton.opticalRole = .control
        readButton.inset = 11
        readButton.iconSize = 16
        readButton.setAccessibilityHelp("导入本机字幕并跟随播放")
        captions.onExit = { [weak self] in self?.setCaptionMode(false) }
        captions.onDocument = { [weak self] in self?.refreshRoom(force: true) }
        focusButton.setAccessibilityHelp("专注收听 (⌘I)")
        focusButton.inset = 10
        room.source.target = self
        room.source.action = #selector(openTransfers)
        room.manage = { [weak self] in self?.leaveFocus(editor: true) }
        room.seek = { [weak self] at in
            guard let self, focusing, follows, controller.active, !closing, canPlay else { return }
            go(at)
        }
        room.hear = { [weak self] at, text in
            guard let self, self.focusing, !self.closing, self.canPlay else { return }
            if text {
                guard follows && controller.active, captions.transcript?.preview == false else { return }
                controller.command(6,at: at)
            } else {
                directory.choose()
                command(-2,at: at)
            }
        }
        for button in [directory.jump,room.jump] {
            button.target = self
            button.action = #selector(jumpTime)
        }
        directory.locate.isEnabled = false
        directory.changed = { [weak self] selection in
            guard let self else { return }
            chapters.deselectAll(nil)
            chapters.reloadData()
            if let i = selection {
                chapters.selectRowIndexes(IndexSet(integer: i), byExtendingSelection: false)
                chapters.scrollRowToVisible(i)
            } else if !directory.visible.isEmpty { chapters.scrollRowToVisible(0) }
            refreshSelection()
            updateEmptyDirectory()
        }
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("chapter"))
        column.title = "目录 · 共 \(album.chapters.count) 章"
        column.width = 590
        column.resizingMask = .autoresizingMask
        chapters.addTableColumn(column)
        chapters.columnAutoresizingStyle = .firstColumnOnlyAutoresizingStyle
        chapters.delegate = self
        chapters.dataSource = self
        chapters.target = self
        chapters.doubleAction = #selector(chapter)
        scroll.documentView = chapters
        scroll.observeDocument()
        chapters.reloadData()
        slider.setAccessibilityLabel("整书播放位置")
        slider.preview = { [weak self] value in
            guard let self else { return }
            previewPosition = value
            if let value { slider.showHint(self.album, value: value) }
            renderTime(chapter: selected)
        }
        slider.onSeek = { [weak self] value in
            guard let self else { return }
            go(slider.span.absolute(value))
        }
        elapsed.leading = true
        elapsed.toolTip = "切换全书进度、本章进度和剩余时间。按当前倍速估算，未扣除跳过或静音。"
        elapsed.setAccessibilityLabel("切换播放时间显示")
        elapsed.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        status.lineBreakMode = .byTruncatingTail
        status.textColor = .secondaryLabelColor
        play.iconSize = 21
        back.inset = 9
        for button in [mini, love, instant, marks, more, previousChapter, nextChapter, rewind, advance, stop, play] {
            button.setAccessibilityLabel(button.title)
            button.toolTip = button.title
            button.iconOnly = true
            button.inset = 0
        }
        effects.inset = 9
        effects.gap = 6
        effects.toolTip = "音效与快节奏"
        stop.iconSize = 15
        for button in [rewind,advance,previousChapter,nextChapter] {
            button.iconSize = 20
            button.pressDirection = button === rewind || button === previousChapter ? -1 : 1
        }
        instant.bind(controller)
        mini.toolTip = "切换至浮动播放器，收听不会中断"
        skip.sample = { [weak self] in
            guard let self, follows else { return nil }
            return controller.skipSample(for:album)
        }
        syncButton.useCompactIcon(true)
        speed.bookTitle = album.title
        speed.bookDuration = album.duration
        speed.changed = { [weak self] in guard let self else { return }; renderTime(chapter: selected) }
        speed.isEnabled = false
        syncButton.isHidden = offline
        if !offline { syncButton.monitor() }
        Task { [weak self, shelf] in
            guard let self else { return }
            await controller.readPreferences()
            guard !closing else { return }
            refreshSound()
            controller.renderSkips(rewind,advance)
            level.refresh()
            speed.refresh()
            renderTime(chapter: selected)
            if verify {
                do {
                    try await controller.applyRate(150, mode: 0, transport: false, token: controller.selectionRate.token)
                    let result = try await shelf.progress(global: false)
                    guard result.speed == 150 else { exit(EXIT_FAILURE) }
                    speed.refresh()
                    toggle()
                } catch { exit(EXIT_FAILURE) }
            }
        }
        downloadInfo.font = .systemFont(ofSize: 11.5)
        downloadInfo.cell?.wraps = false
        downloadInfo.alignment = .left
        downloadTitle.lineBreakMode = .byTruncatingTail
        downloadPlate.opticalRole = .settingsCard
        downloadSeal.setAccessibilityElement(false)
        manage.setAccessibilityHelp("下载管理，查看队列和更新许可")
        manage.setAccessibilityLabel("下载管理")
        remove.toolTip = "移除本机下载"
        remove.setAccessibilityLabel("移除本机下载")
        for key in [save,manage,remove] {
            key.radius = 16
            key.controlHeight = 31
            key.iconSize = 14
            key.gap = 4
        }
        progress.setAccessibilityElement(true)
        progress.setAccessibilityRole(.progressIndicator)
        progress.setAccessibilityLabel("专辑下载进度")
        shared.isHidden = album.sharedTarget == -1
        shared.title = album.sharedTarget < 0 ? "分享位置已失效" : "分享位置  ·  \(preciseTime(album.sharedTarget))"
        shared.setAccessibilityHelp("跳到分享位置")
        shared.isEnabled = canPlay && album.sharedTarget >= 0
        save.opticalRole = .control
        save.inset = 9
        remove.inset = 6
        more.toolTip = "收藏音频、分享与本书收听明细"
        marks.isHidden = album.key.isEmpty
        actionsButton.setAccessibilityHelp("循环本章、在章首加书签或分享章节")
        for button in [pick, actionsButton, queue] {
            button.inset = 10
            button.iconSize = 15
        }
        artwork.byline = byline
        for field:NSView in [title,credits,fullInfo] { byline.addSubview(field) }
        for v: NSView in [backlight, artwork, artworkKey, byline, downloadPlate, downloadSeal, downloadTitle, downloadInfo, progress, save, manage, remove] {
            backdrop.addSubview(v)
        }
        emptyDirectory.alignment = .center
        emptyDirectory.textColor = Palette.secondary
        updateEmptyDirectory()
        for v: NSView in [back, focusButton, shared, more, effects, marks, love, skip, timer, syncButton, backdrop,
                          pages, heading, directory.tools, readButton, divider, scroll, emptyDirectory, notes,
                          queue, pick, actionsButton, captions, room, slider, bars, status, elapsed,
                          previousChapter, rewind, play, advance, nextChapter, speed, level, segment, instant, stop, mini] {
            addSubview(v)
        }
        transportLight.install(on: self, keys: [previousChapter,rewind,play,advance,nextChapter])
        renderDownload(download)
        if download.busy { changeDownload(0) }
        if follows { update(controller.status.state, controller.status.position) }
        else { update(0, 0) }
    }

    private func updateEmptyDirectory() {
        emptyDirectory.isHidden = inNotes || focusing || !directory.visible.isEmpty || !captions.isHidden
        emptyDirectory.stringValue = directory.search.stringValue.isEmpty ? "这本书没有分章，可直接播放" : "没有匹配的章节，试试章名或序号"
    }

    private var canPlay: Bool {
        download.local ? download.state == 4 : album.restriction.isEmpty
    }

    private func scheduleLicenceRefresh(_ value: DownloadSnapshot) {
        licenceRefresh?.cancel()
        guard value.state == 4, !testingDownload, !closing else { return }
        let remaining = Double(value.until) - Date().timeIntervalSince1970
        let interval = max(1,min(remaining,60))
        licenceRefresh = Task { [weak self] in
            try? await Task.sleep(nanoseconds:UInt64(interval*1_000_000_000))
            guard !Task.isCancelled, let self, !closing, !changingDownload else { return }
            changeDownload(0)
        }
    }

    private func renderDownload(_ value: DownloadSnapshot) {
        scheduleLicenceRefresh(value)
        let previous = download
        download = value
        let hasFile = value.state != 0
        let tooltip = value.text.isEmpty ? value.caption:value.text
        let due = value.state == 4 && Double(value.until) - Date().timeIntervalSince1970 <= 3*86400
        room.source.isHidden = !value.local || value.state != 4
        room.source.title = offline ? "离线收听":"本机播放"
        room.source.setAccessibilityHelp("下载管理 · " + tooltip)
        room.source.setAccessibilityLabel(room.source.title + "，打开下载管理")
        downloadTitle.stringValue = value.heading
        downloadTitle.textColor = value.state > 4 || due ? Palette.danger:Palette.accent
        downloadInfo.stringValue = value.caption
        downloadInfo.textColor = value.state > 4 || due ? Palette.danger:Palette.secondary
        let percent = value.total > 0 ? Int32(min(1,max(0,Double(value.bytes)/Double(value.total)))*10000) : -1
        downloadSeal.display(value.state,percent)
        manage.isEnabled = !changingDownload
        progress.isHidden = !(value.busy || value.state == 3) || value.total == 0
        progress.fraction = CGFloat(value.bytes) / CGFloat(max(1, value.total))
        remove.isHidden = !hasFile || value.busy || (1...3).contains(state)
        remove.isEnabled = !changingDownload && !(1...3).contains(state)
        save.isHidden = !value.allowed || (value.state == 4 && value.local && !value.canStream)
        save.isEnabled = !changingDownload && (value.state != 4 || !(1...3).contains(state))
        switch value.state {
        case 1, 2: save.title = "暂停下载"
        case 3: save.title = "继续下载"
        case 4: save.title = value.local ? "在线播放" : "本机播放"
        case 5: save.title = "重试下载"
        case 6: save.title = "重新验证"
        case 7: save.title = "更新许可"
        default: save.title = "下载专辑"
        }
        save.glyph = value.busy ? "pause-fill" : (value.state == 4 ? "play-fill" : "download")
        needsLayout = true
        if value.state != previous.state || value.local != previous.local { update(state, current) }
    }

    @objc private func openTransfers() {
        if !closing && !changingDownload { controller.tools("transfers") }
    }

    func transfersDidChange() {
        guard !closing, !changingDownload else { return }
        changeDownload(0)
    }

    @objc private func toggleDownload() {
        changeDownload(download.busy ? 2 : download.state == 7 ? 6 : download.state == 4 ? (download.local ? 5 : 4) : 1)
    }

    @objc private func confirmRemoval() {
        guard let window, !changingDownload, !download.busy, !(1...3).contains(state) else { return }
        let alert = NSAlert()
        alert.messageText = "移除《\(album.title)》的本机下载？"
        alert.informativeText = "会删除本机音频和未完成的下载。站点书目、收藏和已记录的收听历史会保留。"
        alert.addButton(withTitle: "取消")
        alert.addButton(withTitle: "移除下载").hasDestructiveAction = true
        alert.beginSheetModal(for: window) { [weak self] response in
            if response == .alertSecondButtonReturn { self?.changeDownload(3) }
        }
    }

    private func changeDownload(_ action: Int32) {
        guard !closing, !changingDownload else { return }
        transfer?.cancel()
        licenceRefresh?.cancel()
        changingDownload = action != 0
        renderDownload(download)
        transfer = Task {
            do {
                var value = try await shelf.download(action)
                try Task.checkCancellation()
                changingDownload = false
                if download.local && (action == 3 || value.heading.isEmpty) { closePanel(); return }
                while true {
                    renderDownload(value)
                    if testingDownload && !capturedTransfer && value.busy && value.bytes > 0 && value.bytes < value.total {
                        capturedTransfer = true
                        snapshot(window, "download") {}
                    }
                    if action == 4 || action == 5 { command(-1, at: -1); return }
                    if !value.busy { break }
                    try await Task.sleep(nanoseconds: 450_000_000)
                    value = try await shelf.download()
                    try Task.checkCancellation()
                }
                if testingDownload {
                    guard value.state == 4, value.total == value.bytes, value.total > 0,
                          !save.isHidden, save.title == "本机播放" else { exit(EXIT_FAILURE) }
                    NSApp.terminate(nil)
                }
            } catch {
                guard !Task.isCancelled else { return }
                if testingDownload { exit(EXIT_FAILURE) }
                if (error as? ShelfError)?.signedOut == true { leave(error); return }
                changingDownload = false
                renderDownload(download)
                downloadInfo.textColor = Palette.danger
                downloadInfo.stringValue = (error as? ShelfError)?.message ?? "下载操作失败，请重试"
            }
        }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { directory.visible.count }
    func tableViewSelectionDidChange(_ notification: Notification) { scroll.markSelection(); refreshSelection() }
    private func refreshSelection() {
        pick.isEnabled = canPlay && directory.visible.indices.contains(chapters.selectedRow)
        actionsButton.isEnabled = pick.isEnabled && !album.key.isEmpty
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard directory.visible.indices.contains(row) else { return nil }
        let index = directory.visible[row]
        let chapter = album.chapters[index]
        let cell = tableView.makeView(withIdentifier: ChapterRowCell.key, owner: self) as? ChapterRowCell
            ?? ChapterRowCell(frame: .zero)
        cell.show(chapter, index: index, playing: index == playingRow, position: current,
                  enabled: canPlay, hasTools: canPlay && !album.key.isEmpty)
        cell.selectChapter = { [weak self] tools in
            guard let self, !self.closing, self.canPlay, self.directory.visible.indices.contains(row),
                  self.directory.visible[row] == index else { return }
            chapters.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
            if tools { chapterActions() } else { self.chapter() }
        }
        cell.locate = { [weak self] button in
            guard let self, !closing, canPlay, directory.visible.indices.contains(row),
                  directory.visible[row] == index else { return }
            chapters.selectRowIndexes(IndexSet(integer:row),byExtendingSelection:false)
            showLocator(from:button,index:index,local:true)
        }
        return cell
    }
    func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
        ListeningRow()
    }

    private func update(_ newState: Int32, _ position: Int64) {
        state = newState
        bars.present(controller,state:state)
        let levels = follows ? controller.audibleLevels(state) : 0
        artwork.backlight?.respond(focusing ? 0:levels)
        room.art.backlight?.respond(focusing ? levels:0)
        current = position
        let active = (1...3).contains(state)
        let allowed = canPlay
        let hide = download.state == 0 || download.busy || active
        if remove.isHidden != hide { remove.isHidden = hide; needsLayout = true }
        remove.isEnabled = !changingDownload && !active
        if download.state == 4 { save.isEnabled = !changingDownload && !active }
        slider.update(album,at:position,player:controller,active:active)
        slider.isEnabled = allowed
        rewind.isEnabled = active
        advance.isEnabled = active
        stop.isEnabled = active
        play.isEnabled = allowed
        refreshSelection()
        directory.jump.isEnabled = allowed && album.duration > 0
        room.jump.isEnabled = directory.jump.isEnabled
        if !allowed { locator?.dismiss() }
        readButton.isEnabled = active
        focusButton.isEnabled = allowed || focusing
        if !active && captions.presented {
            captions.end()
            returnToEditor = false
            if !focusing { setCaptionMode(false) }
        }
        let start = download.local ? "本机播放" : (download.state == 4 ? "在线播放" : "播放")
        play.title = state == 3 ? "继续" : (active ? "暂停" : (state == 4 ? "重新播放" : start))
        play.showPlayback(state)
        play.setAccessibilityLabel(play.title)
        play.toolTip = play.title + " (空格)"
        for key in [artworkKey,room.playbackKey] {
            key.update(play,state:state,at:position,length:album.duration)
        }
        let oldHidden = [mini.isHidden,love.isHidden,queue.isHidden]
        mini.isHidden = !active
        controller.renderSkips(rewind,advance)
        controller.renderHeart(love)
        if !active { love.isHidden = true }
        level.refresh()
        segment.isEnabled = active
        segment.refresh()
        timer.isEnabled = active
        timer.refresh()
        back.setAccessibilityHelp(active ? "返回书架并保持播放" : "返回书架")
        let anchor = active && controller.queue.track != 0 && controller.segment.upper > 0 ?
            min(current, controller.segment.upper-1) : current
        if active && focusing && !captions.presented { captions.start(anchor,editor: false) }
        if active && captions.presented { captions.update(anchor,detectTrack:true) }
        if focusing { refreshRoom() }
        let row = album.chapterIndex(at: anchor) ?? -1
        renderTime(chapter: row)
        let sound = active ? row : -1
        if sound != playingRow {
            let rows = [playingRow, sound].compactMap { directory.visible.firstIndex(of: $0) }
            playingRow = sound
            chapters.reloadData(forRowIndexes: IndexSet(rows), columnIndexes: IndexSet(integer: 0))
        }
        if sound >= 0, let i = directory.visible.firstIndex(of: sound),
           let cell = chapters.view(atColumn: 0, row: i, makeIfNecessary: false) as? ChapterRowCell {
            cell.update(current, in: album.chapters[sound])
        }
        previousChapter.isEnabled = active
        let order = controller.queue
        queue.isHidden = !active || order.total == 0 || inNotes || !captions.isHidden || focusing
        if oldHidden != [mini.isHidden,love.isHidden,queue.isHidden] { needsLayout = true }
        if !queue.isHidden { queue.title = "队列 \(order.number)/\(order.total)" }
        let tracks = active && order.track != 0
        previousChapter.toolTip = tracks ? "队列上一项" : "上一章"
        nextChapter.toolTip = tracks ? "队列下一项" : "下一章"
        nextChapter.isEnabled = active && (tracks ? order.number < order.total : row + 1 < album.chapters.count)
        let focus = active ? row : -1
        if selected != focus {
            selected = focus
            directory.update(focus)
        }
        let name = row >= 0 ? album.chapters[row].name : ""
        let label: String
        switch state {
        case 1: label = "正在缓冲…"
        case 2: label = "正在播放"
        case 3: label = "已暂停"
        case 4: label = "播放结束"
        default: label = "双击章节可从指定位置播放"
        }
        status.stringValue = allowed ? (active ? "\(label)  ·  \(name)" : label) :
            (download.local ? "请在下载完成且许可有效时播放" : album.restriction)
        if active && controller.sleep.mode == 3 { status.stringValue = "定时结束，已暂停  ·  \(name)" }
        if active && controller.segment.current > 0 {
            status.stringValue = repeatLabel(controller.segment) + "  ·  " + status.stringValue
        }
        if active && !controller.sourceName.isEmpty && !controller.substituted {
            status.stringValue = controller.sourceName + "  ·  " + status.stringValue
        }
        if active && controller.substituted {
            status.stringValue = "网络中断，已转本机  ·  " + status.stringValue
            if !download.local && !changingDownload { changeDownload(0) }
        }
        instant.isEnabled = active
        instant.reflect(active)
        if active, let result = controller.markNotice { status.stringValue = result }
        if active && controller.volume.disconnected == 1 {
            status.stringValue = "设备已断开，播放已暂停。点击音量按钮重新选择输出。"
        }
        status.font = .systemFont(ofSize: 13, weight: active ? .semibold : .regular)
        status.textColor = active ? Palette.ink : Palette.secondary
    }

    override func keyDown(with event: NSEvent) {
        if focusing, room.handleKey(event) { return }
        super.keyDown(with:event)
    }

    override func cancelOperation(_ sender: Any?) {
        if focusing && room.cancelPull() { return }
        if focusing { leaveFocus(editor: returnToEditor) }
        else if captions.presented { clearCaptions() }
        else if inNotes { showDirectory() }
        else { closePanel() }
    }

    // The playback clock already ticks while listening. No idle timer,
    // hidden buttons, layout changes or extra keyboard focus stops.
    func wakeRoom() {
        lastInput = ProcessInfo.processInfo.systemUptime
        if resting { setResting(false) }
    }

    private func setResting(_ dim: Bool, immediate: Bool = false) {
        guard resting != dim else { return }
        resting = dim
        let animate = !immediate && Glass.clear && Glass.moves && window?.isVisible == true
        NSAnimationContext.runAnimationGroup { context in
            context.duration = animate ? (dim ? 0.46:0.12):0
            func apply(_ controls: [NSView], _ alpha: CGFloat) {
                for item in controls {
                    let opacity: CGFloat = dim ? alpha:1
                    if animate { item.animator().alphaValue = opacity }
                    else { item.alphaValue = opacity }
                }
            }
            apply([back,skip,effects,love,more,marks,syncButton],0.72)
            apply(room.secondaryControls,0.64)
            apply([room.playbackKey],0.44)
        }
    }

    private func refreshRoom(force: Bool = false) {
        guard focusing else { return }
        let anchor = controller.queue.track != 0 && controller.segment.upper > 0 && follows ?
            min(current,controller.segment.upper-1) : current
        room.update(at:anchor,transcript:captions.transcript,active:follows && controller.active,playing:state == 2,force:force)
        guard state == 2, follows, Glass.moves, Glass.clear, room.browsedLine == nil,
              window?.isKeyWindow == true, window?.attachedSheet == nil,
              !(window?.firstResponder is NSControl), !NSWorkspace.shared.isVoiceOverEnabled,
              NSEvent.pressedMouseButtons == 0 else { wakeRoom(); return }
        setResting(ProcessInfo.processInfo.systemUptime-lastInput >= 6)
    }

    @objc private func toggleFocus() {
        guard !closing else { return }
        if focusing { leaveFocus(editor: returnToEditor); return }
        guard canPlay else { return }
        let origin = travel.origin(artwork,in:self)
        returnToEditor = captions.presented
        if returnToEditor { captions.showEditor(false) }
        else if follows && controller.active { captions.start(current,editor: false) }
        setCaptionMode(true)
        appearance = NSAppearance(named: .darkAqua)
        focusButton.title = "退出专注"
        focusButton.selected = true
        focusButton.setAccessibilityHelp("退出专注 (Esc)")
        room.isHidden = false
        wakeRoom()
        (window as? ReaderWindow)?.immersive = true
        refreshRoom(force: true)
        window?.makeFirstResponder(self)
        needsDisplay = true
        needsLayout = true
        travel.move(from: origin,to: room.art,in:self,entering:true,reveal:room)
    }

    private func leaveFocus(editor: Bool) {
        locator?.dismiss()
        let origin = travel.origin(room.art,in:self)
        setResting(false,immediate:true)
        (window as? ReaderWindow)?.immersive = false
        room.end()
        appearance = nil
        focusButton.title = "专注收听"
        focusButton.selected = false
        focusButton.setAccessibilityHelp("专注收听 (⌘I)")
        if editor && captions.presented { captions.showEditor(true) }
        else { captions.end() }
        setCaptionMode(captions.presented)
        returnToEditor = false
        window?.makeFirstResponder(self)
        needsDisplay = true
        needsLayout = true
        if !captions.presented {
            travel.move(from: origin,to: artwork,in:self,entering:false,reveal:backdrop)
        }
    }

    private func setCaptionMode(_ visible: Bool) {
        let hideList = visible || inNotes
        for view: NSView in [pick,actionsButton,directory.tools,scroll,directory.heading,divider] {
            view.isHidden = hideList
        }
        pages.isHidden = visible
        notes.isHidden = visible || !inNotes
        readButton.isHidden = visible
        backdrop.isHidden = visible
        queue.isHidden = hideList || !(1...3).contains(state) || controller.queue.total == 0
        emptyDirectory.isHidden = hideList || !directory.visible.isEmpty
        needsLayout = true
    }

    @objc private func switchPage() {
        guard !closing, !focusing, captions.isHidden else { return }
        setCaptionMode(false)
        fullInfo.title = inNotes ? "返回目录":summaryLine
        fullInfo.glyph = inNotes ? "playlist":"book-open"
        fullInfo.setAccessibilityLabel(inNotes ? "返回目录":"查看专辑简介")
        fullInfo.setAccessibilityHelp(inNotes ? "返回目录":"查看完整书名、演职人员和简介")
        if inNotes {
            Glass.reveal(notes,from:18)
        } else {
            Glass.reveal(scroll,from:-16)
            Glass.reveal(directory.tools,from:-10)
            scroll.markSelection()
        }
    }
    private func showDirectory() {
        guard inNotes else { return }
        pages.selectedSegment = 0
        switchPage()
    }

    @objc private func readAlong() {
        guard follows, controller.active else { return }
        setCaptionMode(true)
        captions.start(current)
    }
    func clearCaptions() {
        if focusing { leaveFocus(editor: false) }
        else { captions.end(); setCaptionMode(false) }
    }
    func shortcut(_ action: String) {
        if action == "focus" { toggleFocus(); return }
        if action == "back" { cancelOperation(nil); return }
        if focusing && action == "locate" { room.follow(); return }
        if focusing && action == "find" { leaveFocus(editor: room.showsText || returnToEditor) }
        if !captions.isHidden {
            if action == "find" { captions.find(); return }
            if action == "locate" { clearCaptions() }
        }
        switch action {
        case "find": showDirectory(); window?.makeFirstResponder(directory.search); directory.search.selectText(nil)
        case "play" where play.isEnabled: toggle()
        case "time" where directory.jump.isEnabled: jumpTime()
        case "locate" where directory.locate.isEnabled: showDirectory(); directory.locateCurrent()
        case "marks" where !marks.isHidden: bookmarks()
        case "volume": level.open()
        case "speed" where speed.isEnabled: speed.open()
        case "skip" where !skip.isHidden && skip.isEnabled: skip.open()
        case "sound" where effects.isEnabled: chooseSound()
        case "timer" where timer.isEnabled && follows: timer.open()
        case "repeat" where segment.isEnabled: segment.performClick(nil)
        default: NSSound.beep()
        }
    }

    func showMessage(_ text: String) { status.stringValue = text }
    @objc private func likeCurrent() { controller.likeCurrent() }
    @objc private func openQueue() { controller.tools("order.current") }
    @objc private func chooseSound() { controller.sound.open(from: effects) }
    @objc private func showInfo() {
        guard !closing, !focusing, captions.isHidden else { return }
        window?.makeFirstResponder(self)
        pages.selectedSegment = inNotes ? 0:1
        switchPage()
    }

    @objc private func cycleTime() {
        controller.advanceClock(twoModes:slider.span.label == "本集" || !(1...3).contains(state))
        controller.rememberDisplay(0, controller.timeMode)
        update(state, current)
    }

    private func renderTime(chapter row: Int) {
        let span = slider.span
        if let previewPosition {
            let index = album.chapterIndex(at:span.absolute(previewPosition))
            let label = span.label.isEmpty ? (index.map { "第 \($0+1) 章  ·  " } ?? "") : span.label + "  ·  "
            elapsed.title = label + "定位到 " + span.previewTime(span.absolute(previewPosition)-span.start)
            return
        }
        let chapter = album.chapters.indices.contains(row) ? album.chapters[row] : nil
        let end = chapter?.end ?? album.duration
        if controller.timeMode == 2 {
            let rate = Int64(controller.selectionRate.percent > 0 ? controller.selectionRate.percent : controller.speed)
            func remaining(_ stop: Int64) -> String {
                timestamp((max(0,stop-current) * 100 + rate - 1) / max(1,rate))
            }
            elapsed.title = span.label == "本集" ? "本集预计剩余 " + remaining(span.end) :
                "预计剩余  ·  本章 \(remaining(end))  /  全书 \(remaining(album.duration))"
        } else {
            let length = span.duration
            let at = min(max(0,current-span.start),length)
            let fraction = length > 0 ? 100 * Double(at) / Double(length) : 0
            let percent = fraction > 0 && fraction < 0.01 ? "<0.01%" : String(format: "%.2f%%", fraction)
            elapsed.title = (span.label.isEmpty ? "" : span.label + "  ") + "\(timestamp(at)) / \(timestamp(length))  ·  \(percent)"
        }
        elapsed.setAccessibilityValue(elapsed.title)
    }

    func reflectSkip(_ rule: AudSkip) { skip.reflect(rule) }

    func stepRate(_ delta: Int) { if !closing { speed.nudge(delta) } }

    func refreshSound() {
        if !closing { controller.renderTools(effects) }
    }

    func refreshRate() {
        guard !closing else { return }
        speed.refresh()
        renderTime(chapter: selected)
    }

    @objc private func moreTools() { controller.tools("album.tools") }
    @objc private func bookmarks() { controller.tools("marks") }
    @objc private func markNow() { if follows && controller.active { controller.addInstant() } }
    @objc private func showMini() { controller.showMini() }

    func acknowledgeSkip(_ direction: Int64, moved: Int64) {
        slider.acknowledgeSkip(direction, moved: moved)
    }

    func report(_ value: AudStatus) {
        guard follows, !closing else { return }
        speed.refresh()
        update(value.state, value.position)
        if verify { checkPlayback(value) }
    }

    func failed(_ error: Error) {
        if verify { exit(EXIT_FAILURE) }
        if (error as? ShelfError)?.signedOut == true { leave(error); return }
        update(0, current)
        if download.local { changeDownload(0) }
        status.stringValue = (error as? ShelfError)?.message ?? "播放失败，请重试"
    }

    private func command(_ action: Int32, at: Int64 = 0) {
        guard !closing, canPlay else { return }
        let opening = action == -1 || (action == -2 && !(1...3).contains(state))
        if opening { follows = true }
        controller.command(action, at: at, start: opening ? album : nil, probe: verify)
    }

    @objc private func toggle() {
        switch state {
        case 1, 2: command(1)
        case 3: command(2)
        case 4: command(-2, at: 0)
        default: command(-1, at: -1)
        }
    }

    private func go(_ ms: Int64) {
        let dest = min(max(0, ms), max(0, album.duration - 1))
        command((1...3).contains(state) ? 3 : -1, at: dest)
    }

    @objc private func toPrevious() { command(4) }
    @objc private func toNext() { command(5) }
    @objc private func earlier() { controller.skipSeconds(-1) }
    @objc private func later() { controller.skipSeconds(1) }
    @objc private func stopPlaying() { command(0) }
    @objc private func chapter() {
        let row = chapters.selectedRow
        guard directory.visible.indices.contains(row) else { return }
        directory.choose()
        command(-2, at: album.chapters[directory.visible[row]].offset)
    }
    @objc private func chapterActions() {
        let row = chapters.selectedRow
        guard directory.visible.indices.contains(row) else { return }
        controller.detailTools("chapter.tools",album.key,album.chapters[directory.visible[row]].offset)
    }
    @objc private func openSharedTime() { if album.sharedTarget >= 0 { go(album.sharedTarget) } }
    @objc private func jumpTime() {
        guard !closing, canPlay, album.duration > 0 else { return }
        if focusing {
            room.settleBrowse()
            let at = room.destination
            showLocator(from:room.jump,index:album.chapterIndex(at:at),local:room.browsedLine != nil)
            return
        }
        if !captions.isHidden { clearCaptions() }
        showDirectory()
        layoutSubtreeIfNeeded()
        let row = chapters.selectedRow
        let chapter = directory.visible.indices.contains(row) ? directory.visible[row] : album.chapterIndex(at:current)
        showLocator(from:directory.jump,index:chapter,local:false)
    }

    private func showLocator(from anchor:NSButton,index:Int?,local:Bool) {
        guard canPlay, album.duration > 0, !closing, !anchor.isHiddenOrHasHiddenAncestor else { return }
        locator?.dismiss()
        let inRoom = focusing
        let sheet = ChapterLocator(album,index:index,at:inRoom ? room.destination:current,local:local)
        locator = sheet
        sheet.open(from:anchor) { [weak self,weak sheet] at, inChapter in
            guard let self, let sheet, locator === sheet, canPlay, !closing, window != nil,
                  inRoom == focusing, captions.isHidden, at >= 0, at < album.duration else { return }
            if inRoom { room.follow() }
            else if inChapter { directory.choose() }
            else {
                directory.locateCurrent()
                selected = -1
            }
            go(at)
        }
    }

    func revealAlbum(fromWindow frame: NSRect) {
        travel.move(from:convert(frame,from:nil),to:artwork,in:self,entering:false,reveal:backdrop)
    }
    func exitCoverFrame() -> NSRect? {
        guard !focusing, captions.isHidden, artwork.image != nil,
              let frame = travel.origin(artwork,in:self) else { return nil }
        return convert(frame,to:nil)
    }

    func cancelTasks() {
        supplement?.cancel()
        locator?.dismiss()
        locator = nil
        travel.stop()
        discardColour()
        (window as? ReaderWindow)?.immersive = false
        slider.clearPreview()
        controller.sound.dismiss()
        captions.end()
        room.end()
        skip.reset()
        timer.dismiss()
        speed.dismiss()
        level.dismiss()
        segment.dismiss()
        syncButton.reset()
        licenceRefresh?.cancel()
        transfer?.cancel()
    }

    @objc private func closePanel() {
        guard !closing else { return }
        closing = true
        // The owner reads the presented cover before canceling the transition.
        leave(nil)
    }

    func checkPlayer() {
        guard verify, album.chapters.count == 2, album.summary.hasPrefix("森林 & 海岸\n"),
              album.summary.hasSuffix("朝灯塔走去。"),
              album.artwork != nil, artwork.image != nil, play.isEnabled else { exit(EXIT_FAILURE) }
    }

    func checkDownload() {
        guard !offline, download.allowed, !save.isHidden, download.state == 0 else { exit(EXIT_FAILURE) }
        testingDownload = true
        save.performClick(nil)
    }

    private func checkPlayback(_ value: AudStatus) {
        switch testStep {
        case 0 where state == 2 && value.audible > 0:
            testStep = 1
            Task {
                do { try await controller.schedule(1, value: 1) } catch { exit(79) }
            }
        case 1 where state == 3:
            guard controller.sleep.mode == 3 else { exit(79) }
            testFrames = value.audible
            testStep = -1
            Task {
                await skip.checkRule()
                await timer.checkTimer()
                if offline {
                    guard let window else { exit(98) }
                    do {
                        try await controller.setNight(true)
                        guard window.appearance?.name == .darkAqua else { exit(96) }
                        await withCheckedContinuation { done in snapshot(window, "nightplayer") { done.resume() } }
                        let row = chapters.selectedRow == 0 ? 1:0
                        if let cell = chapters.view(atColumn:0,row:row,makeIfNecessary:false) as? ChapterRowCell {
                            let at = cell.convert(NSPoint(x:cell.bounds.width*0.68,y:cell.bounds.height*0.28),to:nil)
                            if let hover = NSEvent.mouseEvent(with:.mouseMoved,location:at,modifierFlags:[],
                                timestamp:ProcessInfo.processInfo.systemUptime,windowNumber:window.windowNumber,
                                context:nil,eventNumber:0,clickCount:0,pressure:0) {
                                cell.mouseEntered(with:hover)
                                scroll.mouseMoved(with:hover)
                                await withCheckedContinuation { done in snapshot(window,"chapterhover") { done.resume() } }
                                cell.mouseExited(with:hover)
                                scroll.mouseExited(with:hover)
                            }
                        }
                        let visible = directory.visible
                        showInfo()
                        guard inNotes, !notes.isHidden else { exit(118) }
                        await withCheckedContinuation { done in snapshot(window,"synopsis") { done.resume() } }
                        cancelOperation(nil)
                        guard !inNotes, directory.visible == visible, controller.status.audible == testFrames else { exit(118) }
                        layoutSubtreeIfNeeded()
                        showLocator(from:directory.jump,index:1,local:true)
                        guard let locator else { exit(138) }
                        await locator.checkPreview()
                        guard controller.status.audible == testFrames else { exit(138) }
                        try await controller.setNight(false)
                        guard window.appearance == nil else { exit(96) }
                        try await LibraryPanel(shelf).previewNotebook(window, key: album.key, position: value.position)
                    } catch { exit(98) }
                    readAlong()
                    await captions.preview()
                    toggleFocus()
                    guard focusing, room.showsText, controller.status.state == 3 else { exit(112) }
                    await withCheckedContinuation { done in snapshot(window,"focus") { done.resume() } }
                    let beforeDrag = controller.status.position
                    await room.checkCueDrag()
                    guard controller.status.position == beforeDrag, controller.status.audible == testFrames else { exit(140) }
                    room.browse(2)
                    try? await Task.sleep(nanoseconds:420_000_000)
                    room.browse(1)
                    await withCheckedContinuation { done in snapshot(window,"focusroll") { done.resume() } }
                    await room.checkPull()
                    await withCheckedContinuation { done in snapshot(window,"focusbrowse") { done.resume() } }
                    guard room.browsedLine == 5, controller.status.audible == testFrames else { exit(117) }
                    jumpTime()
                    guard let roomLocator = self.locator else { exit(138) }
                    await roomLocator.checkRoomPreview()
                    guard focusing, room.browsedLine == 5, controller.status.audible == testFrames else { exit(138) }
                    let normal = ReadingStyle.current
                    let frame = window.frame
                    var large = normal
                    large.percent = 150
                    _ = ReadingStyle.apply(large)
                    window.setContentSize(NSSize(width:744,height:544))
                    applyDisplay()
                    room.browse(1)
                    await withCheckedContinuation { done in snapshot(window,"focuscompact") { done.resume() } }
                    guard room.browsedLine == 6, controller.status.audible == testFrames else { exit(141) }
                    _ = ReadingStyle.apply(normal)
                    window.setFrame(frame,display:true)
                    applyDisplay()
                    room.follow()
                    guard room.browsedLine == nil else { exit(117) }
                    room.switchSource()
                    guard !room.showsText, controller.status.audible == testFrames else { exit(113) }
                    await withCheckedContinuation { done in snapshot(window,"focuschapters") { done.resume() } }
                    room.switchSource()
                    cancelOperation(nil)
                    guard !focusing, !captions.isHidden, controller.status.state == 3 else { exit(113) }
                    clearCaptions()
                    // Reverse a live detail-to-room flight, this time with
                    // the visible artwork at both ends of the transition.
                    toggleFocus()
                    await withCheckedContinuation { done in snapshot(window,"focusenter") { done.resume() } }
                    cancelOperation(nil)
                    await withCheckedContinuation { done in snapshot(window,"focusreturn") { done.resume() } }
                    guard !focusing, !backdrop.isHidden, controller.status.audible == testFrames else { exit(139) }
                    slider.showPreview(12_000)
                    await withCheckedContinuation { done in snapshot(window,"seek") { done.resume() } }
                    guard controller.status.state == 3, controller.status.audible == testFrames else { exit(117) }
                    await slider.previewDrag(to: 12_000)
                    for _ in 0..<100 where controller.status.position != 12_000 {
                        try? await Task.sleep(nanoseconds: 20_000_000)
                    }
                    guard controller.status.position == 12_000, controller.status.state == 3,
                          controller.status.audible == testFrames else { exit(128) }
                    guard controller.pins.count == 3, controller.pins.last == 13_600,
                          instant.nearby()?.items.count == 5 else { exit(136) }
                    controller.timeMode = 1
                    update(3,12_000)
                    await slider.previewChapter()
                    for _ in 0..<100 where controller.status.position != 12_054 {
                        try? await Task.sleep(nanoseconds:20_000_000)
                    }
                    guard controller.status.position == 12_054, controller.status.state == 3,
                          controller.status.audible == testFrames else { exit(135) }
                    controller.timeMode = 0
                    update(3,12_054)
                    earlier()
                    for _ in 0..<100 where controller.status.position != 0 {
                        try? await Task.sleep(nanoseconds: 20_000_000)
                    }
                    guard controller.status.position == 0, controller.status.state == 3,
                          controller.status.audible == testFrames else { exit(129) }
                    transportLight.target(rewind, event: nil)
                    await withCheckedContinuation { done in snapshot(window,"rewind") { done.resume() } }
                    transportLight.exit(rewind)
                    slider.clearPreview()
                    await speed.previewNudge()
                    guard controller.status.state == 3, controller.status.audible == testFrames else { exit(133) }
                    await speed.preview()
                    await level.preview()
                    await segment.preview()
                }
                testStep = 2
                chapters.selectRowIndexes(IndexSet(integer: 1), byExtendingSelection: false)
                chapter()
            }
        case 2 where current >= 8000 && state == 3:
            guard current == 9000, value.audible == testFrames else { exit(84) }
            testStep = 3
            toggle()
        case 3 where state == 2 && current >= 9000 && value.audible > testFrames:
            testStep = 4
            snapshot(window, "player") { [weak self] in
                guard let self else { return }
                guard offline, let window else { closePanel(); return }
                let frame = window.frame
                window.setContentSize(NSSize(width: 744, height: 544))
                snapshot(window, "compact") { [weak self] in
                    window.setFrame(frame, display: true)
                    guard let self else { return }
                    self.toggleFocus()
                    Task { [weak self] in
                        try? await Task.sleep(nanoseconds:400_000_000)
                        guard let self, focusing else { exit(144) }
                        // Advance only the inactivity deadline, never the audio clock.
                        lastInput -= 7
                        refreshRoom()
                        await withCheckedContinuation { done in snapshot(window,"focuscalm") { done.resume() } }
                        wakeRoom()
                        guard !resting else { exit(144) }
                        closePanel()
                    }
                }
            }
        default: break
        }
    }
}
