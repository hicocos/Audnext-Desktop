import AppKit
import UniformTypeIdentifiers

struct Transcript: Sendable {
    struct Cue: Sendable {
        let text: String
        let index, start, end: Int64
    }
    let token, filename: String
    let origin, limit, shift: Int64
    let track, tracks: UInt32
    let preview: Bool
    let lines: [Cue]

    func line(_ at: Int64) -> Int? {
        var low = 0, high = lines.count
        while low < high {
            let i = low + (high-low)/2
            if lines[i].start <= at { low = i+1 } else { high = i }
        }
        return low > 0 && at < lines[low-1].end ? low-1 : nil
    }
}

@MainActor
final class CaptionView: NSView, NSTableViewDelegate, NSTableViewDataSource, NSSearchFieldDelegate {
    private let album: Album
    private let player: PlaybackController
    private let table = ListeningTable()
    private let scroll = ListeningScroll()
    private let dropHint = PaintedView(Palette.soft.withAlphaComponent(0.98),radius: 14)
    private var dragToken: String?
    private let notice = NSTextField(labelWithString: "")
    private let empty = NSTextField(wrappingLabelWithString: "")
    private let search = NSSearchField()
    private let scope = NSPopUpButton(frame: .zero, pullsDown: false)
    private let size = NSPopUpButton(frame: .zero, pullsDown: false)
    private lazy var choose = button("选择字幕…", #selector(pickFile))
    private lazy var remove = button("移除", #selector(removeCopy))
    private lazy var apply = button("使用这份字幕", #selector(savePreview))
    private lazy var discard = button("取消预览", #selector(cancelPreview))
    private lazy var jump = button("从这句听", #selector(hear))
    private lazy var tools = button("句子操作", #selector(cueTools))
    private lazy var align = button("对齐当前", #selector(alignHere))
    private lazy var follow = button("跟随播放", #selector(locating))
    private lazy var earlier = button("提前 0.5 秒", #selector(less))
    private lazy var later = button("推迟 0.5 秒", #selector(more))
    private lazy var reset = button("归零", #selector(resetShift))
    private var task: Task<Void,Never>?
    private var file: Transcript?
    private var matches: [Int] = []
    private var following = true
    private var activeRow: Int?
    private var position: Int64 = 0
    private var loading = false
    private var changedByClock = false
    private var revision: UInt64 = 0
    var onExit: () -> Void = {}
    var onDocument: () -> Void = {}
    private(set) var presented = false
    var transcript: Transcript? { loading ? nil : file }
    func showEditor(_ visible: Bool) {
        dragToken = nil
        dropHint.isHidden = true
        isHidden = !visible || !presented
        if visible { update(position) }
    }

    private func button(_ title: String, _ action: Selector) -> DeskButton {
        let style: DeskButton.Kind
        switch action {
        case #selector(hear), #selector(savePreview): style = .primary
        case #selector(removeCopy): style = .danger
        case #selector(closeReader), #selector(alignHere), #selector(resetShift): style = .plain
        default: style = .soft
        }
        let symbol: String?
        switch action {
        case #selector(hear): symbol = "play-fill"
        case #selector(pickFile): symbol = "book-open"
        case #selector(closeReader): symbol = "arrow-left"
        case #selector(locating): symbol = "audio-lines"
        default: symbol = nil
        }
        let b = DeskButton(title: title,target: self,action: action,kind: style,glyph: symbol,height: 32)
        b.inset = 10
        b.iconSize = 15
        return b
    }

    init(_ player: PlaybackController, album: Album) {
        self.player = player
        self.album = album
        super.init(frame: .zero)
        isHidden = true
        let back = button("返回目录", #selector(closeReader))
        registerForDraggedTypes([.fileURL])
        choose.title = "导入字幕"
        choose.toolTip = "也可将 SRT、WebVTT 或 LRC 文件拖进字幕区，确认前不会替换副本"
        remove.toolTip = "仅移除本机字幕副本，原文件保留"
        let title = NSTextField(labelWithString: "字幕跟读")
        title.font = .systemFont(ofSize: 19, weight: .semibold)
        title.textColor = Palette.ink
        notice.textColor = .secondaryLabelColor
        notice.font = .systemFont(ofSize: 12)
        notice.lineBreakMode = .byTruncatingMiddle
        notice.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        notice.setContentHuggingPriority(.defaultLow, for: .horizontal)
        scope.addItems(withTitles: ["整本书", "当前音轨"])
        scope.setAccessibilityLabel("字幕对应范围")
        scope.target = self
        scope.action = #selector(switchScope)
        search.delegate = self
        search.controlSize = .large
        let finder = EntryField(search, name: "搜索字幕", hint: "搜索字幕")
        let preferred = finder.widthAnchor.constraint(equalToConstant: 192)
        preferred.priority = .defaultHigh
        preferred.isActive = true
        finder.widthAnchor.constraint(greaterThanOrEqualToConstant: 104).isActive = true
        for (value,name) in [(14,"小字"),(17,"标准"),(20,"大字"),(24,"特大")] {
            size.addItem(withTitle: name)
            size.lastItem?.tag = value
        }
        size.selectItem(at: Int(ReadingStyle.current.caption))
        size.setAccessibilityLabel("字幕字号")
        size.target = self
        size.action = #selector(changeSize)
        align.toolTip = "把选中句的开始时间对齐到现在，整份字幕一起平移"
        let spacer = NSView()
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let heading = NSStackView(views: [back, title, scope, choose, remove, spacer, finder, size])
        let detail = NSStackView(views: [notice, apply, discard])
        let bar = NSStackView(views: [follow, jump, tools, align, earlier, later, reset])
        bar.spacing = 5
        scroll.prepareVerticalList()
        scroll.wantsLayer = true
        scroll.layer?.cornerRadius = 12
        scroll.layer?.masksToBounds = true
        table.headerView = nil
        table.style = .plain
        table.backgroundColor = .clear
        let column = NSTableColumn(identifier: .init("text"))
        column.resizingMask = .autoresizingMask
        column.width = 680
        table.addTableColumn(column)
        table.columnAutoresizingStyle = .firstColumnOnlyAutoresizingStyle
        table.dataSource = self
        table.delegate = self
        table.target = self
        table.doubleAction = #selector(hear)
        table.rowHeight = CGFloat(size.selectedItem?.tag ?? 17) * 2.8 + 15
        table.setAccessibilityLabel("字幕内容")
        scroll.documentView = table
        scroll.observeDocument()
        NotificationCenter.default.addObserver(self, selector: #selector(browsing(_:)), name: NSScrollView.willStartLiveScrollNotification, object: scroll)
        empty.alignment = .center
        empty.textColor = .secondaryLabelColor
        empty.font = .systemFont(ofSize: 15)
        dropHint.isHidden = true
        let hint = NSTextField(labelWithString: "松开鼠标，预览本机字幕")
        hint.font = .systemFont(ofSize: 20, weight: .semibold)
        hint.textColor = Palette.accent
        hint.translatesAutoresizingMaskIntoConstraints = false
        dropHint.addSubview(hint)
        for view: NSView in [heading, detail, scroll, empty, bar, dropHint] {
            view.translatesAutoresizingMaskIntoConstraints = false
            addSubview(view)
        }
        NSLayoutConstraint.activate([
            heading.topAnchor.constraint(equalTo: topAnchor, constant: 6),
            heading.leadingAnchor.constraint(equalTo: leadingAnchor),
            heading.trailingAnchor.constraint(equalTo: trailingAnchor),
            detail.topAnchor.constraint(equalTo: heading.bottomAnchor, constant: 8),
            detail.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 3),
            detail.trailingAnchor.constraint(equalTo: trailingAnchor),
            detail.heightAnchor.constraint(equalToConstant: 26),
            scroll.topAnchor.constraint(equalTo: detail.bottomAnchor, constant: 9),
            scroll.leadingAnchor.constraint(equalTo: leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: trailingAnchor),
            scroll.bottomAnchor.constraint(equalTo: bar.topAnchor, constant: -9),
            empty.centerXAnchor.constraint(equalTo: scroll.centerXAnchor),
            empty.centerYAnchor.constraint(equalTo: scroll.centerYAnchor),
            empty.widthAnchor.constraint(lessThanOrEqualTo: scroll.widthAnchor, constant: -40),
            bar.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -4),
            bar.centerXAnchor.constraint(equalTo: centerXAnchor),
            dropHint.leadingAnchor.constraint(equalTo: scroll.leadingAnchor),
            dropHint.trailingAnchor.constraint(equalTo: scroll.trailingAnchor),
            dropHint.topAnchor.constraint(equalTo: scroll.topAnchor),
            dropHint.bottomAnchor.constraint(equalTo: scroll.bottomAnchor),
            hint.centerXAnchor.constraint(equalTo: dropHint.centerXAnchor),
            hint.centerYAnchor.constraint(equalTo: dropHint.centerYAnchor)
        ])
    }
    required init?(coder: NSCoder) { return nil }
    override func draw(_ dirtyRect: NSRect) {
        if !Glass.clear { Palette.paper.setFill(); bounds.fill() }
    }

    private func droppedFile(_ sender: NSDraggingInfo) -> URL? {
        guard !isHidden, presented, !loading, file?.preview == false, window?.attachedSheet == nil,
              let files = sender.draggingPasteboard.readObjects(forClasses: [NSURL.self],
                  options: [.urlReadingFileURLsOnly: true]) as? [URL],
              files.count == 1, let url = files.first, url.isFileURL,
              url.host?.isEmpty != false || url.host == "localhost",
              ["srt","vtt","lrc"].contains(url.pathExtension.lowercased()) else { return nil }
        return url
    }
    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        guard droppedFile(sender) != nil else { return [] }
        dragToken = file?.token
        dropHint.isHidden = false
        return .copy
    }
    override func draggingUpdated(_ sender: NSDraggingInfo) -> NSDragOperation {
        guard let dragToken, file?.token == dragToken, !loading else {
            dropHint.isHidden = true
            return []
        }
        return .copy
    }
    override func draggingExited(_ sender: NSDraggingInfo?) {
        dragToken = nil
        dropHint.isHidden = true
    }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        defer { dropHint.isHidden = true; dragToken = nil }
        guard let token = dragToken, file?.token == token, let url = droppedFile(sender) else { return false }
        load(1, url: url)
        return true
    }

    func start(_ at: Int64, editor: Bool = true) {
        presented = true
        isHidden = !editor
        position = at
        search.stringValue = ""
        following = true
        load(0,-1)
    }
    func end() {
        presented = false
        dragToken = nil
        dropHint.isHidden = true
        revision &+= 1
        task?.cancel()
        task = nil
        file = nil
        activeRow = nil
        loading = false
        matches = []
        table.reloadData()
        isHidden = true
    }
    @objc private func closeReader() { end(); onExit() }
    func find() { window?.makeFirstResponder(search); search.selectText(nil) }

    private func updateControls() {
        let hasData = file?.lines.isEmpty == false
        let preview = file?.preview == true
        let hasSelection = matches.indices.contains(table.selectedRow)
        remove.isEnabled = !loading && hasData && !preview
        scope.isEnabled = !loading && !preview && (file?.tracks ?? 0) > 1
        choose.isEnabled = !loading && file != nil && !preview
        apply.isHidden = !preview
        discard.isHidden = !preview
        apply.isEnabled = !loading
        discard.isEnabled = !loading
        search.isEnabled = hasData && !loading
        if loading || preview { dragToken = nil; dropHint.isHidden = true }
        for b in [earlier,later,reset,follow] { b.isEnabled = hasData && !loading }
        align.isEnabled = !loading && hasSelection
        jump.isEnabled = align.isEnabled && !preview
        tools.isEnabled = jump.isEnabled
        follow.selected = following && hasData
        follow.title = following && hasData ? "正在跟随" : "跟随播放"
    }

    private func load(_ op: Int32, _ arg: Int64 = 0, url: URL? = nil, fixture: Data? = nil) {
        guard !loading, presented else { return }
        let key = op == 0 ? album.key : file?.token ?? ""
        revision &+= 1
        let serial = revision
        if op == 0 { file = nil; rebuild() }
        loading = true
        updateControls()
        notice.stringValue = "正在读取本机字幕…"
        notice.textColor = .secondaryLabelColor
        let shelf = player.shelf
        let token = album.token
        task = Task { [weak self] in
            do {
                let doc = try await shelf.captions(token, key: key, operation: op, arg: arg, file: url, fixture: fixture)
                guard let self, revision == serial, !Task.isCancelled else { return }
                file = doc
                loading = false
                scope.selectItem(at: doc.track == 0 ? 0 : 1)
                let mode = doc.track == 0 ? "整本书" : "第 \(doc.track) 轨"
                let prefix = doc.preview ? "预览，确认后替换副本  ·  " : ""
                notice.stringValue = doc.lines.isEmpty ? "\(mode)  ·  仅在本机保存，不上传到站点" :
                    "\(prefix)\(mode)  ·  \(doc.filename)  ·  \(doc.lines.count) 句  ·  校时 \(doc.shift) ms"
                notice.toolTip = notice.stringValue
                if op != 4 { search.stringValue = ""; following = true }
                rebuild()
                onDocument()
            } catch {
                guard let self, revision == serial, !Task.isCancelled else { return }
                loading = false
                notice.textColor = .systemRed
                notice.stringValue = (error as? ShelfError)?.message ?? "无法读取文件，请重新选择"
                onDocument()
                updateControls()
                if (error as? ShelfError)?.signedOut == true { player.failure(error) }
            }
        }
    }

    @objc private func switchScope() { load(0, Int64(scope.indexOfSelectedItem)) }
    @objc private func pickFile() {
        guard let window, let doc = file else { return }
        let picker = NSOpenPanel()
        picker.allowsMultipleSelection = false
        picker.canChooseDirectories = false
        picker.allowedContentTypes = ["srt", "vtt", "lrc"].compactMap { UTType(filenameExtension: $0) }
        picker.message = "选择不超过 4 MB 的本机字幕文件"
        picker.beginSheetModal(for: window) { [weak self] result in
            guard let self, result == .OK, let url = picker.url,
                  file?.token == doc.token, !isHidden else { return }
            load(1,url: url)
        }
    }
    @objc private func savePreview() { load(2) }
    @objc private func cancelPreview() { load(3) }
    @objc private func less() { if let file { load(4, file.shift-500) } }
    @objc private func more() { if let file { load(4, file.shift+500) } }
    @objc private func resetShift() { load(4,0) }
    @objc private func removeCopy() {
        guard let token = file?.token, confirmChoice("移除当前字幕副本？","保留原文件、音频和书签。","移除",destructive:true),
              token == file?.token else { return }
        load(5)
    }
    private var selected: Transcript.Cue? {
        guard matches.indices.contains(table.selectedRow) else { return nil }
        return file?.lines[matches[table.selectedRow]]
    }
    @objc private func alignHere() { if let cue = selected { load(6,cue.index) } }
    @objc private func hear() {
        guard !loading, let cue = selected, file?.preview == false else { return }
        locating()
        player.command(6,at: cue.start)
    }
    @objc private func cueTools() {
        guard let doc = file, let cue = selected else { return }
        player.detailTools("cue.tools",doc.token,cue.index)
    }

    @objc private func browsing(_ notification: Notification) { following = false; updateControls() }
    @objc private func locating() {
        search.stringValue = ""
        following = true
        rebuild()
    }
    @objc private func changeSize() {
        if size.indexOfSelectedItem >= 0 { player.rememberDisplay(1, size.indexOfSelectedItem) }
        table.rowHeight = CGFloat(size.selectedItem?.tag ?? 17) * 2.8 + 15
        table.reloadData()
        if following { centerActive() }
    }
    func controlTextDidChange(_ notification: Notification) {
        guard !search.isComposing else { return }
        following = search.stringValue.isEmpty
        rebuild()
    }
    private func rebuild() {
        let text = search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        changedByClock = true
        matches = []
        if let file {
            matches = text.isEmpty ? Array(file.lines.indices) :
                file.lines.indices.filter { file.lines[$0].text.localizedCaseInsensitiveContains(text) }
        }
        table.deselectAll(nil)
        table.reloadData()
        empty.isHidden = !matches.isEmpty
        empty.stringValue = file?.lines.isEmpty == false ? "没有匹配的字幕" :
            "边听边读\n\n拖入一份本机 SRT、WebVTT 或 LRC 文件，或点「导入字幕」。\n每份不超过 4 MB，预览后确认保存。"
        activeRow = nil
        changedByClock = false
        if !matches.isEmpty { table.scrollRowToVisible(0) }
        updateControls()
        if !loading { update(position) }
    }
    private func centerActive() {
        guard let row = activeRow, matches.indices.contains(row) else { return }
        changedByClock = true
        table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
        let y = table.rect(ofRow: row).midY - scroll.contentView.bounds.height/2
        scroll.contentView.scroll(to: NSPoint(x:0,y:max(0,y)))
        scroll.reflectScrolledClipView(scroll.contentView)
        changedByClock = false
    }
    func tableViewSelectionDidChange(_ notification: Notification) {
        scroll.markSelection()
        if !changedByClock && table.selectedRow >= 0 { following = false }
        updateControls()
    }

    func update(_ at: Int64, detectTrack: Bool = false) {
        position = at
        guard presented, !loading, let file else { return }
        if detectTrack, file.track != 0, at < file.origin || at >= file.limit {
            search.stringValue = ""
            following = true
            load(0,1)
            return
        }
        guard !isHidden else { return }
        let next = file.line(at).flatMap { line -> Int? in
            if matches.count == file.lines.count { return line }
            return matches.firstIndex(of: line)
        }
        if next == activeRow { return }
        let redraw = [activeRow, next].compactMap { $0 }
        activeRow = next
        table.reloadData(forRowIndexes: IndexSet(redraw), columnIndexes: IndexSet(integer: 0))
        if following { centerActive() }
    }
    func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
        ListeningRow()
    }
    func numberOfRows(in tableView: NSTableView) -> Int { matches.count }
    func tableView(_ tableView: NSTableView, viewFor column: NSTableColumn?, row: Int) -> NSView? {
        guard let file, matches.indices.contains(row) else { return nil }
        let key = NSUserInterfaceItemIdentifier("cue")
        let cell = table.makeView(withIdentifier:key,owner:self) as? ChapterCell ?? ChapterCell(key:key)
        let cue = file.lines[matches[row]]
        let current = row == activeRow
        cell.name.stringValue = cue.text
        cell.name.font = .systemFont(ofSize: CGFloat(size.selectedItem?.tag ?? 17), weight: current ? .semibold : .regular)
        cell.name.maximumNumberOfLines = 2
        cell.name.textColor = current ? Palette.accent : Palette.ink
        cell.name.toolTip = cue.text
        cell.time.stringValue = timestamp(cue.start)
        cell.time.toolTip = preciseTime(cue.start) + " – " + preciseTime(cue.end)
        return cell
    }

    func preview() async {
        for _ in 0..<120 where loading { try? await Task.sleep(nanoseconds: 20_000_000) }
        guard file != nil else { exit(109) }
        let sample = """
        1
        00:00:00,000 --> 00:00:03,200
        清晨，第一束光越过松林。

        2
        00:00:03,200 --> 00:00:04,950
        听得见远处的海浪，也听得见风。

        3
        00:00:05,000 --> 00:00:06,800
        草叶上还挂着露水。

        4
        00:00:07,000 --> 00:00:08,850
        沿着小路，我们又回到了岸边。

        5
        00:00:08,900 --> 00:00:10,500
        远处一艘小船转过岬角。

        6
        00:00:10,700 --> 00:00:12,900
        潮水渐渐退去，沙滩上留下了一串脚印。

        7
        00:00:13,000 --> 00:00:14,200
        海鸥在头顶盘旋，云影从岩石上滑过，沿着海岸越走越远。

        8
        00:00:14,300 --> 00:00:15,900
        新的一天，就这样开始了。
        """
        load(1,fixture:Data(sample.utf8))
        for _ in 0..<120 where loading { try? await Task.sleep(nanoseconds: 20_000_000) }
        guard file?.preview == true, matches.count == 8 else { exit(110) }
        savePreview()
        for _ in 0..<120 where loading { try? await Task.sleep(nanoseconds: 20_000_000) }
        guard file?.preview == false, matches.count == 8 else { exit(111) }
        await withCheckedContinuation { done in snapshot(window,"captions") { done.resume() } }
    }
}
