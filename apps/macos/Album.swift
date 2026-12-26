import AppKit

func timestamp(_ ms: Int64) -> String {
    let seconds = max(0, ms) / 1000
    return String(format: "%02lld:%02lld:%02lld", seconds / 3600, seconds / 60 % 60, seconds % 60)
}

@MainActor
final class AlbumPanel: NSView, NSTableViewDataSource, NSTableViewDelegate {
    private let shelf: Shelf
    private let album: Album
    private let verify: Bool
    private let leave: (Error?) -> Void
    private var playback: Task<Void, Never>?
    private var current: Int64 = 0
    private var state: Int32 = 0
    private var testStep = 0
    private var testFrames: UInt64 = 0
    private var selected = -1
    private var closing = false

    private let artwork = NSImageView()
    private let chapters = NSTableView()
    private let elapsed = NSTextField(labelWithString: "")
    private let status = NSTextField(labelWithString: "")
    private let slider = NSSlider()
    private let speed = NSPopUpButton(frame: .zero, pullsDown: false)
    private lazy var syncButton = SyncButton(shelf, global: false)
    private lazy var back = NSButton(title: "返回书架", target: self, action: #selector(closePanel))
    private lazy var play = NSButton(title: "播放", target: self, action: #selector(toggle))
    private lazy var rewind = NSButton(title: "快退 15 秒", target: self, action: #selector(earlier))
    private lazy var advance = NSButton(title: "快进 15 秒", target: self, action: #selector(later))
    private lazy var pick = NSButton(title: "播放选中章节", target: self, action: #selector(chapter))
    private lazy var stop = NSButton(title: "停止", target: self, action: #selector(stopPlaying))

    init(shelf: Shelf, album: Album, verify: Bool, leave: @escaping (Error?) -> Void) {
        self.shelf = shelf
        self.album = album
        self.verify = verify
        self.leave = leave
        super.init(frame: .zero)
        install()
    }

    required init?(coder: NSCoder) { return nil }

    private func install() {
        let title = NSTextField(labelWithString: album.title)
        title.font = .systemFont(ofSize: 23, weight: .bold)
        title.lineBreakMode = .byTruncatingTail
        title.toolTip = album.title
        let credits = NSTextField(labelWithString: album.credits)
        credits.maximumNumberOfLines = 3
        credits.lineBreakMode = .byTruncatingTail
        credits.textColor = .secondaryLabelColor
        credits.toolTip = album.credits
        let summary = NSTextView.scrollableTextView()
        summary.borderType = .noBorder
        summary.drawsBackground = false
        if let text = summary.documentView as? NSTextView {
            text.isEditable = false
            text.isRichText = false
            text.drawsBackground = false
            text.textContainer?.lineFragmentPadding = 0
            text.font = .systemFont(ofSize: 13)
            text.textColor = .labelColor
            text.string = album.summary.isEmpty ? "暂无简介" : album.summary
        }
        artwork.image = album.artwork.flatMap { NSImage(data: $0) }
            ?? NSImage(systemSymbolName: "book.closed", accessibilityDescription: "暂无封面")
        artwork.imageScaling = .scaleProportionallyUpOrDown
        artwork.wantsLayer = true
        artwork.layer?.cornerRadius = 8
        artwork.layer?.masksToBounds = true
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        chapters.style = .inset
        chapters.rowHeight = 30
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
        elapsed.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        status.lineBreakMode = .byTruncatingTail
        status.textColor = .secondaryLabelColor
        play.controlSize = .large
        play.keyEquivalent = " "
        for percent in stride(from: 50, through: 300, by: 25) {
            speed.addItem(withTitle: String(format: "%g×", Double(percent) / 100))
            speed.lastItem?.tag = percent
        }
        speed.selectItem(withTag: 100)
        speed.setAccessibilityLabel("播放倍速")
        speed.target = self
        speed.action = #selector(changeSpeed)
        speed.isEnabled = false
        syncButton.monitor()
        Task { [weak self, shelf] in
            guard let self, let info = try? await shelf.progress(global: false) else { return }
            speed.selectItem(withTag: Int(info.speed))
            speed.isEnabled = true
            if verify {
                speed.selectItem(withTag: 150)
                changeSpeed()
            }
        }
        let controls = NSStackView(views: [rewind, play, advance, stop, speed])
        let views: [NSView] = [back, syncButton, artwork, title, credits, summary, scroll, slider, elapsed, controls, status, pick]
        for v in views { v.translatesAutoresizingMaskIntoConstraints = false; addSubview(v) }
        NSLayoutConstraint.activate([
            syncButton.centerYAnchor.constraint(equalTo: back.centerYAnchor),
            syncButton.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -22),
            back.topAnchor.constraint(equalTo: topAnchor, constant: 14),
            back.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 22),
            artwork.topAnchor.constraint(equalTo: back.bottomAnchor, constant: 10),
            artwork.leadingAnchor.constraint(equalTo: back.leadingAnchor),
            artwork.widthAnchor.constraint(equalToConstant: 146),
            artwork.heightAnchor.constraint(equalToConstant: 158),
            title.leadingAnchor.constraint(equalTo: artwork.trailingAnchor, constant: 20),
            title.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -22),
            title.topAnchor.constraint(equalTo: artwork.topAnchor),
            credits.topAnchor.constraint(equalTo: title.bottomAnchor, constant: 6),
            credits.leadingAnchor.constraint(equalTo: title.leadingAnchor),
            credits.trailingAnchor.constraint(equalTo: title.trailingAnchor),
            summary.leadingAnchor.constraint(equalTo: title.leadingAnchor),
            summary.trailingAnchor.constraint(equalTo: title.trailingAnchor),
            summary.topAnchor.constraint(equalTo: credits.bottomAnchor, constant: 8),
            summary.bottomAnchor.constraint(equalTo: artwork.bottomAnchor),
            scroll.topAnchor.constraint(equalTo: artwork.bottomAnchor, constant: 12),
            scroll.leadingAnchor.constraint(equalTo: leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: status.topAnchor, constant: -8),
            status.leadingAnchor.constraint(equalTo: back.leadingAnchor),
            status.bottomAnchor.constraint(equalTo: slider.topAnchor, constant: -6),
            status.trailingAnchor.constraint(equalTo: title.trailingAnchor),
            slider.leadingAnchor.constraint(equalTo: back.leadingAnchor),
            slider.trailingAnchor.constraint(equalTo: elapsed.leadingAnchor, constant: -14),
            slider.bottomAnchor.constraint(equalTo: controls.topAnchor, constant: -8),
            elapsed.centerYAnchor.constraint(equalTo: slider.centerYAnchor),
            elapsed.trailingAnchor.constraint(equalTo: title.trailingAnchor),
            controls.leadingAnchor.constraint(equalTo: back.leadingAnchor),
            controls.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -14),
            pick.trailingAnchor.constraint(equalTo: title.trailingAnchor),
            pick.centerYAnchor.constraint(equalTo: controls.centerYAnchor)
        ])
        update(0, 0)
    }

    func numberOfRows(in tableView: NSTableView) -> Int { album.chapters.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard album.chapters.indices.contains(row) else { return nil }
        let chapter = album.chapters[row]
        let text = NSTextField(labelWithString: "\(timestamp(chapter.offset))     \(chapter.name)")
        text.lineBreakMode = .byTruncatingTail
        text.toolTip = chapter.name
        return text
    }

    private func update(_ newState: Int32, _ position: Int64) {
        state = newState
        current = position
        let active = (1...3).contains(state)
        let allowed = album.restriction.isEmpty
        elapsed.stringValue = "\(timestamp(current)) / \(timestamp(album.duration))"
        slider.doubleValue = Double(position)
        slider.isEnabled = allowed
        rewind.isEnabled = active
        advance.isEnabled = active
        stop.isEnabled = active
        play.isEnabled = allowed
        pick.isEnabled = allowed && !album.chapters.isEmpty
        play.title = state == 3 ? "继续" : (active ? "暂停" : (state == 4 ? "重新播放" : "播放"))
        back.title = active ? "停止并返回书架" : "返回书架"
        let row = album.chapters.lastIndex(where: { $0.offset <= current }) ?? -1
        if row != selected, row >= 0 {
            selected = row
            chapters.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
            chapters.scrollRowToVisible(row)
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
        status.stringValue = allowed ? (active ? "\(label)  ·  \(name)" : label) : album.restriction
        status.toolTip = status.stringValue
    }

    private func failed(_ error: Error) {
        if verify { exit(EXIT_FAILURE) }
        if (error as? ShelfError)?.signedOut == true { leave(error); return }
        update(0, current)
        status.stringValue = (error as? ShelfError)?.message ?? "播放失败，请重试"
    }

    private func command(_ action: Int32, at: Int64 = 0) {
        guard !closing, album.restriction.isEmpty else { return }
        playback?.cancel()
        playback = Task {
            do {
                if action == -1 { try await shelf.play(at, probe: verify) }
                else { try await shelf.control(action, at) }
                while !Task.isCancelled {
                    let value = try await shelf.playback()
                    try Task.checkCancellation()
                    update(value.state, value.position)
                    if verify { checkPlayback(value) }
                    if value.state == 0 || value.state == 4 { break }
                    try await Task.sleep(nanoseconds: 200_000_000)
                }
            } catch {
                if !Task.isCancelled { failed(error) }
            }
        }
    }

    @objc private func changeSpeed() {
        guard let value = speed.selectedItem?.tag else { return }
        Task {
            do {
                try await shelf.setSpeed(UInt32(value))
                if verify {
                    let result = try await shelf.progress(global: false)
                    guard result.speed == 150 else { exit(EXIT_FAILURE) }
                    toggle()
                }
            } catch {
                if verify { exit(EXIT_FAILURE) }
                status.stringValue = "未能保存倍速，请重试"
                if let info = try? await shelf.progress(global: false) { speed.selectItem(withTag: Int(info.speed)) }
            }
        }
    }

    @objc private func toggle() {
        switch state {
        case 1, 2: command(1)
        case 3: command(2)
        case 4: command(-1, at: 0)
        default: command(-1, at: -1)
        }
    }

    private func go(_ ms: Int64) {
        let dest = min(max(0, ms), max(0, album.duration - 1))
        command((1...3).contains(state) ? 3 : -1, at: dest)
    }

    @objc private func seek() { go(Int64(slider.doubleValue)) }
    @objc private func earlier() { go(current - 15_000) }
    @objc private func later() { go(current + 15_000) }
    @objc private func stopPlaying() { command(0) }
    @objc private func chapter() {
        let row = chapters.selectedRow
        if album.chapters.indices.contains(row) { go(album.chapters[row].offset) }
    }

    @objc private func closePanel() {
        guard !closing else { return }
        closing = true
        syncButton.reset()
        playback?.cancel()
        status.stringValue = "正在关闭播放会话…"
        Task {
            do { try await shelf.control(0); leave(nil) }
            catch { leave(error) }
        }
    }

    func checkPlayer() {
        guard verify, album.chapters.count == 2, album.summary == "森林 & 海岸",
              album.artwork != nil, artwork.image != nil, play.isEnabled else { exit(EXIT_FAILURE) }
    }

    private func checkPlayback(_ value: AudStatus) {
        switch testStep {
        case 0 where state == 2 && value.audible > 0:
            testStep = 1
            toggle()
        case 1 where state == 3:
            testFrames = value.audible
            testStep = 2
            chapters.selectRowIndexes(IndexSet(integer: 1), byExtendingSelection: false)
            chapter()
        case 2 where current >= 8000 && state == 3:
            testStep = 3
            toggle()
        case 3 where state == 2 && current >= 8000 && value.audible > testFrames:
            testStep = 4
            closePanel()
        default: break
        }
    }
}
