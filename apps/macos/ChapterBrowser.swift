import AppKit

/// Keep original indices through searches, grouping and reverse sorting.
/// Playback may update the active marker while the reader browses another group.
@MainActor
final class ChapterBrowser: NSObject, NSSearchFieldDelegate {
    let heading = NSTextField(labelWithString: "")
    let search = NSSearchField()
    let tools = NSStackView()
    let jump = DeskButton(title: "跳转", target: nil, action: nil, glyph: "clock")
    let locate = DeskButton(title: "定位", target: nil, action: nil, glyph: "audio-lines")
    private let group = NSPopUpButton(frame: .zero, pullsDown: false)
    private let reverse = DeskButton(title: "倒序", target: nil, action: nil, glyph: "arrow-up-down")
    private let source: [Chapter]
    private let duration: Int64
    private let count = 100
    private var results: [Int] = []
    private(set) var visible: [Int] = []
    private var follow = true
    private var searchWidth: NSLayoutConstraint!
    private var current = -1
    var changed: (Int?) -> Void = { _ in }

    init(_ source: [Chapter], duration: Int64) {
        self.source = source
        self.duration = duration
        super.init()
        heading.font = .systemFont(ofSize: 13, weight: .medium)
        heading.textColor = Palette.secondary
        heading.lineBreakMode = .byTruncatingTail
        heading.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        search.controlSize = .large
        let finder = EntryField(search, name: "搜索章节", hint: "搜章名、序号或范围")
        searchWidth = finder.widthAnchor.constraint(greaterThanOrEqualToConstant: 160)
        searchWidth.priority = .defaultHigh
        searchWidth.isActive = true
        finder.setContentHuggingPriority(.defaultLow, for: .horizontal)
        finder.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        search.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        search.toolTip = "输入标题、序号或范围，如 1,5-12"
        search.delegate = self
        reverse.setButtonType(.pushOnPushOff)
        reverse.target = self
        reverse.action = #selector(filter)
        reverse.toolTip = "切换目录顺序"
        group.setAccessibilityLabel("选择目录分组")
        group.target = self
        group.action = #selector(changeGroup)
        locate.target = self
        locate.action = #selector(locateCurrent)
        locate.toolTip = "定位到正在播放的章节"
        jump.toolTip = "跳到指定时间"
        for button in [reverse,locate,jump] {
            button.inset = 8
            button.iconSize = 15
            button.setAccessibilityLabel(button.title + "章节")
            button.setContentHuggingPriority(.required, for: .horizontal)
        }
        group.setContentHuggingPriority(.required, for: .horizontal)
        for view: NSView in [finder, group, reverse, locate, jump] {
            tools.addArrangedSubview(view)
        }
        tools.spacing = 6
        filter()
    }

    func smallWidth(_ narrow: Bool) {
        searchWidth.constant = narrow ? 115 : 160
        for button in [reverse,locate,jump] { button.iconOnly = narrow }
    }

    func controlTextDidChange(_ notification: Notification) {
        if !search.isComposing { filter() }
    }
    @objc private func filter() {
        let query = String(search.stringValue.prefix(120)).trimmingCharacters(in: .whitespacesAndNewlines)
        if query.isEmpty {
            results = Array(source.indices)
        } else {
            results = query.withCString { text in
                source.indices.filter { aud_chapter_matches(UInt32($0+1), source[$0].name, text) == 1 }
            }
        }
        reverse.selected = reverse.state == .on
        if reverse.selected { results.reverse() }
        follow = query.isEmpty
        var label = results.isEmpty ? (follow ? "未分章" : "没有匹配章节") :
            (follow ? "共 " : "匹配 ") + "\(results.count) 章"
        if follow && duration > 0 {
            let time = timestamp(duration)
            label += "  ·  " + (duration < 3_600_000 ? String(time.dropFirst(3)):time)
        }
        heading.stringValue = label
        heading.toolTip = label
        group.removeAllItems()
        group.isHidden = results.count <= count
        if !group.isHidden {
            for i in stride(from: 0, to: results.count, by: count) {
                let end = min(results.count, i+count)-1
                group.addItem(withTitle: "\(results[i]+1) – \(results[end]+1)")
            }
        }
        let offset = follow ? results.firstIndex(of: current) : nil
        display((offset ?? 0) / count, select: offset)
    }

    @objc private func changeGroup() {
        guard group.indexOfSelectedItem >= 0 else { return }
        follow = false
        display(group.indexOfSelectedItem, select: nil)
    }

    @objc func locateCurrent() {
        search.stringValue = ""
        filter()
    }

    func update(_ index: Int) {
        current = index
        locate.isEnabled = source.indices.contains(index)
        guard follow, locate.isEnabled, let i = results.firstIndex(of: index) else { return }
        display(i / count, select: i)
    }

    func choose() { follow = search.stringValue.isEmpty }

    private func display(_ page: Int, select: Int?) {
        visible = Array(results.dropFirst(page * count).prefix(count))
        if !group.isHidden { group.selectItem(at: page) }
        changed(select.map { $0 % count })
    }
}

