import AppKit

/// One playback owner for the shelf, full player and floating player. Changing
/// views never issues a new play request or creates another progress branch.
@MainActor
final class PlaybackController {
    let shelf: Shelf
    var display: (AudStatus) -> Void = { _ in }
    var failure: (Error) -> Void = { _ in }
    var showMini: () -> Void = {}
    var rateChanged: () -> Void = {}
    var showFull: () -> Void = {}
    var tools: (String) -> Void = { _ in }
    var detailTools: (String, String, Int64) -> Void = { _,_,_ in }
    var changed: (Bool) -> Void = { _ in }
    private var task: Task<Void, Never>?
    private let mediaKeys = MediaKeys()
    private var activity: NSObjectProtocol?
    private(set) var album: Album?
    private(set) var status = AudStatus()
    private(set) var volume = AudVolume(percent: 100, muted: 0, disconnected: 0)
    private(set) var segment = AudRepeat()
    private(set) var queue = AudQueue()
    private(set) var jump: UInt32 = 15
    private(set) var heart = AudHeart(token: 0, state: -2)
    private var savingHeart: UInt64?
    private var marking: Task<Void,Never>?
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
    private var session = UUID()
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
        session = UUID()
        mediaKeys.clear()
        mediaPublic = false
        volume = AudVolume(percent: 100, muted: 0, disconnected: 0)
        segment = AudRepeat()
        queue = AudQueue()
        jump = 15
        heart = AudHeart(token: 0, state: -2)
        savingHeart = nil
        marking?.cancel()
        marking = nil
        lastMark = nil
        task?.cancel()
        task = nil
        album = nil
        artwork = nil
        status = AudStatus()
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
        Task { [weak self, shelf] in
            do { try await shelf.rememberDisplay(kind, UInt32(value)) }
            catch { self?.likeError(error) }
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
                 current: AudStatus? = nil) {
        if let start {
            substituted = false
            delivery = AudDelivery()
            album = start
            artwork = start.artwork.flatMap { NSImage(data: $0) }
            status = current ?? AudStatus(state: 1, position: max(at, 0), duration: start.duration, audible: 0)
            display(status)
        } else if !active && action != -3 { return }
        task?.cancel()
        task = Task { [weak self, shelf] in
            do {
                try Task.checkCancellation()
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
                    var value = try await shelf.playback()
                    if let next = try await shelf.nextAlbum(true) {
                        try Task.checkCancellation()
                        newAlbum = next
                        value = try await shelf.playback()
                    }
                    let controls = await shelf.playerControls()
                    try Task.checkCancellation()
                    guard let self else { return }
                    status = value
                    sleep = controls.timer
                    mediaPublic = controls.mediaPublic
                    heart = controls.heart
                    volume = controls.volume
                    segment = controls.segment
                    queue = controls.queue
                    jump = controls.jump
                    substituted = controls.substituted
                    delivery = controls.delivery
                    transportRate = controls.transportRate
                    selectionRate = controls.selectionRate
                    if let current = newAlbum {
                        album = current
                        artwork = current.artwork.flatMap { NSImage(data: $0) }
                        newAlbum = nil
                        changed(action == -3 && current.current)
                    }
                    setActivity(value.state == 1 || value.state == 2)
                    mediaKeys.update(self)
                    display(value)
                    if !active { break }
                    try await Task.sleep(nanoseconds: 200_000_000)
                }
            } catch {
                guard let self, !Task.isCancelled else { return }
                setActivity(false)
                mediaKeys.clear()
                status = AudStatus()
                failure(error)
            }
        }
    }

    func setVolume(_ value: UInt32, muted: Bool) async throws {
        volume = try await shelf.changeVolume(value, muted: muted)
    }
    func repeatAudio(_ start: Int64, _ end: Int64, _ count: UInt32) async throws {
        segment = try await shelf.repeatAudio(start, end, count)
    }
    func readPreferences() async {
        let controls = await shelf.playerControls()
        volume = controls.volume
        jump = controls.jump
        selectionRate = controls.selectionRate
        transportRate = controls.transportRate
    }
    func renderSkips(_ earlier: NSButton, _ later: NSButton) {
        for (button, symbol, action) in [(earlier,"gobackward","快退"),(later,"goforward","快进")] {
            let label = "\(action) \(jump) 秒"
            guard button.toolTip != label else { continue }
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
        button.image = NSImage(systemSymbolName: heart.state == 1 ? "heart.fill" : "heart", accessibilityDescription: name)
        button.imagePosition = .imageOnly
        button.contentTintColor = heart.state == 1 ? .systemRed : nil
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

    func stepRate(_ delta: Int, transport: Bool) {
        let current = transport ? transportRate : selectionRate
        guard current.token != 0, !transport || active else { return }
        let target = UInt32(min(300, max(50, Int(current.percent) + delta)))
        Task {
            do { try await applyRate(target, mode: current.independent, transport: transport, token: current.token) }
            catch { likeError(error) }
        }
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
        var at = status.position + Int64(jump) * 1000 * direction
        if queue.track != 0, segment.upper > segment.lower {
            at = min(max(at, segment.lower), segment.upper - 1)
        }
        seek(at)
    }
    func seek(_ value: Int64) {
        command(3, at: min(max(0, value), max(0, status.duration - 1)))
    }
}

@MainActor
final class TransportView: NSView {
    private let player: PlaybackController
    private let compact: Bool
    private let cover = NSImageView()
    private let name = NSButton(title: "", target: nil, action: nil)
    private let chapter = NSTextField(labelWithString: "")
    private let clock = NSButton(title: "", target: nil, action: nil)
    private let position = NSSlider()
    private lazy var speed = RateButton(player, transport: true)
    private lazy var play = button("pause.fill", "暂停", #selector(toggle))
    private lazy var love = button("heart", "收藏当前音频", #selector(toggleHeart))
    private lazy var pin = button("pin.fill", "取消置顶", #selector(togglePin))
    private lazy var timer = SleepButton(player, iconOnly: true)
    private lazy var level = VolumeButton(player)
    private lazy var previous = button("backward.end.fill", "上一章", #selector(previousChapter))
    private lazy var next = button("forward.end.fill", "下一章", #selector(nextChapter))
    private lazy var earlier = button("gobackward.15", "快退 15 秒", #selector(rewind))
    private lazy var later = button("goforward.15", "快进 15 秒", #selector(advance))

    init(_ player: PlaybackController, compact: Bool) {
        self.player = player
        self.compact = compact
        super.init(frame: .zero)
        wantsLayer = true
        layer?.masksToBounds = true
        cover.imageScaling = .scaleProportionallyUpOrDown
        cover.wantsLayer = true
        cover.layer?.cornerRadius = 7
        cover.layer?.masksToBounds = true
        name.isBordered = false
        name.font = .systemFont(ofSize: compact ? 17 : 15, weight: .semibold)
        name.alignment = .left
        name.target = self
        name.action = #selector(expand)
        name.cell?.lineBreakMode = .byTruncatingTail
        name.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        name.setContentHuggingPriority(.init(10), for: .horizontal)
        chapter.font = .systemFont(ofSize: 12)
        chapter.lineBreakMode = .byTruncatingTail
        chapter.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        chapter.textColor = .secondaryLabelColor
        clock.font = .monospacedDigitSystemFont(ofSize: 11, weight: .medium)
        clock.contentTintColor = .secondaryLabelColor
        clock.alignment = .left
        clock.isBordered = false
        clock.target = self
        clock.action = #selector(switchTime)
        clock.toolTip = "切换全书、本章和预计剩余时间"
        position.minValue = 0
        position.isContinuous = false
        position.controlSize = .small
        position.setContentHuggingPriority(.init(10), for: .horizontal)
        position.target = self
        position.action = #selector(seek)
        position.setAccessibilityLabel("收听位置")
        speed.widthAnchor.constraint(equalToConstant: 76).isActive = true
        let stop = button("stop.fill", "停止播放", #selector(stopPlaying))
        let instant = button("bookmark.fill", "在播放处加书签 (⌘⌥B)", #selector(markNow))
        let full = button("arrow.up.left.and.arrow.down.right", "展开播放器", #selector(expand))
        let mini = button("pip.enter", "迷你播放器", #selector(openMini))
        for button in [previous, earlier, later, next, stop, full, mini, pin, level, love, instant] {
            button.widthAnchor.constraint(equalToConstant: compact ? 35 : 34).isActive = true
        }
        play.bezelColor = .controlAccentColor
        play.keyEquivalent = compact ? " " : ""
        play.widthAnchor.constraint(equalToConstant: 54).isActive = true
        timer.widthAnchor.constraint(equalToConstant: compact ? 40 : 36).isActive = true
        let buttons: [NSView] = [previous, earlier, play, later, next, stop, speed, timer, level, instant, love]
        let controls = NSStackView(views: compact ? buttons : buttons + [mini, full])
        controls.spacing = compact ? 4 : 5
        controls.setHuggingPriority(.required, for: .horizontal)
        let tools = NSStackView(views: compact ? [pin, full] : [])
        tools.spacing = 5
        tools.setHuggingPriority(.required, for: .horizontal)
        let views: [NSView] = [cover, name, chapter, clock, position, controls] + (compact ? [tools] : [])
        for v in views {
            v.translatesAutoresizingMaskIntoConstraints = false
            addSubview(v)
        }
        let end = compact ? tools.leadingAnchor : controls.leadingAnchor
        NSLayoutConstraint.activate([
            cover.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 18),
            cover.topAnchor.constraint(equalTo: topAnchor, constant: 13),
            cover.heightAnchor.constraint(equalToConstant: compact ? 70 : 64),
            cover.widthAnchor.constraint(equalToConstant: compact ? 56 : 51),
            name.leadingAnchor.constraint(equalTo: cover.trailingAnchor, constant: 14),
            name.trailingAnchor.constraint(equalTo: end, constant: -12),
            name.topAnchor.constraint(equalTo: cover.topAnchor, constant: 1),
            chapter.leadingAnchor.constraint(equalTo: name.leadingAnchor),
            chapter.trailingAnchor.constraint(equalTo: name.trailingAnchor),
            chapter.topAnchor.constraint(equalTo: name.bottomAnchor, constant: 2),
            clock.leadingAnchor.constraint(equalTo: name.leadingAnchor),
            clock.topAnchor.constraint(equalTo: chapter.bottomAnchor, constant: 4)
        ])
        if compact {
            NSLayoutConstraint.activate([
                tools.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -16),
                tools.topAnchor.constraint(equalTo: cover.topAnchor),
                position.leadingAnchor.constraint(equalTo: cover.leadingAnchor),
                position.trailingAnchor.constraint(equalTo: tools.trailingAnchor),
                position.topAnchor.constraint(equalTo: cover.bottomAnchor, constant: 10),
                controls.centerXAnchor.constraint(equalTo: centerXAnchor),
                controls.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -12)
            ])
        } else {
            NSLayoutConstraint.activate([
                controls.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -18),
                controls.centerYAnchor.constraint(equalTo: cover.topAnchor, constant: 19),
                position.leadingAnchor.constraint(equalTo: clock.trailingAnchor, constant: 12),
                position.trailingAnchor.constraint(equalTo: controls.trailingAnchor),
                position.centerYAnchor.constraint(equalTo: clock.centerYAnchor)
            ])
        }
    }

    required init?(coder: NSCoder) { return nil }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.controlBackgroundColor.setFill()
        bounds.fill()
        if !compact {
            NSColor.separatorColor.setFill()
            NSRect(x: 0, y: bounds.height - 1, width: bounds.width, height: 1).fill()
        }
    }

    private func button(_ symbol: String, _ title: String, _ action: Selector) -> NSButton {
        let b = NSButton(title: title, target: self, action: action)
        if let icon = NSImage(systemSymbolName: symbol, accessibilityDescription: title) {
            b.image = icon
            b.imagePosition = .imageOnly
        }
        b.toolTip = title
        b.setAccessibilityLabel(title)
        b.controlSize = compact ? .large : .regular
        return b
    }

    @objc private func toggleHeart() { player.likeCurrent() }

    func render() {
        player.renderSkips(earlier,later)
        player.renderHeart(love)
        guard let album = player.album else { return }
        let s = player.status
        let label = s.state == 3 ? "已暂停" : (s.state == 1 ? "缓冲中" : "正在播放")
        let start = player.transportStart
        let end = player.transportEnd
        let pos = player.transportPosition
        let row = album.chapters.lastIndex(where: { $0.offset <= pos })
        let current = row.map { album.chapters[$0] }
        let track = current?.name ?? ""
        let episode = player.queue.track != 0
        previous.toolTip = episode ? "队列上一项" : "上一章"
        next.toolTip = episode ? "队列下一项" : "下一章"
        previous.setAccessibilityLabel(previous.toolTip)
        next.setAccessibilityLabel(next.toolTip)
        next.isEnabled = episode ? player.queue.number < player.queue.total :
            (row ?? -1) + 1 < album.chapters.count
        name.title = album.title
        name.toolTip = "打开《\(album.title)》"
        cover.image = player.artwork ?? NSImage(systemSymbolName: "book.closed", accessibilityDescription: nil)
        timer.refresh()
        level.refresh()
        let timerText = sleepLabel(player.sleep, track: player.queue.track != 0)
        let order = player.queue.total > 0 ? "队列 \(player.queue.number)/\(player.queue.total)" : ""
        let device = player.volume.disconnected != 0 ? "设备已断开" : ""
        chapter.stringValue = [device, player.substituted ? "已转本机" : "", timerText, repeatLabel(player.segment), order, label, track].filter { !$0.isEmpty }.joined(separator: "  ·  ")
        if let note = player.markNotice { chapter.stringValue = note }
        chapter.toolTip = chapter.stringValue + (player.sourceName.isEmpty ? "" : "  ·  " + player.sourceName)
        if player.timeMode == 2 {
            clock.title = "预计剩余 " + timestamp((end-pos) * 100 / Int64(max(50, player.speed)))
        } else if player.timeMode == 1, let current {
            let from = max(start,current.offset), until = min(end,current.end)
            clock.title = "本章 \(timestamp(pos-from)) / \(timestamp(until-from))"
        } else {
            clock.title = (episode ? "本集 " : "") + "\(timestamp(pos-start)) / \(timestamp(end-start))"
        }
        clock.setAccessibilityValue(clock.title)
        position.maxValue = Double(max(1,end-start))
        if window?.firstResponder !== position || NSEvent.pressedMouseButtons == 0 {
            position.doubleValue = Double(pos-start)
        }
        let action = s.state == 3 ? "继续播放" : "暂停"
        play.image = NSImage(systemSymbolName: s.state == 3 ? "play.fill" : "pause.fill", accessibilityDescription: action)
        play.toolTip = action
        play.setAccessibilityLabel(action)
        speed.refresh()
    }

    func volumePopup() { level.open() }
    @objc func toggle() { player.toggle() }
    @objc private func rewind() { player.skipSeconds(-1) }
    @objc private func advance() { player.skipSeconds(1) }
    @objc private func stopPlaying() { player.command(0) }
    @objc private func markNow() { player.addInstant() }
    @objc private func previousChapter() { player.command(4) }
    @objc private func nextChapter() { player.command(5) }
    @objc private func switchTime() {
        player.timeMode = (player.timeMode + 1) % 3
        player.rememberDisplay(0,player.timeMode)
        render()
    }
    @objc private func seek() {
        guard player.active else { return }
        let at = player.transportStart + Int64(position.doubleValue)
        player.seek(min(at,player.transportEnd - 1))
    }
    @objc private func openMini() { player.showMini() }
    @objc private func expand() { player.showFull() }
    @objc func togglePin() {
        guard let window else { return }
        let on = window.level != .floating
        window.level = on ? .floating : .normal
        let label = on ? "取消置顶" : "窗口置顶"
        pin.image = NSImage(systemSymbolName: on ? "pin.fill" : "pin", accessibilityDescription: label)
        pin.toolTip = label
        pin.setAccessibilityLabel(label)
    }
    func clear() {
        speed.dismiss()
        timer.dismiss()
        level.dismiss()
        name.title = ""
        name.toolTip = nil
        cover.image = nil
        chapter.stringValue = ""
        clock.title = ""
    }
}
