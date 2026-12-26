import AppKit

/// Keep original indices through searches, grouping and reverse sorting.
/// Playback may update the active marker while the reader browses another group.
@MainActor
final class ChapterBrowser: NSObject, NSSearchFieldDelegate {
    let heading = NSTextField(labelWithString: "")
    let search = NSSearchField()
    let tools = NSStackView()
    let jump = NSButton(title: "跳转", target: nil, action: nil)
    let locate = NSButton(title: "定位", target: nil, action: nil)
    private let group = NSPopUpButton(frame: .zero, pullsDown: false)
    private let reverse = NSButton(title: "倒序", target: nil, action: nil)
    private let source: [Chapter]
    private let count = 100
    private var results: [Int] = []
    private(set) var visible: [Int] = []
    private var follow = true
    private var searchWidth: NSLayoutConstraint!
    private var current = -1
    var changed: (Int?) -> Void = { _ in }

    init(_ source: [Chapter]) {
        self.source = source
        super.init()
        heading.font = .systemFont(ofSize: 15, weight: .semibold)
        heading.lineBreakMode = .byTruncatingTail
        heading.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        searchWidth = search.widthAnchor.constraint(equalToConstant: 206)
        searchWidth.isActive = true
        search.placeholderString = "搜章名、序号或范围"
        search.toolTip = "输入标题、序号或范围，如 1,5-12"
        search.setAccessibilityLabel("搜索章节")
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
        for view: NSView in [search, group, reverse, locate, jump] {
            tools.addArrangedSubview(view)
        }
        tools.spacing = 6
        filter()
    }

    func smallWidth(_ narrow: Bool) {
        searchWidth.constant = narrow ? 150 : 206
    }

    func controlTextDidChange(_ notification: Notification) { filter() }
    @objc private func filter() {
        let query = String(search.stringValue.prefix(120)).trimmingCharacters(in: .whitespacesAndNewlines)
        if query.isEmpty {
            results = Array(source.indices)
        } else {
            results = query.withCString { text in
                source.indices.filter { aud_chapter_matches(UInt32($0+1), source[$0].name, text) == 1 }
            }
        }
        if reverse.state == .on { results.reverse() }
        follow = query.isEmpty
        heading.stringValue = results.isEmpty ? (follow ? "暂无章节" : "没有匹配章节") :
            (follow ? "目录" : "匹配") + "  ·  \(results.count) 章"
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