@MainActor
func requestTime(_ position: Int64, duration: Int64) -> Int64? {
    let dialog = NSAlert()
    dialog.messageText = "跳到指定时间"
    dialog.informativeText = "输入秒数、分:秒或时:分:秒，可精确到毫秒。全长 \(preciseTime(duration))"
    dialog.addButton(withTitle: "跳转")
    dialog.addButton(withTitle: "取消")
    let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 290, height: 28))
    field.font = .monospacedDigitSystemFont(ofSize: 14, weight: .medium)
    field.stringValue = preciseTime(position)
    field.setAccessibilityLabel("整书时间")
    dialog.accessoryView = field
    dialog.window.initialFirstResponder = field
    while dialog.runModal() == .alertFirstButtonReturn {
        let at = aud_parse_timestamp(field.stringValue)
        if at >= 0, at < duration { return at }
        dialog.informativeText = "请输入 0 至 \(preciseTime(duration)) 之间的时间，不含终点。"
        field.selectText(nil)
    }
    return nil
}

@MainActor
final class ChapterRowCell: NSTableCellView {
    static let key = NSUserInterfaceItemIdentifier("ChapterRow")
    private let number = DeskButton(title: "", target: nil, action: nil, kind: .round)
    private let name = NSTextField(labelWithString: "")
    private let time = NSTextField(labelWithString: "")
    private let extra = DeskButton(title: "", target: nil, action: nil, kind: .round, glyph: "more-horizontal")
    private let meter = DownloadMeter()
    private var active = false
    private var inside = false
    var selectChapter: (Bool) -> Void = { _ in }
    override var isFlipped: Bool { true }

    override init(frame: NSRect) {
        super.init(frame: frame)
        identifier = Self.key
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.inVisibleRect,.activeInKeyWindow,.mouseEnteredAndExited],
                                       owner: self, userInfo: nil))
        number.target = self
        number.action = #selector(start)
        number.font = .monospacedDigitSystemFont(ofSize: 12, weight: .medium)
        number.iconSize = 16
        extra.target = self
        extra.action = #selector(options)
        name.lineBreakMode = .byTruncatingTail
        time.textColor = Palette.secondary
        time.alignment = .right
        for view: NSView in [number,name,time,extra,meter] { addSubview(view) }
    }
    required init?(coder: NSCoder) { return nil }

    override func layout() {
        super.layout()
        let y = bounds.midY, w = bounds.width
        number.frame = NSRect(x: 4, y: y-18, width: 39, height: 36)
        extra.frame = NSRect(x: w-40, y: y-17, width: 34, height: 34)
        time.frame = NSRect(x: w-135, y: y-9, width: 85, height: 20)
        let height = ceil(name.font?.pointSize ?? 14)+6
        name.frame = NSRect(x: 51, y: y-height/2-(active ? 3 : 0), width: max(10,w-193), height: height)
        meter.frame = NSRect(x: 52, y: y+12, width: max(10,w-194), height: 2)
    }

    func show(_ chapter: Chapter, index: Int, playing: Bool, position: Int64, enabled: Bool, hasTools: Bool) {
        active = playing
        number.title = String(index+1)
        number.toolTip = "从章首播放 · " + chapter.name
        number.setAccessibilityLabel(number.toolTip)
        number.isEnabled = enabled
        extra.isHidden = !hasTools
        extra.toolTip = "章节操作 · " + chapter.name
        extra.setAccessibilityLabel(extra.toolTip)
        name.font = .systemFont(ofSize: ReadingStyle.text(15),weight: active ? .semibold : .medium)
        name.stringValue = chapter.name
        name.textColor = active ? Palette.accent : Palette.ink
        name.toolTip = chapter.name
        time.font = .monospacedDigitSystemFont(ofSize: ReadingStyle.text(12), weight: .regular)
        let length = max(0,chapter.end-chapter.offset)
        time.stringValue = length < 3_600_000 ? String(timestamp(length).dropFirst(3)) : timestamp(length)
        time.toolTip = "起点 " + timestamp(chapter.offset) + "  ·  时长 " + timestamp(length)
        meter.isHidden = !playing
        if playing { update(position, in: chapter) }
        needsLayout = true
        reveal()
    }
    func update(_ position: Int64, in chapter: Chapter) {
        meter.fraction = CGFloat(min(chapter.end,max(chapter.offset,position))-chapter.offset) /
                         CGFloat(max(1,chapter.end-chapter.offset))
    }
    private func reveal() {
        let hover = inside && number.isEnabled
        number.glyph = hover ? "play-fill" : active ? "audio-lines" : nil
        number.iconOnly = active || hover
        number.iconInk = active || hover ? Palette.accent : nil
    }
    override func mouseEntered(with event: NSEvent) { inside = true; reveal() }
    override func mouseExited(with event: NSEvent) { inside = false; reveal() }
    @objc private func start() { selectChapter(false) }
    @objc private func options() { selectChapter(true) }
}
