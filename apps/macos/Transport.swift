import AppKit

/// One playback owner for the shelf, full player and floating player. Changing
/// views never issues a new play request or creates another progress branch.
@MainActor
final class PlaybackController {
    let shelf: Shelf
    lazy var sound = SoundPicker(self)
    var listeningChanged: () -> Void = {}
    var listening = Shelf.ToolState() {
        didSet { if listening != oldValue { listeningChanged() } }
    }
    var display: (AudStatus) -> Void = { _ in }
    var failure: (Error) -> Void = { _ in }
    var showMini: () -> Void = {}
    var jumped: (Int64, Int64) -> Void = { _,_ in }
    var rateChanged: () -> Void = {}
    var skipChanged: (UInt64, AudSkip) -> Void = { _,_ in }
    var offline = false
    var showFull: () -> Void = {}
    var tools: (String) -> Void = { _ in }
    var detailTools: (String, String, Int64) -> Void = { _,_,_ in }
    var changed: (Bool) -> Void = { _ in }
    private var task: Task<Void, Never>?
    private let mediaKeys = MediaKeys()
    private var activity: NSObjectProtocol?
    private(set) var album: Album?
    private(set) var jacketRevision: UInt64 = 0
    private(set) var status = AudStatus()
    private(set) var levels: UInt64 = 0
    func audibleLevels(_ state: Int32) -> UInt64 {
        state == 2 && volume.muted == 0 && volume.percent > 0 && volume.disconnected == 0 ? levels : 0
    }
    private(set) var pins: [Int64] = []
    private(set) var volume = AudVolume(percent: 100, muted: 0, disconnected: 0)
    private(set) var segment = AudRepeat()
    private(set) var queue = AudQueue()
    private(set) var queueHasMore = false
    private(set) var jump: UInt32 = 15
    private(set) var heart = AudHeart(token: 0, state: -2)
    private var savingHeart: UInt64?
    private var marking: Task<Void,Never>?
    private var chapterSelection: Task<Void,Never>?
    private var lastMark: (key: String, until: TimeInterval, text: String)?
    var markNotice: String? {
        guard let mark = lastMark, album?.key == mark.key, mark.until > ProcessInfo.processInfo.systemUptime else { return nil }
        return mark.text
    }
    func addInstant() {
        guard active, let key = album?.key, !key.isEmpty, marking == nil else { return }
        let at = status.position
        marking = Task { [weak self, shelf] in
            let text: String
            do {
                let saved = try await shelf.panel("instant.add", key: key, arg: at)
                text = saved.note
            } catch {
                guard !Task.isCancelled else { return }
                if (error as? ShelfError)?.signedOut == true {
                    self?.marking = nil
                    self?.likeError(error)
                    return
                }
                text = (error as? ShelfError)?.message ?? "书签保存失败，请稍后重试"
            }
            guard !Task.isCancelled, let self else { return }
            marking = nil
            guard album?.key == key else { return }
            lastMark = (key, ProcessInfo.processInfo.systemUptime + 2.7, text)
            display(status)
        }
    }
    var likeError: (Error) -> Void = { _ in }
    private(set) var mediaPublic = false
    private(set) var sleep = AudSleep()
    private(set) var session = UUID()
    private var displayWrite = [Int32:UUID]()
    var playerThemeChanged: () -> Void = {}
    var timerOptions = AudTimerOptions(minutes: 30, chapters: 4, night: 0) {
        didSet { if oldValue.night != timerOptions.night { playerThemeChanged() } }
    }
    func setNight(_ enabled: Bool) async throws {
        let request = session
        let options = try await shelf.setNight(enabled)
        try Task.checkCancellation()
        guard session == request else { throw CancellationError() }
        timerOptions = options
    }
    var timeMode = 0
    func advanceClock(twoModes: Bool) {
        timeMode = twoModes ? (timeMode == 2 ? 0 : 2) : (timeMode + 1) % 3
    }
    private(set) var substituted = false
    private(set) var delivery = AudDelivery()
    var sourceName: String {
        switch delivery.route {
        case 1: return "原音直放"
        case 2: return "重封装"
        case 3: return "HLS 转码"
        case 4: return "本机下载"
        case 5: return "已转 HLS"
        default: return ""
        }
    }
    private(set) var transportRate = AudRate()
    private(set) var selectionRate = AudRate()
    var speed: UInt32 { transportRate.percent > 0 ? transportRate.percent : 100 }
    private(set) var artwork: NSImage?
    var active: Bool { (1...3).contains(status.state) }

    init(_ shelf: Shelf) { self.shelf = shelf }

    func reset(keepPreferences: Bool = false) {
        sound.dismiss()
        session = UUID()
        displayWrite.removeAll()
        listening = Shelf.ToolState()
        mediaKeys.clear()
        mediaPublic = false
        volume = AudVolume(percent: 100, muted: 0, disconnected: 0)
        segment = AudRepeat()
        queue = AudQueue()
        queueHasMore = false
        jump = 15
        heart = AudHeart(token: 0, state: -2)
        savingHeart = nil
        chapterSelection?.cancel()
        chapterSelection = nil
        marking?.cancel()
        marking = nil
        lastMark = nil
        task?.cancel()
        task = nil
        album = nil
        pins = []
        artwork = nil
        status = AudStatus()
        levels = 0
        sleep = AudSleep()
        if !keepPreferences { timerOptions = AudTimerOptions(minutes: 30, chapters: 4, night: 0) }
        transportRate = AudRate()
        selectionRate = AudRate()
        substituted = false
        delivery = AudDelivery()
        setActivity(false)
    }

