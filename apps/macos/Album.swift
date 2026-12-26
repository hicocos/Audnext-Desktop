import AppKit

func timestamp(_ ms: Int64) -> String {
    let seconds = max(0, ms) / 1000
    return String(format: "%02lld:%02lld:%02lld", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

private final class AlbumBackdrop: NSView {
    var rgb: UInt32 = 0x228d93
    override func draw(_ dirtyRect: NSRect) {
        let shade = NSColor(srgbRed: CGFloat((rgb >> 16) & 255) / 255,
            green: CGFloat((rgb >> 8) & 255) / 255, blue: CGFloat(rgb & 255) / 255, alpha: 1)
        let card = NSBezierPath(roundedRect: bounds, xRadius: 14, yRadius: 14)
        NSGradient(colors: [shade.withAlphaComponent(0.21),shade.withAlphaComponent(0.04)])?.draw(in: card, angle: -24)
    }
}

@MainActor
final class AlbumPanel: NSView, NSTableViewDataSource, NSTableViewDelegate {
    private let shelf: Shelf
    private let album: Album
    private let verify: Bool
    private let offline: Bool
    private var transfer: Task<Void, Never>?
    private var download: DownloadSnapshot
    private var testingDownload = false
    private var capturedTransfer = false
    private var changingDownload = false
    private let leave: (Error?) -> Void
    private let controller: PlaybackController
    private(set) var follows: Bool
    private lazy var mini = NSButton(title: "迷你播放器", target: self, action: #selector(showMini))
    private lazy var love = NSButton(title: "", target: self, action: #selector(likeCurrent))
    private lazy var effects = NSButton(title: "音效", target: self, action: #selector(chooseSound))
    private lazy var more = NSButton(title: "更多", target: self, action: #selector(moreTools))
    private lazy var instant = NSButton(title: "在播放处加书签", target: self, action: #selector(markNow))
    private lazy var marks = NSButton(title: "书签", target: self, action: #selector(bookmarks))
    private lazy var queue = NSButton(title: "队列", target: self, action: #selector(openQueue))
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
    private var headerHeight: NSLayoutConstraint!
    private var pictureWidth: NSLayoutConstraint!
    private var pictureHeight: NSLayoutConstraint!
    private var narrowLayout: Bool?
    private var shortLayout: Bool?

    private let artwork = NSImageView()
    private let bookName = NSTextField(labelWithString: "")
    private let bookCredits = NSTextField(labelWithString: "")
    private let bookSummary = NSTextField(wrappingLabelWithString: "")
    private let chapters = NSTableView()
    private lazy var directory = ChapterBrowser(album.chapters)
    private lazy var actionsButton = NSButton(title: "章节操作", target: self, action: #selector(chapterActions))
    private lazy var elapsed = NSButton(title: "", target: self, action: #selector(cycleTime))
    private lazy var fullInfo = NSButton(title: "完整简介", target: self, action: #selector(showInfo))
    private let status = NSTextField(labelWithString: "")
    private let downloadInfo = NSTextField(labelWithString: "")
    private let progress = DownloadMeter(frame: .zero)
    private lazy var shared = NSButton(title: "", target: self, action: #selector(openSharedTime))
    private lazy var save = NSButton(title: "下载专辑", target: self, action: #selector(toggleDownload))
    private lazy var remove = NSButton(title: "移除下载", target: self, action: #selector(confirmRemoval))
    private lazy var captions = CaptionView(controller, album: album)
    private lazy var readButton = NSButton(title: "字幕", target: self, action: #selector(readAlong))
    private let slider = NSSlider()
    private lazy var speed = RateButton(controller, transport: false)
    private lazy var syncButton = SyncButton(shelf, global: false)
    private lazy var back = NSButton(title: "返回书架", target: self, action: #selector(closePanel))
    private lazy var play = NSButton(title: "播放", target: self, action: #selector(toggle))
    private lazy var previousChapter = NSButton(title: "上一章", target: self, action: #selector(toPrevious))
    private lazy var nextChapter = NSButton(title: "下一章", target: self, action: #selector(toNext))
    private var playingRow = -1
    private lazy var rewind = NSButton(title: "快退 15 秒", target: self, action: #selector(earlier))
    private lazy var advance = NSButton(title: "快进 15 秒", target: self, action: #selector(later))
    private lazy var pick = NSButton(title: "播放选中章节", target: self, action: #selector(chapter))
    private lazy var stop = NSButton(title: "停止", target: self, action: #selector(stopPlaying))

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
    }

    required init?(coder: NSCoder) { return nil }

    override func layout() {
        super.layout()
        guard headerHeight != nil, bounds.width > 0, bounds.height > 0 else { return }
        let narrow = bounds.width < 925, short = bounds.height < 610
        if narrowLayout != narrow {
            narrowLayout = narrow
            syncButton.useCompactIcon(narrow)
            mini.imagePosition = narrow ? .imageOnly : .imageLeading
            mini.setAccessibilityLabel("迷你播放器")
            skip.imagePosition = narrow ? .imageOnly : .imageLeading
            skip.setAccessibilityLabel("跳过片头片尾")
            directory.smallWidth(narrow)
            pick.title = narrow ? "播放选中" : "播放选中章节"
            actionsButton.title = narrow ? "章节" : "章节操作"
            queue.image = NSImage(systemSymbolName: "list.bullet", accessibilityDescription: "播放队列")
            queue.imagePosition = narrow ? .imageOnly : .noImage
            queue.setAccessibilityLabel("播放队列")
        }
        if shortLayout != short {
            shortLayout = short
            headerHeight.constant = short ? 112 : 174
            pictureHeight.constant = short ? 88 : 150
            pictureWidth.constant = short ? 70 : 120
            bookCredits.maximumNumberOfLines = short ? 1 : 3
            bookSummary.maximumNumberOfLines = short ? 1 : 4
            bookName.font = .systemFont(ofSize: min(short ? 23 : 30,ReadingStyle.text(23)), weight: .bold)
        }
    }

    func applyDisplay() {
        bookName.font = .systemFont(ofSize: min(shortLayout == true ? 23 : 30,ReadingStyle.text(23)), weight: .bold)
        bookCredits.font = .systemFont(ofSize: min(17, ReadingStyle.text(13)))
        bookSummary.font = .systemFont(ofSize: ReadingStyle.text(13))
        chapters.rowHeight = max(38, ReadingStyle.text(24) + 9)
        chapters.reloadData()
    }

    private func install() {
        let title = bookName
        title.stringValue = album.title
        title.lineBreakMode = .byTruncatingTail
        title.toolTip = album.title
        let credits = bookCredits
        credits.stringValue = album.credits
        credits.maximumNumberOfLines = 3
        credits.lineBreakMode = .byTruncatingTail
        credits.textColor = .secondaryLabelColor
        credits.toolTip = album.credits
        let backdrop = AlbumBackdrop()
        backdrop.rgb = album.tint
        let summary = bookSummary
        summary.stringValue = album.summary.isEmpty ? "暂无简介" : album.summary
        summary.maximumNumberOfLines = 4
        summary.lineBreakMode = .byTruncatingTail
        summary.isSelectable = true
        summary.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
        fullInfo.setContentHuggingPriority(.required, for: .horizontal)
        fullInfo.isBordered = false
        fullInfo.contentTintColor = .controlAccentColor
        fullInfo.toolTip = "查看完整书名、演职人员和简介"
        title.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        artwork.image = album.artwork.flatMap { NSImage(data: $0) }
            ?? NSImage(systemSymbolName: "book.closed", accessibilityDescription: "暂无封面")
        artwork.imageScaling = .scaleProportionallyUpOrDown
        artwork.wantsLayer = true
        artwork.layer?.cornerRadius = 8
        artwork.layer?.masksToBounds = true
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.wantsLayer = true
        scroll.layer?.cornerRadius = 12
        scroll.layer?.masksToBounds = true
        chapters.style = .inset
        chapters.headerView = nil
        applyDisplay()
        let heading = directory.heading
        readButton.image = NSImage(systemSymbolName: "captions.bubble", accessibilityDescription: "字幕跟读")
        readButton.imagePosition = .imageLeading
        readButton.toolTip = "导入本机字幕并跟随播放"
        directory.tools.addArrangedSubview(readButton)
        captions.onExit = { [weak self] in self?.setCaptionMode(false) }
        directory.jump.target = self
        directory.jump.action = #selector(jumpTime)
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
        chapters.reloadData()
        slider.minValue = 0
        slider.maxValue = Double(max(1, album.duration))
        slider.isContinuous = false
        slider.target = self
        slider.action = #selector(seek)
        slider.setAccessibilityLabel("整书播放位置")
        elapsed.isBordered = false
        elapsed.toolTip = "切换全书进度、本章进度和剩余时间。按当前倍速估算，未扣除跳过或静音。"
        elapsed.setAccessibilityLabel("切换播放时间显示")
        elapsed.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        status.lineBreakMode = .byTruncatingTail
        status.textColor = .secondaryLabelColor
        play.controlSize = .large
        play.bezelColor = .controlAccentColor
        play.keyEquivalent = " "
        back.image = NSImage(systemSymbolName: "chevron.left", accessibilityDescription: nil)
        back.imagePosition = .imageLeading
        mini.image = NSImage(systemSymbolName: "pip.enter", accessibilityDescription: nil)
        mini.imagePosition = .imageLeading
        mini.toolTip = "切换至浮动播放器，收听不会中断"
        for (button, symbol) in [(previousChapter, "backward.end.fill"), (nextChapter, "forward.end.fill"), (rewind, "gobackward.15"), (advance, "goforward.15"), (stop, "stop.fill")] {
            button.setAccessibilityLabel(button.title)
            button.toolTip = button.title
            button.image = NSImage(systemSymbolName: symbol, accessibilityDescription: button.title)
            button.imagePosition = .imageOnly
            button.controlSize = .large
        }
        speed.widthAnchor.constraint(equalToConstant: 78).isActive = true
        speed.changed = { [weak self] in guard let self else { return }; renderTime(chapter: selected) }
        speed.isEnabled = false
        syncButton.isHidden = offline
        if !offline { syncButton.monitor() }
        Task { [weak self, shelf] in
            guard let self else { return }
            await controller.readPreferences()
            guard !closing else { return }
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
        instant.image = NSImage(systemSymbolName: "bookmark.fill", accessibilityDescription: "在播放处加书签")
        instant.imagePosition = .imageOnly
        instant.toolTip = "在播放处加书签 (⌘⌥B)"
        instant.widthAnchor.constraint(equalToConstant: 34).isActive = true
        let controls = NSStackView(views: [previousChapter, rewind, play, advance, nextChapter, stop, speed, level, instant, segment, queue])
        controls.spacing = 5
        play.widthAnchor.constraint(greaterThanOrEqualToConstant: 94).isActive = true
        level.widthAnchor.constraint(equalToConstant: 40).isActive = true
        downloadInfo.textColor = .secondaryLabelColor
        downloadInfo.lineBreakMode = .byTruncatingTail
        downloadInfo.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        downloadInfo.setContentHuggingPriority(.defaultLow, for: .horizontal)
        progress.setAccessibilityElement(true)
        progress.setAccessibilityRole(.progressIndicator)
        progress.setAccessibilityLabel("专辑下载进度")
        let actions = NSStackView(views: [shared, save, remove])
        shared.isHidden = album.sharedTarget == -1
        shared.title = album.sharedTarget < 0 ? "分享位置已失效" : "分享位置  ·  \(preciseTime(album.sharedTarget))"
        shared.toolTip = "跳到分享位置"
        shared.isEnabled = canPlay && album.sharedTarget >= 0
        actions.setHuggingPriority(.required, for: .horizontal)
        save.imagePosition = .imageLeading
        more.toolTip = "收藏音频、分享与本书收听明细"
        marks.isHidden = album.key.isEmpty
        for (button, symbol) in [(effects, "slider.horizontal.3"), (marks, "bookmark"), (more, "ellipsis.circle")] {
            button.image = NSImage(systemSymbolName: symbol, accessibilityDescription: button.title)
            button.toolTip = button.title
            button.imagePosition = .imageOnly
        }
        let tools = NSStackView(views: [back, mini, timer, skip, love, marks, effects, more])
        tools.spacing = 6
        let choice = NSStackView(views: [pick,actionsButton])
        let views: [NSView] = [backdrop, tools, syncButton, artwork, title, fullInfo, credits, summary, downloadInfo, progress, actions,
                               heading, directory.tools, scroll, slider, elapsed, controls, status, choice, captions]
        for v in views { v.translatesAutoresizingMaskIntoConstraints = false; addSubview(v) }
        headerHeight = backdrop.heightAnchor.constraint(equalToConstant:174)
        pictureHeight = artwork.heightAnchor.constraint(equalToConstant:150)
        pictureWidth = artwork.widthAnchor.constraint(equalToConstant:120)
        NSLayoutConstraint.activate([
            syncButton.centerYAnchor.constraint(equalTo: back.centerYAnchor),
            syncButton.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -22),
            tools.topAnchor.constraint(equalTo: topAnchor, constant: 14),
            tools.trailingAnchor.constraint(lessThanOrEqualTo: syncButton.leadingAnchor,constant: -8),
            tools.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 22),
            backdrop.leadingAnchor.constraint(equalTo: back.leadingAnchor),
            backdrop.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -22),
            backdrop.topAnchor.constraint(equalTo: back.bottomAnchor, constant: 10),
            headerHeight,
            artwork.topAnchor.constraint(equalTo: backdrop.topAnchor, constant: 12),
            artwork.leadingAnchor.constraint(equalTo: backdrop.leadingAnchor, constant: 17),
            pictureWidth, pictureHeight,
            title.leadingAnchor.constraint(equalTo: artwork.trailingAnchor, constant: 20),
            fullInfo.centerYAnchor.constraint(equalTo: title.centerYAnchor),
            fullInfo.trailingAnchor.constraint(equalTo: backdrop.trailingAnchor, constant: -17),
            title.trailingAnchor.constraint(equalTo: fullInfo.leadingAnchor, constant: -12),
            title.topAnchor.constraint(equalTo: artwork.topAnchor),
            credits.topAnchor.constraint(equalTo: title.bottomAnchor, constant: 6),
            credits.leadingAnchor.constraint(equalTo: title.leadingAnchor),
            credits.trailingAnchor.constraint(equalTo: fullInfo.trailingAnchor),
            summary.leadingAnchor.constraint(equalTo: title.leadingAnchor),
            summary.trailingAnchor.constraint(equalTo: fullInfo.trailingAnchor),
            summary.topAnchor.constraint(equalTo: credits.bottomAnchor, constant: 8),
            summary.bottomAnchor.constraint(lessThanOrEqualTo: artwork.bottomAnchor),
            downloadInfo.topAnchor.constraint(equalTo: backdrop.bottomAnchor, constant: 16),
            downloadInfo.leadingAnchor.constraint(equalTo: back.leadingAnchor),
            downloadInfo.trailingAnchor.constraint(equalTo: actions.leadingAnchor, constant: -12),
            actions.trailingAnchor.constraint(equalTo: backdrop.trailingAnchor),
            actions.centerYAnchor.constraint(equalTo: downloadInfo.centerYAnchor),
            progress.leadingAnchor.constraint(equalTo: downloadInfo.leadingAnchor),
            progress.trailingAnchor.constraint(equalTo: downloadInfo.trailingAnchor),
            progress.topAnchor.constraint(equalTo: downloadInfo.bottomAnchor, constant: 5),
            progress.heightAnchor.constraint(equalToConstant: 5),
            heading.topAnchor.constraint(equalTo: downloadInfo.bottomAnchor, constant: 18),
            heading.leadingAnchor.constraint(equalTo: back.leadingAnchor),
            directory.tools.centerYAnchor.constraint(equalTo: heading.centerYAnchor),
            directory.tools.trailingAnchor.constraint(equalTo: backdrop.trailingAnchor),
            heading.trailingAnchor.constraint(lessThanOrEqualTo: directory.tools.leadingAnchor, constant: -12),
            scroll.topAnchor.constraint(equalTo: heading.bottomAnchor, constant: 12),
            scroll.leadingAnchor.constraint(equalTo: back.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: backdrop.trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: status.topAnchor, constant: -14),
            captions.topAnchor.constraint(equalTo: backdrop.topAnchor),
            captions.leadingAnchor.constraint(equalTo: scroll.leadingAnchor),
            captions.trailingAnchor.constraint(equalTo: scroll.trailingAnchor),
            captions.bottomAnchor.constraint(equalTo: scroll.bottomAnchor),
            status.leadingAnchor.constraint(equalTo: back.leadingAnchor),
            status.bottomAnchor.constraint(equalTo: slider.topAnchor, constant: -6),
            status.trailingAnchor.constraint(equalTo: backdrop.trailingAnchor),
            slider.leadingAnchor.constraint(equalTo: back.leadingAnchor),
            slider.trailingAnchor.constraint(equalTo: elapsed.leadingAnchor, constant: -14),
            slider.bottomAnchor.constraint(equalTo: controls.topAnchor, constant: -8),
            elapsed.centerYAnchor.constraint(equalTo: slider.centerYAnchor),
            elapsed.trailingAnchor.constraint(equalTo: backdrop.trailingAnchor),
            controls.leadingAnchor.constraint(equalTo: back.leadingAnchor),
            controls.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -14),
            controls.trailingAnchor.constraint(lessThanOrEqualTo: choice.leadingAnchor,constant: -6),
            choice.trailingAnchor.constraint(equalTo: backdrop.trailingAnchor),
            choice.centerYAnchor.constraint(equalTo: controls.centerYAnchor)
        ])
        renderDownload(download)
        if download.busy { changeDownload(0) }
        if follows { update(controller.status.state, controller.status.position) }
        else { update(0, 0) }
    }

    private var canPlay: Bool {
        download.local ? download.state == 4 : album.restriction.isEmpty
    }

    private func renderDownload(_ value: DownloadSnapshot) {
        let previous = download
        download = value
        let hasFile = value.state != 0
        let label = value.allowed ? "下载后可从离线书架收听" : "此专辑暂不可下载"
        let prefix = value.local ? (offline ? "离线收听  ·  " : "本机副本  ·  ") : ""
        downloadInfo.stringValue = prefix + (hasFile ? value.text : label)
        downloadInfo.toolTip = downloadInfo.stringValue
        downloadInfo.textColor = value.state == 4 ? .labelColor : (value.state > 4 ? .systemOrange : .secondaryLabelColor)
        progress.isHidden = !(value.busy || value.state == 3) || value.total == 0
        progress.fraction = CGFloat(value.bytes) / CGFloat(max(1, value.total))
        remove.isHidden = !hasFile || value.busy
        remove.isEnabled = !changingDownload && !(1...3).contains(state)
        save.isHidden = !value.allowed || (value.state == 4 && value.local && !value.canStream)
        save.isEnabled = !changingDownload && (value.state != 4 || !(1...3).contains(state))
        switch value.state {
        case 1, 2: save.title = "暂停下载"
        case 3: save.title = "继续下载"
        case 4: save.title = value.local ? "在线播放" : "本机播放"
        case 5: save.title = "重试下载"
        case 6, 7: save.title = "更新许可"
        default: save.title = "下载专辑"
        }
        save.image = NSImage(systemSymbolName: value.busy ? "pause.circle" : (value.state == 4 ? "play.circle" : "arrow.down.circle"),
                             accessibilityDescription: nil)
        if value.state != previous.state || value.local != previous.local { update(state, current) }
    }

    @objc private func toggleDownload() {
        changeDownload(download.busy ? 2 : (download.state == 4 ? (download.local ? 5 : 4) : 1))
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
        changingDownload = action != 0
        renderDownload(download)
        transfer = Task {
            do {
                var value = try await shelf.download(action)
                try Task.checkCancellation()
                changingDownload = false
                if action == 3 && download.local { closePanel(); return }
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
                downloadInfo.stringValue = (error as? ShelfError)?.message ?? "下载操作失败，请重试"
            }
        }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { directory.visible.count }
    func tableViewSelectionDidChange(_ notification: Notification) { refreshSelection() }
    private func refreshSelection() {
        pick.isEnabled = canPlay && directory.visible.indices.contains(chapters.selectedRow)
        actionsButton.isEnabled = pick.isEnabled && !album.key.isEmpty
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard directory.visible.indices.contains(row) else { return nil }
        let index = directory.visible[row]
        let chapter = album.chapters[index]
        let key = NSUserInterfaceItemIdentifier("chapter")
        let cell = tableView.makeView(withIdentifier: key, owner: self) as? ChapterCell ?? ChapterCell(key: key)
        cell.name.font = .systemFont(ofSize: ReadingStyle.text(14))
        cell.time.font = .monospacedDigitSystemFont(ofSize: ReadingStyle.text(12), weight: .regular)
        cell.name.stringValue = (index == playingRow ? "▶  " : "\(index + 1)   ") + chapter.name
        cell.name.textColor = index == playingRow ? .controlAccentColor : .labelColor
        cell.name.toolTip = chapter.name
        cell.time.stringValue = timestamp(chapter.offset) + "   ·   " + timestamp(chapter.end-chapter.offset)
        cell.time.toolTip = "章节起点  ·  时长"
        return cell
    }

    private func update(_ newState: Int32, _ position: Int64) {
        state = newState
        current = position
        let active = (1...3).contains(state)
        let allowed = canPlay
        remove.isEnabled = !changingDownload && !active
        if download.state == 4 { save.isEnabled = !changingDownload && !active }
        slider.doubleValue = Double(position)
        slider.isEnabled = allowed
        rewind.isEnabled = active
        advance.isEnabled = active
        stop.isEnabled = active
        play.isEnabled = allowed
        refreshSelection()
        directory.jump.isEnabled = allowed && album.duration > 0
        readButton.isEnabled = active
        if !active && !captions.isHidden { clearCaptions() }
        let start = download.local ? "本机播放" : (download.state == 4 ? "在线播放" : "播放")
        play.title = state == 3 ? "继续" : (active ? "暂停" : (state == 4 ? "重新播放" : start))
        play.image = NSImage(systemSymbolName: active && state != 3 ? "pause.fill" : "play.fill",
                             accessibilityDescription: nil)
        play.imagePosition = .imageLeading
        mini.isHidden = !active
        controller.renderSkips(rewind,advance)
        controller.renderHeart(love)
        if !active { love.isHidden = true }
        level.refresh()
        segment.isEnabled = active
        segment.refresh()
        timer.isEnabled = active
        timer.refresh()
        back.toolTip = active ? "返回书架并保持播放" : "返回书架"
        let anchor = active && controller.queue.track != 0 && controller.segment.upper > 0 ?
            min(current, controller.segment.upper-1) : current
        if active && !captions.isHidden { captions.update(anchor,detectTrack:true) }
        let row = album.chapters.lastIndex(where: { $0.offset <= anchor }) ?? -1
        renderTime(chapter: row)
        let sound = state == 2 ? row : -1
        if sound != playingRow {
            let rows = [playingRow, sound].compactMap { directory.visible.firstIndex(of: $0) }
            playingRow = sound
            chapters.reloadData(forRowIndexes: IndexSet(rows), columnIndexes: IndexSet(integer: 0))
        }
        previousChapter.isEnabled = active
        let order = controller.queue
        queue.isHidden = !active || order.total == 0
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
        if active, let result = controller.markNotice { status.stringValue = result }
        if active && controller.volume.disconnected == 1 {
            status.stringValue = "设备已断开，播放已暂停。点击音量按钮重新选择输出。"
        }
        status.font = .systemFont(ofSize: 13, weight: active ? .semibold : .regular)
        status.textColor = active ? .labelColor : .secondaryLabelColor
        status.toolTip = status.stringValue + (active ? String(format: "  ·  已解码约 %.1f 秒的音频", Double(controller.delivery.buffered_ms) / 1000) : "")
    }

    private func setCaptionMode(_ visible: Bool) {
        pick.isHidden = visible
        actionsButton.isHidden = visible
        directory.tools.isHidden = visible
        chapters.enclosingScrollView?.isHidden = visible
        directory.heading.isHidden = visible
    }
    @objc private func readAlong() {
        guard follows, controller.active else { return }
        setCaptionMode(true)
        captions.start(current)
    }
    func clearCaptions() { captions.end(); setCaptionMode(false) }
    func shortcut(_ action: String) {
        if !captions.isHidden {
            if action == "find" { captions.find(); return }
            if action == "locate" { clearCaptions() }
        }
        switch action {
        case "find": window?.makeFirstResponder(directory.search); directory.search.selectText(nil)
        case "play" where play.isEnabled: toggle()
        case "time" where directory.jump.isEnabled: jumpTime()
        case "locate" where directory.locate.isEnabled: directory.locateCurrent()
        case "marks" where !marks.isHidden: bookmarks()
        case "volume": level.open()
        case "repeat" where segment.isEnabled: segment.performClick(nil)
        default: NSSound.beep()
        }
    }

    func showMessage(_ text: String) { status.stringValue = text; status.toolTip = text }
    @objc private func likeCurrent() { controller.likeCurrent() }
    @objc private func openQueue() { controller.tools("order.current") }
    @objc private func chooseSound() { controller.tools("sound") }
    @objc private func showInfo() { controller.tools("album.description") }

    @objc private func cycleTime() {
        controller.timeMode = (controller.timeMode + 1) % 3
        controller.rememberDisplay(0, controller.timeMode)
        update(state, current)
    }

    private func renderTime(chapter row: Int) {
        let chapter = album.chapters.indices.contains(row) ? album.chapters[row] : nil
        let end = chapter?.end ?? album.duration
        if controller.timeMode == 2 {
            let rate = Int64(controller.selectionRate.percent > 0 ? controller.selectionRate.percent : controller.speed)
            func remaining(_ stop: Int64) -> String {
                timestamp((max(0,stop-current) * 100 + rate - 1) / max(1,rate))
            }
            elapsed.title = "预计剩余  ·  本章 \(remaining(end))  /  全书 \(remaining(album.duration))"
        } else {
            let local = controller.timeMode == 1 && chapter != nil
            let start = local ? (chapter?.offset ?? 0) : 0
            let length = max(0,local ? end-start : album.duration)
            let at = min(max(0,current-start),length)
            let fraction = length > 0 ? 100 * Double(at) / Double(length) : 0
            let percent = fraction > 0 && fraction < 0.01 ? "<0.01%" : String(format: "%.2f%%", fraction)
            elapsed.title = (local ? "本章  " : "") + "\(timestamp(at)) / \(timestamp(length))  ·  \(percent)"
        }
        elapsed.setAccessibilityValue(elapsed.title)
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

    @objc private func seek() { go(Int64(slider.doubleValue)) }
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
        guard canPlay, let at = requestTime(current,duration:album.duration), !closing, window != nil else { return }
        directory.locateCurrent()
        selected = -1
        go(at)
    }

    func cancelTasks() {
        captions.end()
        skip.reset()
        timer.dismiss()
        speed.dismiss()
        level.dismiss()
        segment.dismiss()
        syncButton.reset()
        transfer?.cancel()
    }

    @objc private func closePanel() {
        guard !closing else { return }
        closing = true
        cancelTasks()
        leave(nil)
    }

    func resumeFromHome() {
        guard canPlay else { return }
        if follows {
            if state == 3 { command(2) }
        } else { command(-1, at: -1) }
    }
    func checkPlayer() {
        guard verify, album.chapters.count == 2, album.summary == "森林 & 海岸",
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
                        try await controller.setNight(false)
                        guard window.appearance == nil else { exit(96) }
                        try await LibraryPanel(shelf).previewNotebook(window, key: album.key, position: value.position)
                    } catch { exit(98) }
                    readAlong()
                    await captions.preview()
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
                    self?.closePanel()
                }
            }
        default: break
        }
    }
}