    func rememberDisplay(_ kind: Int32, _ value: Int) {
        if kind == 1 { ReadingStyle.current.caption = UInt32(value) }
        if kind == 0 { ReadingStyle.current.clock = UInt32(value) }
        // Coalesce repeat taps on the same preference before hopping
        // to the serial reader. Ignore old receipts after a profile change.
        let ticket = UUID()
        displayWrite[kind] = ticket
        Task { [weak self, shelf] in
            guard let self, displayWrite[kind] == ticket else { return }
            defer {
                if displayWrite[kind] == ticket { displayWrite[kind] = nil }
            }
            do { try await shelf.rememberDisplay(kind, UInt32(value)) }
            catch {
                guard displayWrite[kind] == ticket else { return }
                if kind >= 3, let key = album?.key, (error as? ShelfError)?.signedOut != true {
                    lastMark = (key, ProcessInfo.processInfo.systemUptime + 3, "小窗偏好未保存")
                    display(status)
                } else { likeError(error) }
            }
        }
    }

    private func setActivity(_ playing: Bool) {
        if playing && activity == nil {
            activity = ProcessInfo.processInfo.beginActivity(options: .userInitiated,
                                                              reason: "Audnext 音频播放")
        } else if !playing, let token = activity {
            ProcessInfo.processInfo.endActivity(token)
            activity = nil
        }
    }

    func isPlayingBook(_ id: String) -> Bool {
        active && album?.key.hasPrefix(id + "/") == true
    }

    func followShelf(_ item: Album, current: AudStatus) {
        // The actor has already opened the source. Attach the existing poll
        // loop and media keys without a second play request.
        command(-1, start: item, current: current)
    }
    func command(_ action: Int32, at: Int64 = 0, start: Album? = nil, probe: Bool = false,
                 current: AudStatus? = nil, skipDirection: Int64 = 0) {
        if let start {
            substituted = false
            delivery = AudDelivery()
            album = start
            jacketRevision = 0
            pins = []
            artwork = start.artwork.flatMap { NSImage(data: $0) }
            levels = 0
            status = current ?? AudStatus(state: 1, position: max(at, 0), duration: start.duration, audible: 0)
            display(status)
        } else if !active && action != -3 { return }
        let original = (album?.token, status.position)
        task?.cancel()
        task = Task { [weak self, shelf] in
            do {
                try Task.checkCancellation()
                var acknowledge = skipDirection != 0
                var newAlbum: Album?
                if action == -3 { newAlbum = try await shelf.nextAlbum(false) }
                else if action == -2 { try await shelf.chapter(at, probe: probe) }
                else if action == -1 {
                    if current == nil { try await shelf.play(at, probe: probe) }
                }
                else {
                    do { try await shelf.control(action, at) }
                    catch {
                        guard !Task.isCancelled, (action == 4 || action == 5),
                              let running = try? await shelf.playback(), (1...3).contains(running.state)
                        else { throw error }
                        self?.likeError(error)
                    }
                }
                while !Task.isCancelled {
                    var snapshot = try await shelf.playbackSnapshot()
                    if let next = try await shelf.nextAlbum(true) {
                        try Task.checkCancellation()
                        newAlbum = next
                        snapshot = try await shelf.playbackSnapshot()
                    }
                    var jacket: Album?
                    if newAlbum == nil, (1...3).contains(snapshot.status.state),
                       snapshot.jacket != 0, snapshot.jacket != self?.jacketRevision {
                        jacket = try await shelf.nextAlbum(false)
                    }
                    let controls = await shelf.playerControls()
                    try Task.checkCancellation()
                    guard let self else { return }
                    let value = snapshot.status
                    status = value
                    levels = snapshot.levels
                    pins = controls.pins
                    listening = controls.listening
                    sleep = controls.timer
                    mediaPublic = controls.mediaPublic
                    heart = controls.heart
                    volume = controls.volume
                    segment = controls.segment
                    queue = controls.queue
                    queueHasMore = controls.queueHasMore
                    jump = controls.jump
                    substituted = controls.substituted
                    delivery = controls.delivery
                    transportRate = controls.transportRate
                    selectionRate = controls.selectionRate
                    if let current = newAlbum {
                        album = current
                        jacketRevision = 0
                        artwork = current.artwork.flatMap { NSImage(data: $0) }
                        newAlbum = nil
                        changed(action == -3 && current.current)
                    } else if let jacket, jacket.key == album?.key {
                        // Preserve the selection and all transport command tokens.
                        album?.artwork = jacket.artwork
                        album?.backdrop = jacket.backdrop
                        album?.tint = jacket.tint
                        artwork = jacket.artwork.flatMap { NSImage(data: $0) }
                        jacketRevision = snapshot.jacket
                    }
                    setActivity(value.state == 1 || value.state == 2)
                    mediaKeys.update(self)
                    display(value)
                    if !active { break }
                    if acknowledge {
                        acknowledge = false
                        if original.0 == album?.token {
                            jumped(skipDirection, max(0, (value.position-original.1)*skipDirection))
                        }
                    }
                    try await Task.sleep(nanoseconds: 200_000_000)
                }
            } catch {
                guard let self, !Task.isCancelled else { return }
                setActivity(false)
                mediaKeys.clear()
                status = AudStatus()
                levels = 0
                failure(error)
            }
        }
    }

    func setVolume(_ value: UInt32, muted: Bool) async throws {
        let request = session
        try Task.checkCancellation()
        let next = try await shelf.changeVolume(value, muted: muted)
        try Task.checkCancellation()
        guard request == session else { throw CancellationError() }
        volume = next
    }
    func repeatAudio(_ start: Int64, _ end: Int64, _ count: UInt32) async throws {
        segment = try await shelf.repeatAudio(start, end, count)
    }
    func readPreferences() async {
        let request = session
        let controls = await shelf.playerControls()
        guard session == request, !Task.isCancelled else { return }
        listening = controls.listening
        volume = controls.volume
        jump = controls.jump
        selectionRate = controls.selectionRate
        transportRate = controls.transportRate
    }
    func renderTools(_ effects: DeskButton, skip: DeskButton? = nil) {
        let name = listening.effect.isEmpty ? "原声" : listening.effect
        let sound = "音效 · " + name + (listening.fast ? " · 快节奏" : "")
        if effects.toolTip != sound {
            effects.selected = !listening.effect.isEmpty || listening.fast
            effects.toolTip = sound
            effects.setAccessibilityLabel("音效")
            effects.setAccessibilityValue(sound)
        }
        guard let skip else { return }
        let enabled = listening.intro != 0 || listening.outro != 0
        let rule = enabled ? "片头 \(listening.intro) 秒 · 片尾 \(listening.outro) 秒" : "片头片尾 · 未设置"
        let tip = "正在收听 · " + rule
        if skip.toolTip != tip {
            skip.selected = enabled
            skip.toolTip = tip
            skip.setAccessibilityLabel("正在收听的专辑的片头片尾")
            skip.setAccessibilityValue(rule)
        }
    }
    func renderSkips(_ earlier: NSButton, _ later: NSButton) {
        for (button, symbol, action) in [(earlier,"gobackward","快退"),(later,"goforward","快进")] {
            let label = "\(action) \(jump) 秒"
            guard button.toolTip != label else { continue }
            button.imagePosition = .imageOnly
            button.image = NSImage(systemSymbolName: "\(symbol).\(jump)", accessibilityDescription: label)
                ?? NSImage(systemSymbolName: symbol, accessibilityDescription: label)
            button.toolTip = label
            button.setAccessibilityLabel(label)
        }
    }

    func likeCurrent(_ desired: Bool? = nil) {
        let token = heart.token
        guard token != 0, savingHeart != token, active else { return }
        savingHeart = token
        let save = desired ?? (heart.state != 1)
        Task {
            defer { if savingHeart == token { savingHeart = nil } }
            do {
                let result = try await shelf.like(token, save: save)
                guard active, result.token == token, token == heart.token else { return }
                heart = result
                mediaKeys.update(self)
                display(status)
            } catch { if token == heart.token { likeError(error) } }
        }
    }
    func renderHeart(_ button: NSButton) {
        button.isHidden = !active || heart.token == 0
        let name = heart.state == 1 ? "取消音频收藏" : "收藏当前音频"
        if let b = button as? DeskButton {
            b.glyph = heart.state == 1 ? "heart-fill" : "heart"
            b.iconInk = heart.state == 1 ? .systemRed : nil
        } else {
            button.image = NSImage(systemSymbolName: heart.state == 1 ? "heart.fill" : "heart", accessibilityDescription: name)
            button.imagePosition = .imageOnly
            button.contentTintColor = heart.state == 1 ? .systemRed : nil
        }
        button.toolTip = name
        button.setAccessibilityLabel(name)
    }
    func applyRate(_ value: UInt32, mode: Int32, transport: Bool, token: UInt64) async throws {
        let state = try await shelf.changeRate(transport: transport, token: token, percent: value, mode: mode)
        try Task.checkCancellation()
        guard (transport ? transportRate : selectionRate).token == token else { return }
        selectionRate = state.selectionRate
        transportRate = state.transportRate
        rateChanged()
        if active { mediaKeys.update(self); display(status) }
    }

    func schedule(_ mode: Int32, value: UInt32 = 0, finish: Bool = false, fade: UInt32 = 0) async throws {
        let request = session
        let result = try await shelf.setSleep(mode, value: value, finish: finish, fade: fade)
        try Task.checkCancellation()
        guard session == request else { throw CancellationError() }
        (sleep, timerOptions) = result
    }

    func pause() { if status.state == 1 || status.state == 2 { command(1) } }
    func resume() { if status.state == 3 { command(2) } }
    func toggle() { if status.state == 3 { resume() } else { pause() } }
    var transportStart: Int64 {
        queue.track != 0 && segment.upper > segment.lower ? segment.lower : 0
    }
    var transportEnd: Int64 {
        queue.track != 0 && segment.upper > segment.lower ? segment.upper : max(1,status.duration)
    }
    var transportPosition: Int64 {
        min(max(transportStart,status.position),transportEnd - 1)
    }

    func skipSeconds(_ direction: Int64) {
        guard active, transportEnd > transportStart else { return }
        let at = status.position + Int64(jump) * 1000 * direction
        command(3, at: min(max(at, transportStart), transportEnd - 1), skipDirection: direction)
    }
    func choosePlayingChapter(_ book: Album, _ index: UInt32) {
        guard album?.token == book.token, active, queue.total == 0 else { return }
        chapterSelection?.cancel()
        chapterSelection = Task { [weak self, shelf] in
            do {
                guard self?.album?.token == book.token else { return }
                try await shelf.seekPlayingChapter(book.key, index)
            } catch {
                guard !Task.isCancelled, self?.album?.token == book.token else { return }
                self?.likeError(error)
            }
        }
    }
    func seek(_ value: Int64) {
        command(3, at: min(max(0, value), max(0, status.duration - 1)))
    }
}

@MainActor
final class TransportView: NSView, GlassSource {
    static let height: CGFloat = 106
    private let lens = GlassLens()
    private let transportLens = GlassLens()
    private let accessoryLens = GlassLens()
    private var accessoryFrame = NSRect.zero
    private let transportLight = TransportLight()
    private var colourJob: Task<Void,Never>?
    private var field: GlassScene?
    private var fieldStyle: UInt32?
    private var fieldKey: String?

    // The playing book can differ from the open album. Both transport
    // windows retain their own immutable patch, scoped to that book.
    var glassPlane: GlassPlane? {
        guard Glass.clear else { discardField(); return nil }
        let day: UInt32 = Glass.dark(self) ? 1:0
        let style: UInt32 = (compact ? 5 : 3) + day
        if let album = player.album, let png = album.artwork, player.active,
           fieldKey != album.key || fieldStyle != style {
            discardField()
            fieldKey = album.key
            fieldStyle = style
            if let tide = Glass.scene(day) {
                let key = album.key
                colourJob = Task { [weak self] in
                    let result = await Task.detached(priority:.userInitiated) { () -> (GlassScene?,GlassScene?) in
                        guard let jacket = GlassScene(album:png) else { return (nil,nil) }
                        return (jacket,tide.coloured(by:jacket,style:style))
                    }.value
                    guard !Task.isCancelled, let self, fieldKey == key, fieldStyle == style,
                          Glass.clear, player.active, player.album?.key == key else { return }
                    colourJob = nil
                    cover.jacket = result.0
                    field = result.1
                    needsDisplay = true
                    for v in subviews { v.needsDisplay = true }
                }
            }
        }
        if let field, fieldKey == player.album?.key {
            if compact { return GlassPlane(scene:field,frame:bounds) }
            if let root = window?.contentView {
                return GlassPlane(scene:field,frame:root.convert(root.bounds,to:self))
            }
        }
        return compact ? Glass.wallpaper(self) : nil
    }

    private func discardField() {
        guard fieldKey != nil else { return }
        colourJob?.cancel()
        colourJob = nil
        field = nil
        fieldKey = nil
        fieldStyle = nil
        cover.jacket = nil
        lens.clear()
        transportLens.clear()
        accessoryLens.clear()
    }
    private let player: PlaybackController
    private let compact: Bool
    private(set) var singleLine = false
    private var miniLoaded = false
    private var miniLights = true
    var pinned: Bool { pin.selected }
    private lazy var fold = MiniFoldButton(target: self, action: #selector(toggleLine))
    private let cover = CoverArt()
    private lazy var backlight = CoverBacklight(cover)
    private lazy var rim = MiniRim()
    var coverView: CoverArt { cover }
    private let name = DeskButton(title: "", target: nil, action: nil, kind: .heading)
    private let chapter = NSTextField(labelWithString: "")
    private let bars = OutputBars()
    private let clock = DeskButton(title: "", target: nil, action: nil, kind: .caption)
    private let position = Timeline()
    private var preview: Int64?
    private var lastKey: String?
    private var timeText = ""
    private static let clockTip = "点按切换全书、本章和预计剩余时间。本章模式只在章内拖动，条纹表示自动跳过的部分。"
    private lazy var speed = RateButton(player, transport: true)
    private lazy var skip = DeskButton(title: "片头片尾", target: self, action: #selector(editSkip), kind: .soft, height: 30)
    private lazy var effects = DeskButton(title: "音效", target: self, action: #selector(editSound), kind: .soft, height: 30)
    private var ruleTask: Task<Void,Never>?
    private var ruleEditor: SkipButton?
    private var ruleToken: UInt64 = 0
    private lazy var play = button("pause-fill", "暂停", #selector(toggle))
    private lazy var love = button("heart", "收藏当前音频", #selector(toggleHeart))
    private lazy var pin = button("pin-fill", "取消置顶", #selector(togglePin))
    private lazy var settings = MiniToolButton(target:self,action:#selector(openSettings))
    private lazy var timer = SleepButton(player, iconOnly: true)
    private lazy var level = VolumeButton(player)
    private lazy var previous = button("skip-back-fill", "上一章", #selector(previousChapter))
    private lazy var next = button("skip-forward-fill", "下一章", #selector(nextChapter))
    private lazy var earlier = button(nil, "快退", #selector(rewind))
    private lazy var later = button(nil, "快进", #selector(advance))
    private lazy var stop = button("stop-fill", "停止播放", #selector(stopPlaying))
    private lazy var instant = BookmarkButton(title:"",target:self,action:#selector(markNow),kind:.round,glyph:"bookmark",height:35)
    private lazy var full = button("expand", "展开播放器", #selector(expand))
    private lazy var mini = button("picture-in-picture", "迷你播放器", #selector(openMini))
    private lazy var directory = button("playlist", "正在收听的目录 (⌘L)", #selector(openChapters))
    private lazy var chapterPopup = NowChapters(player)
    private lazy var quickTools: MiniTools = {
        let tray = MiniTools(player)
        tray.select = { [weak self] action in self?.shortcut(action) }
        return tray
    }()
    override var isFlipped: Bool { true }

    init(_ player: PlaybackController, compact: Bool) {
        self.player = player
        self.compact = compact
        super.init(frame: .zero)
        wantsLayer = true
        layer?.masksToBounds = true
        cover.corner = 8
        cover.wantsLayer = true
        cover.addGestureRecognizer(NSClickGestureRecognizer(target: self, action: #selector(expand)))
        name.font = .systemFont(ofSize: compact ? 18 : 15, weight: .semibold)
        name.target = self
        name.action = #selector(expand)
        name.leading = true
        chapter.font = .systemFont(ofSize: compact ? 13 : 12)
        chapter.lineBreakMode = .byTruncatingTail
        chapter.textColor = Palette.secondary
        clock.font = .monospacedDigitSystemFont(ofSize: compact ? 12 : 11.5, weight: .medium)
        clock.leading = true
        clock.target = self
        clock.action = #selector(switchTime)
        clock.toolTip = Self.clockTip
        position.preview = { [weak self] target in
            guard let self else { return }
            preview = target
            updateMiniLight()
            if let target, let book = self.player.album {
                position.showHint(book,value:target)
            }
            displayTime()
        }
        position.onSeek = { [weak self] target in self?.seek(target) }
        instant.bind(player)
        instant.iconSize = 18
        play.kind = .main
        play.keyEquivalent = compact ? " " : ""
        play.iconSize = 21
        for button in [previous,earlier] { button.pressDirection = -1 }
        for button in [next,later] { button.pressDirection = 1 }
        earlier.iconSize = 20
        later.iconSize = 20
        stop.iconSize = 15
        previous.iconSize = 19
        next.iconSize = 19
        pin.selected = true
        pin.isHidden = !compact
        mini.isHidden = compact
        fold.isHidden = !compact
        directory.isHidden = true
        if compact {
            addSubview(rim)
            addSubview(backlight)
            timer.showsCountdown = true
            timer.font = .monospacedDigitSystemFont(ofSize: 11.5, weight: .semibold)
            timer.gap = 4
            timer.inset = 4
            timer.iconSize = 16
            timer.kind = .soft
            timer.opticalRole = .accessory
            speed.opticalRole = .accessory
            for key in [skip, effects] { key.opticalRole = .accessory }
        }
        skip.toolTip = "设置正在收听的专辑的片头片尾"
        effects.toolTip = "音效与快节奏"
        for item in [skip, effects] {
            item.radius = 15
            item.inset = 7
            item.setAccessibilityLabel(item.toolTip)
        }
        for v: NSView in [cover, name, chapter, bars, clock, position, previous, earlier, play, later, next,
                          stop, instant, speed, timer, level, love, mini, pin, full, directory, skip, effects] {
            if compact { v.wantsLayer = true }
            addSubview(v)
        }
        if compact { addSubview(fold); addSubview(settings) }
        transportLight.install(on: self, keys: [previous,earlier,play,later,next])
    }
    required init?(coder: NSCoder) { return nil }

    override func layout() {
        super.layout()
        let w = bounds.width
        defer {
            if compact {
                backlight.frame = cover.frame.insetBy(dx: -15, dy: -11)
                rim.frame = bounds
                updateMiniLight()
            }
        }
        if singleLine {
            layoutLine(width: w)
            return
        }
        let pad: CGFloat = compact ? 19 : w < 860 ? 20 : 28
        let size: CGFloat = compact ? 46 : w < 860 ? 44 : 48
        let gap: CGFloat = compact ? 42 : w < 860 ? 39 : 48
        let y: CGFloat = compact ? bounds.height - 37 : 58
        let side: CGFloat = compact ? 32 : w >= 860 ? 35 : 31
        let split = !compact && w < 985
        let right: [DeskButton] = compact ? [full, fold, pin, settings, directory, instant, love] : [directory, mini, instant, love]
        var edge = w-pad-(compact ? 3 : 0)
        func place(_ button: DeskButton, _ x: CGFloat, _ center: CGFloat, _ width: CGFloat) {
            button.frame = NSRect(x: round(x-width/2), y: round(center-width/2), width: width, height: width)
        }
        for item in right where !item.isHidden {
            edge -= side
            place(item, edge+side/2, compact ? 33 : split ? y-16 : y, side)
        }
        if compact {
            accessoryFrame = NSRect(x: edge-6, y: 12, width: w-pad+3-edge+6, height: 42)
        }
        let trailing = compact || split ? w-pad : edge-8
        let line = compact ? 76 : split ? y+17 : y
        effects.frame = NSRect(x: trailing-48, y: line-15, width: 48, height: 30)
        skip.frame = NSRect(x: trailing-130, y: line-15, width: 74, height: 30)
        if !compact {
            edge = min(edge, skip.frame.minX)-5
            for item in [timer,level,stop] as [DeskButton] {
                edge -= side
                place(item,edge+side/2,y,side)
            }
            edge -= 62
            speed.frame = NSRect(x: edge, y: y-15, width: 58, height: 30)
        }
        let center = compact ? round(w/2) : min(round(w/2), edge - 2*gap - 35)
        for (index, control) in [previous, earlier, play, later, next].enumerated() {
            place(control, center+CGFloat(index-2)*gap, y, control === play ? size : 36)
        }
        transportLight.frame = previous.frame.union(next.frame).insetBy(dx: -8, dy: compact ? -9 : -11)
        if compact {
            cover.frame = NSRect(x: pad+2, y: 16, width: 64, height: 80)
            speed.frame = NSRect(x: pad+2, y: y-16, width: 64, height: 32)
            place(stop, pad+90, y, side)
            timer.frame = NSRect(x: w-pad-85, y: y-16, width: 84, height: 32)
            place(level, w-pad-103, y, side)
            position.frame = NSRect(x: pad-3, y: 99, width: w-pad*2+6, height: 22)
        } else {
            cover.frame = NSRect(x: pad, y: y-33, width: 53, height: 66)
            full.isHidden = true
            let x: CGFloat = Glass.enabled ? 23 : 5
            position.frame = NSRect(x: x, y: Glass.enabled ? 7 : 0, width: w-2*x, height: 19)
        }
        let start = cover.frame.maxX + (compact ? 15 : 13)
        let end = compact ? skip.frame.minX-10 : center-2*gap-27
        let lines = max(80, end-start)
        name.frame = NSRect(x: start, y: cover.frame.minY, width: compact ? max(64, edge-start-8) : lines, height: 23)
        let advance: CGFloat = bars.isHidden || lines < 119 ? 0 : OutputBars.width + 6
        bars.frame = advance == 0 ? .zero : NSRect(x:start,y:round(cover.frame.midY-7),width:OutputBars.width,height:17)
        chapter.frame = NSRect(x:start-2+advance,y:cover.frame.midY-7,width:lines+2-advance,height:18)
        clock.frame = NSRect(x: start, y: cover.frame.maxY-18, width: lines, height: 18)
    }
    private func layoutLine(width w: CGFloat) {
        let y: CGFloat = 43
        var edge = w-22
        for key in [fold, pin, settings, directory, instant] as [DeskButton] where !key.isHidden {
            edge -= 30
            key.frame = NSRect(x: edge, y: y-16, width: 30, height: 32)
        }
        accessoryFrame = NSRect(x: edge-6, y: y-21, width: w-19-edge+6, height: 42)
        let middle = edge-83
        earlier.frame = NSRect(x: middle-60, y: y-18, width: 36, height: 36)
        later.frame = NSRect(x: middle+24, y: y-18, width: 36, height: 36)
        play.frame = NSRect(x: middle-23, y: y-23, width: 46, height: 46)
        transportLight.frame = controlFrame
        cover.frame = NSRect(x: 19, y: 13, width: 48, height: 60)
        let start: CGFloat = 77
        let length = max(60, controlFrame.minX-start-8)
        name.frame = NSRect(x: start, y: 13, width: length, height: 20)
        let advance: CGFloat = bars.isHidden || length < 132 ? 0 : OutputBars.width + 6
        bars.frame = advance == 0 ? .zero : NSRect(x: start,y: 35,width: OutputBars.width,height: 17)
        chapter.frame = NSRect(x: start-2+advance, y: 35, width: length+2-advance, height: 18)
        clock.frame = NSRect(x: start, y: 55, width: length, height: 18)
        position.frame = NSRect(x: 16, y: bounds.height-34, width: w-32, height: 22)
    }

    private var controlFrame: NSRect {
        let group = singleLine ? earlier.frame.union(later.frame) : previous.frame.union(next.frame)
        return group.insetBy(dx: -8, dy: compact ? -9 : -11)
    }

    override func draw(_ dirtyRect: NSRect) {
        if !Glass.clear { discardField() }
        if Glass.enabled {
            if Glass.solid { Palette.canvas.setFill(); bounds.fill() }
            if compact { glassPlane?.draw() }
            if lens.draw(self, rect: bounds.insetBy(dx: compact ? 0 : 4, dy: 0),
                         as: compact ? .miniature : .player, radius: compact ? 26 : 27, inset: compact ? 6 : 7) {
                if compact, field == nil, let tint = player.album?.tint {
                    let color = Palette.color(Int(tint))
                    let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 6, dy: 6), xRadius: 23, yRadius: 23)
                    NSGradient(colors: [color.withAlphaComponent(0.20),color.withAlphaComponent(0)])?.draw(in: path, angle: -24)
                }
                if compact && Glass.clear {
                    accessoryLens.draw(self, rect: accessoryFrame, as: .accessory, radius: 21, inset: 2)
                }
                let group = controlFrame
                transportLens.draw(self, rect: group, as: .transport, radius: group.height/2, inset: 3)
                return
            }
        }
        Palette.paper.setFill()
        bounds.fill()
        if compact, let tint = player.album?.tint {
            let color = Palette.color(Int(tint))
            NSGradient(colors: [color.withAlphaComponent(0.16), color.withAlphaComponent(0.025)])?.draw(in: bounds, angle: -24)
        } else {
            Palette.rule.setFill()
            NSRect(x: 0, y: 0, width: bounds.width, height: 1).fill()
        }
    }

    private func button(_ symbol: String?, _ title: String, _ action: Selector) -> DeskButton {
        let b = DeskButton(title: "", target: self, action: action, kind: .round, glyph: symbol, height: 35)
        b.toolTip = title
        b.iconSize = 18
        b.setAccessibilityLabel(title)
        return b
    }
    private func updateMiniLight() {
        guard compact else { return }
        let value = miniLights ? player.audibleLevels(player.status.state) : 0
        backlight.respond(value)
        let offset = preview ?? Int64(position.doubleValue)
        rim.follow(CGFloat(offset) / CGFloat(position.span.duration), levels: value, preview: preview != nil)
    }

    private func displayTime() {
        let label = position.span.label
        let text = preview.map { target in
            let prefix = singleLine ? (label.isEmpty ? "定位 " : label + " ") :
                (label.isEmpty ? "" : label + " · ") + "定位到 "
            return prefix + position.span.previewTime(position.span.absolute(target)-position.span.start)
        } ?? timeText
        if clock.title != text {
            clock.title = text
            clock.setAccessibilityValue(text)
        }
    }

    @objc private func toggleHeart() { player.likeCurrent() }

    func render() {
        if singleLine { quickTools.refresh() }
        player.renderTools(effects, skip: skip)
        player.renderSkips(earlier,later)
        if ruleToken != 0 && (ruleToken != player.transportRate.token || !player.active) { dismissSkip() }
        skip.isEnabled = player.active && player.transportRate.token != 0
        let hidden = love.isHidden
        if singleLine { love.isHidden = true } else { player.renderHeart(love) }
        if hidden != love.isHidden { needsLayout = true }
        guard let album = player.album else { return }
        let s = player.status
        bars.present(player,state:compact && !miniLights ? 0:s.state)
        instant.reflect(player.active)
        let label = s.state == 3 ? "已暂停" : (s.state == 1 ? "缓冲中" : "")
        let pos = player.transportPosition
        let span = position.update(album,at:pos,player:player,active:player.active)
        let row = album.chapterIndex(at: pos)
        let current = row.map { album.chapters[$0] }
        do {
            let hide = player.queue.total == 0 && album.chapters.isEmpty
            if directory.isHidden != hide { directory.isHidden = hide; needsLayout = true }
            let tip = player.queue.total > 0 ? "播放队列 (⌘L)" : "正在收听的目录 (⌘L)"
            if directory.toolTip != tip { directory.toolTip = tip; directory.setAccessibilityLabel(tip) }
            chapterPopup.refresh(row ?? -1)
        }
        let track = current?.name ?? ""
        let episode = player.queue.track != 0
        previous.toolTip = episode ? "队列上一项" : "上一章"
        next.toolTip = episode ? "队列下一项" : "下一章"
        previous.setAccessibilityLabel(previous.toolTip)
        next.setAccessibilityLabel(next.toolTip)
        next.isEnabled = episode ? (player.queueHasMore || player.queue.number < player.queue.total) :
            (row ?? -1) + 1 < album.chapters.count
        if lastKey != album.key || cover.image !== player.artwork {
            discardField()
            cover.layer?.removeAnimation(forKey:"audnext.unfold")
            if lastKey != nil, player.artwork != nil, Glass.moves, window?.isVisible == true,
               !isHiddenOrHasHiddenAncestor {
                let reveal = CABasicAnimation(keyPath:"transform.scale")
                reveal.fromValue = 0.92
                reveal.toValue = 1
                reveal.duration = 0.24
                reveal.timingFunction = CAMediaTimingFunction(name:.easeOut)
                cover.layer?.add(reveal,forKey:"audnext.unfold")
            }
            name.title = album.title
            cover.setAccessibilityLabel("打开《\(album.title)》")
            cover.image = player.artwork
            lastKey = album.key
            needsDisplay = true
        }
        updateMiniLight()
        timer.refresh()
        level.refresh()
        let timerText = compact && !singleLine ? "" : sleepLabel(player.sleep, track: player.queue.track != 0)
        let order = player.queue.total > 0 ? "队列 \(player.queue.number)/\(player.queue.total)" + (player.queueHasMore ? "+" : "") : ""
        let device = player.volume.disconnected != 0 ? "设备已断开" : ""
        let output = player.substituted ? "已转本机" : ""
        let mute = singleLine && (player.volume.muted != 0 || player.volume.percent == 0) ? "已静音" : ""
        let loop = repeatLabel(player.segment)
        let state = [device, output, timerText, loop, order, label, mute, track.isEmpty ? "正在播放" : track]
            .filter { !$0.isEmpty }.joined(separator: "  ·  ")
        let notice = player.markNotice ?? ""
        let caption: String
        if singleLine {
            // The queue and source still appear in the tooltip. Leave space
            // for the chapter beside the most urgent status on the line.
            let status = [device, notice, label, mute, output, timerText, loop].first { !$0.isEmpty } ?? ""
            caption = status.isEmpty ? (track.isEmpty ? "正在播放" : track) :
                (track.isEmpty || !device.isEmpty || !notice.isEmpty ? status : status + " · " + track)
        } else {
            caption = device.isEmpty && !notice.isEmpty ? notice : state
        }
        if chapter.stringValue != caption { chapter.stringValue = caption }
        let prefix = span.label.isEmpty ? "" : span.label + " "
        let clockPair = prefix + timestamp(pos-span.start) + " / " + timestamp(span.duration)
        if player.timeMode == 2 {
            timeText = prefix + (singleLine ? "剩余 " : "预计剩余 ") + timestamp((span.end-pos)*100 / Int64(max(50,player.speed)))
        } else if singleLine {
            timeText = MiniPlayer.time(pos-span.start, total: span.duration, label: span.label)
        } else {
            timeText = clockPair
        }
        let help = singleLine ? clockPair + "\n" + Self.clockTip : Self.clockTip
        if clock.toolTip != help { clock.toolTip = help }
        displayTime()
        let action = s.state == 3 ? "继续播放" : "暂停"
        play.showPlayback(s.state)
        if play.toolTip != action {
            play.toolTip = action
            play.setAccessibilityLabel(action)
        }
        speed.refresh()
    }

    @objc func editSound() {
        guard player.active else { return }
        player.sound.open(from: singleLine ? settings:effects)
    }

    func previewTimer() async { await timer.previewMini() }
    func previewSound() async { await player.sound.preview(from:singleLine ? settings:effects) }
    func previewMiniTools() async { await quickTools.preview(from:settings) }

    @objc private func editSkip() {
        dismissSkip()
        guard player.active, let album = player.album, player.transportRate.token != 0 else { return }
        let token = player.transportRate.token
        ruleToken = token
        ruleTask = Task { [weak self, player] in
            let info = await player.shelf.currentRule(.playing(token))
            guard let self, !Task.isCancelled, player.active, token == player.transportRate.token,
                  player.album?.key == album.key, window?.isVisible == true, !isHiddenOrHasHiddenAncestor else { return }
            guard let info else {
                player.likeError(ShelfError(message: "播放内容已变化，请重新打开片头片尾设置"))
                return
            }
            let editor = SkipButton(player.shelf, album: album, offline: player.offline, playing: (token,info))
            editor.sample = { [weak player] in player?.skipSample(for: album) }
            editor.saved = { [weak player] rule in player?.skipChanged(token,rule) }
            ruleEditor = editor
            editor.presentFrom(singleLine ? settings:skip)
        }
    }
    func previewSkip() async {
        editSkip()
        await ruleTask?.value
        guard let ruleEditor else { exit(124) }
        await ruleEditor.previewPlayingRule()
    }

    func dismissSkip() {
        ruleTask?.cancel()
        ruleTask = nil
        ruleEditor?.reset()
        ruleEditor = nil
        ruleToken = 0
    }

    func acknowledgeSkip(_ direction: Int64, moved: Int64) {
        position.acknowledgeSkip(direction, moved: moved)
    }

    func configureMini(_ options: UInt32, initial: Bool = false) {
        guard compact, !initial || !miniLoaded else { return }
        miniLoaded = true
        miniLights = options & AUD_MINI_LIGHT != 0
        configurePin(options & AUD_MINI_PIN != 0)
        setLine(options & AUD_MINI_LINE != 0)
    }

    private func setLine(_ value: Bool) {
        guard singleLine != value else { return }
        singleLine = value
        fold.reflect(singleLine)
        settings.attach(singleLine ? level:nil)
        speed.foldedAnchor = singleLine ? settings:nil
        level.foldedAnchor = singleLine ? settings:nil
        level.refresh()
        timer.foldedAnchor = singleLine ? settings:nil
        for key in [full, skip, effects, previous, next, speed, stop, timer, level] as [DeskButton] {
            key.isHidden = singleLine
        }
        name.font = .systemFont(ofSize: singleLine ? 15 : 18, weight: .semibold)
        chapter.font = .systemFont(ofSize: singleLine ? 12 : 13)
        clock.font = .monospacedDigitSystemFont(ofSize: singleLine ? 11 : 12, weight: .medium)
        needsLayout = true
        needsDisplay = true
    }

    @objc func toggleLine() {
        guard compact, player.active, let window, window.isVisible, !window.isMiniaturized else { return }
        player.sound.dismiss()
        dismissTools()
        _ = position.cancelFine()
        position.clearPreview()
        transportLight.clear()
        setLine(!singleLine)
        player.rememberDisplay(3,singleLine ? 1:0)
        MiniPlayer.resize(window, singleLine: singleLine)
        render()
        needsLayout = true
        layoutSubtreeIfNeeded()
        needsDisplay = true
        let dy: CGFloat = singleLine ? 8 : -10
        MiniPlayer.reveal(cover, offset: dy, delay: 0, scale: singleLine ? 1.09 : 0.90)
        for (index, item) in ([name,chapter,clock] as [NSView]).enumerated() {
            MiniPlayer.reveal(item, offset: dy, delay: Double(index)*0.022)
        }
        for key in [earlier, play, later] {
            MiniPlayer.reveal(key, offset: -dy, delay: 0.015, scale: 0.91)
        }
        if !singleLine {
            for key in [skip, effects, speed, stop, timer, level, previous, next] as [DeskButton] {
                MiniPlayer.reveal(key, offset: 6, delay: 0.04, scale: 0.94)
            }
        }
    }
    func volumePopup() {
        if singleLine { quickTools.dismiss() }
        level.open()
    }
    func stepRate(_ delta: Int) { if player.active { speed.nudge(delta) } }

    func shortcut(_ action: String) {
        guard player.active, !isHiddenOrHasHiddenAncestor else { return }
        if singleLine { quickTools.dismiss() }
        switch action {
        case "settings": player.tools("tools")
        case "volume": level.open()
        case "speed": speed.open()
        case "skip": editSkip()
        case "sound": editSound()
        case "timer": timer.open()
        default: break
        }
    }
    @objc func toggle() { player.toggle() }
    @objc private func rewind() { player.skipSeconds(-1) }
    @objc private func advance() { player.skipSeconds(1) }
    @objc private func stopPlaying() { player.command(0) }
    @objc private func markNow() { player.addInstant() }
    @objc private func previousChapter() { player.command(4) }
    @objc private func nextChapter() { player.command(5) }
    @objc private func switchTime() {
        player.advanceClock(twoModes:position.span.label == "本集")
        player.rememberDisplay(0,player.timeMode)
        render()
    }
    private func seek(_ offset: Int64) {
        guard player.active else { return }
        let at = position.span.absolute(offset)
        player.seek(min(at,player.transportEnd - 1))
    }
    @objc func openChapters() {
        guard !isHiddenOrHasHiddenAncestor, player.active else { return }
        if player.queue.total > 0 { player.tools("order.current") }
        else { chapterPopup.show(from: directory) }
    }
    func previewChapters() async { await chapterPopup.preview(from: directory, name: compact ? "minidirectory" : "directory") }
    func dismissTools() {
        if compact { quickTools.dismiss() }
        chapterPopup.dismiss()
        speed.dismiss()
        timer.dismiss()
        level.dismiss()
        dismissSkip()
    }
    override func viewDidHide() {
        super.viewDidHide()
        discardField()
        dismissSkip()
        chapterPopup.dismiss()
    }
    override func viewDidUnhide() {
        super.viewDidUnhide()
        needsDisplay = true
    }
    @objc private func openSettings() {
        if singleLine { quickTools.show(from:settings) }
        else { player.tools("tools") }
    }
    @objc private func openMini() { chapterPopup.dismiss(); player.showMini() }
    @objc private func expand() { player.showFull() }
    @objc func togglePin() {
        guard let window else { return }
        let on = window.level != .floating
        configurePin(on)
        player.rememberDisplay(4,on ? 1:0)
    }
    private func configurePin(_ on: Bool) {
        window?.level = on ? .floating : .normal
        let label = on ? "取消置顶" : "窗口置顶"
        pin.glyph = on ? "pin-fill" : "pin"
        pin.selected = on
        pin.toolTip = label
        pin.setAccessibilityLabel(label)
    }
    func clear() {
        bars.present(player,state:0)
        if compact {
            rim.reset()
            quickTools.dismiss()
            miniLoaded = false
        }
        discardField()
        dismissSkip()
        chapterPopup.dismiss()
        speed.dismiss()
        timer.dismiss()
        level.dismiss()
        instant.reflect(false)
        position.resetMedia()
        preview = nil
        timeText = ""
        position.clearPreview()
        lastKey = nil
        name.title = ""
        name.toolTip = nil
        cover.setAccessibilityLabel(nil)
        cover.image = nil
        chapter.stringValue = ""
        chapter.toolTip = nil
        clock.title = ""
        clock.setAccessibilityValue("")
    }
}
