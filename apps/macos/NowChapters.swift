import AppKit
import QuartzCore

/// The transport can belong to a different book from the open detail page.
@MainActor
final class NowChapters: NSObject, NSSearchFieldDelegate, NSPopoverDelegate {
    private let player: PlaybackController
    private let popup = NSPopover()
    private let search = NSSearchField()
    private let title = NSTextField(labelWithString: "")
    private let progress = NSTextField(labelWithString: "")
    private let counter = NSTextField(labelWithString: "")
    private let cover = CoverArt()
    private let rows = (0..<6).map { _ in ChapterChoice(title: "", target: nil, action: nil, height: 40) }
    private let previous = DeskButton(title: "", target: nil, action: nil, kind: .round, glyph: "chevron-left")
    private let next = DeskButton(title: "", target: nil, action: nil, kind: .round, glyph: "chevron-right")
    private let empty = NSTextField(labelWithString: "没有匹配章节")
    private var token: UUID?
    private var matches: [Int] = []
    private var page = 0
    private var current = -1
    private var following = true

    init(_ player: PlaybackController) {
        self.player = player
        super.init()
        popup.delegate = self
        popup.behavior = .transient
        title.font = .systemFont(ofSize: 17,weight: .bold)
        title.textColor = Palette.ink
        for item in [progress,counter,empty] {
            item.font = .systemFont(ofSize: 13)
            item.textColor = Palette.secondary
        }
        for item in [title,progress,counter] { item.lineBreakMode = .byTruncatingTail }
        empty.alignment = .center
        search.controlSize = .large
        search.delegate = self
        for button in [previous,next] {
            button.target = self
            button.action = #selector(turn(_:))
            button.toolTip = button === previous ? "上一页" : "下一页"
            button.setAccessibilityLabel(button.toolTip)
        }
        for row in rows {
            row.target = self
            row.action = #selector(select(_:))
            row.iconOnly = true
            row.move = { [weak self] child, direction in self?.move(child, direction) }
        }
    }

    func show(from button: NSButton) {
        if popup.isShown { dismiss(); return }
        guard player.active, let album = player.album, !album.chapters.isEmpty, player.queue.total == 0 else { return }
        token = album.token
        title.stringValue = album.title
        title.toolTip = album.title
        cover.image = player.artwork
        let count = min(rows.count,album.chapters.count)
        let height = CGFloat(175 + 43*count)
        let canvas = NSView(frame: NSRect(x: 0, y: 0, width: 380, height: height))
        let find = EntryField(search,name: "搜索正在收听的章节",hint: "搜章名、序号或范围")
        let locate = DeskButton(title: "定位",target: self,action: #selector(reset),
                                kind: .soft,glyph: "audio-lines",height: 34)
        locate.inset = 10
        locate.toolTip = "清除搜索，回到正在收听的章节"
        func place(_ view: NSView, _ x: CGFloat, _ y: CGFloat, _ width: CGFloat, _ h: CGFloat) {
            canvas.addSubview(view)
            view.frame = NSRect(x: x,y: height-y-h,width: width,height: h)
        }
        place(cover,18,15,48,60)
        place(title,80,21,282,23)
        place(progress,80,49,282,19)
        place(find,16,86,263,37)
        place(locate,287,87,76,35)
        for (index,row) in rows.enumerated() where index < count {
            place(row,14,130+CGFloat(index*43),352,40)
        }
        place(empty,14,140,352,22)
        place(counter,20,height-36,259,20)
        place(previous,293,height-44,34,34)
        place(next,332,height-44,34,34)
        reset()
        GlassSheet.show(popup, body:canvas, from:button)
        canvas.window?.makeFirstResponder(search)
    }

    func dismiss() { popup.close() }
    func popoverDidClose(_ notification: Notification) {
        token = nil
        cover.image = nil
        matches.removeAll()
        search.stringValue = ""
        title.stringValue = ""
        title.toolTip = nil
        progress.stringValue = ""
        for item in rows { item.clear() }
    }
    func refresh(_ index: Int) {
        guard popup.isShown else { return }
        guard player.active, player.album?.token == token, player.queue.total == 0 else { dismiss(); return }
        if current != index {
            current = index
            if following { page = max(0,current)/rows.count }
            render()
        }
    }
    @objc private func reset() {
        search.stringValue = ""
        following = true
        filter()
    }
    func controlTextDidChange(_ notification: Notification) {
        if search.isComposing { return }
        filter()
    }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        guard !textView.hasMarkedText() else { return false }
        switch commandSelector {
        case #selector(NSResponder.cancelOperation(_:)): dismiss()
        case #selector(NSResponder.moveDown(_:)):
            if !rows[0].isHidden { search.window?.makeFirstResponder(rows[0]) }
        case #selector(NSResponder.insertNewline(_:)):
            if !rows[0].isHidden { select(rows[0]) }
        default: return false
        }
        return true
    }

    private func filter() {
        guard let book = player.album, book.token == token else { dismiss(); return }
        let query = String(search.stringValue.prefix(120)).trimmingCharacters(in: .whitespacesAndNewlines)
        current = book.chapterIndex(at: player.transportPosition) ?? -1
        following = query.isEmpty
        matches = query.isEmpty ? Array(book.chapters.indices) : query.withCString { text in
            book.chapters.indices.filter { aud_chapter_matches(UInt32($0+1),book.chapters[$0].name,text) == 1 }
        }
        page = following ? max(0,current)/rows.count : 0
        render()
    }

    private func render() {
        guard let book = player.album, book.token == token else { dismiss(); return }
        let count = book.chapters.count
        progress.stringValue = "章节目录   ·   \(max(1,current+1)) / \(count) 章"
        let pages = max(1,(matches.count+rows.count-1)/rows.count)
        page = max(0,min(page,pages-1))
        previous.isEnabled = page > 0
        next.isEnabled = page+1 < pages
        previous.isHidden = pages <= 1
        next.isHidden = pages <= 1
        counter.stringValue = pages > 1 ? "匹配 \(matches.count) 章   ·   \(page+1) / \(pages) 页" :
            (player.status.state == 3 ? "选章后保持暂停" : "点选章节直接定位")
        empty.isHidden = !matches.isEmpty
        for (n,view) in rows.enumerated() {
            let offset = page * rows.count + n
            view.isHidden = !matches.indices.contains(offset)
            if view.isHidden { continue }
            let i = matches[offset]
            view.set(book.chapters[i], number: i, active: i == current)
        }
    }

    @objc private func turn(_ sender: NSButton) {
        following = false
        page += sender === previous ? -1 : 1
        render()
    }
    private func move(_ sender: NSButton, _ delta: Int) {
        guard let n = rows.firstIndex(where: { $0 === sender }) else { return }
        let index = page * rows.count + n + delta
        if index < 0 { search.window?.makeFirstResponder(search); return }
        guard matches.indices.contains(index) else { return }
        following = false
        page = index / rows.count
        render()
        search.window?.makeFirstResponder(rows[index % rows.count])
    }
    @objc private func select(_ sender: NSButton) {
        guard !sender.isHidden, let book = player.album, book.token == token, player.active,
              player.queue.total == 0, book.chapters.indices.contains(sender.tag) else { dismiss(); return }
        let index = UInt32(sender.tag)
        dismiss()
        player.choosePlayingChapter(book, index)
    }

    func preview(from button: NSButton, name: String) async {
        show(from: button)
        await withCheckedContinuation { done in
            snapshot(popup.contentViewController?.view.window, name) { done.resume() }
        }
        search.stringValue = "2"
        filter()
        guard matches == [1] else { exit(119) }
        dismiss()
    }
}

private final class ChapterChoice: DeskButton {
    var move: (NSButton,Int) -> Void = { _,_ in }
    private var time = ""
    override var acceptsFirstResponder: Bool { true }
    override func keyDown(with event: NSEvent) {
        switch event.keyCode {
        case 125: move(self,1)
        case 126: move(self,-1)
        case 36,76: performClick(nil)
        default: super.keyDown(with: event)
        }
    }
    func clear() {
        title = ""
        time = ""
        toolTip = nil
        setAccessibilityLabel("")
    }
    func set(_ chapter: Chapter, number: Int, active: Bool) {
        tag = number
        title = chapter.name
        selected = active
        time = timestamp(chapter.end - chapter.offset)
        toolTip = "第 \(number+1) 章  \(title)  ·  时长 \(time)"
        setAccessibilityLabel(toolTip)
        needsDisplay = true
    }
    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        let ink = selected || hovering ? Palette.accent : Palette.ink
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingTail
        if selected, let glyph = Artwork.icon("audio-lines",16) {
            Artwork.draw(glyph, rect: NSRect(x: 14, y: 12,width: 16,height: 16), color: ink)
        } else {
            ("\(tag+1)" as NSString).draw(in: NSRect(x: 10,y: 12,width: 35,height: 18),
                withAttributes: [.font: NSFont.monospacedDigitSystemFont(ofSize: 12, weight: .regular),.foregroundColor: Palette.secondary])
        }
        (title as NSString).draw(in: NSRect(x: 45,y: 11,width: bounds.width-134,height: 21),
            withAttributes: [.font: NSFont.systemFont(ofSize: 14,weight: .medium),.foregroundColor: ink,.paragraphStyle: style])
        (time as NSString).draw(in: NSRect(x: bounds.width-77,y: 12,width: 73,height: 18),
            withAttributes: [.font: NSFont.monospacedDigitSystemFont(ofSize: 12,weight: .regular),.foregroundColor: Palette.secondary])
    }
}

/// Secondary click opens a native menu without exposing the text of any
/// note. Reading a book in another view must never replace this target.
@MainActor
final class BookmarkButton: DeskButton {
    private weak var playback: PlaybackController?
    private struct Choice {
        let token: UUID
        let start, end, at: Int64
    }

    func bind(_ player: PlaybackController) {
        playback = player
        let hint = "点击添加书签 (⌘⌥B)，右键回听附近的书签"
        toolTip = hint
        setAccessibilityHelp(hint)
        setAccessibilityLabel("在播放处加书签")
        wantsLayer = true
    }

    func reflect(_ active: Bool) {
        let marked: Bool
        if active, let player = playback {
            let at = player.transportPosition
            marked = player.pins.contains { $0 >= player.transportStart && $0 < player.transportEnd && abs($0-at) < 650 }
        } else { marked = false }
        guard selected != marked else { return }
        selected = marked
        glyph = marked ? "bookmark-fill" : "bookmark"
        layer?.removeAnimation(forKey:"audnext.pin")
        if marked, Glass.moves, window != nil, !isHiddenOrHasHiddenAncestor {
            let bounce = CAKeyframeAnimation(keyPath:"transform.translation.y")
            bounce.values = [0, -2.8, 0.65, 0]
            bounce.keyTimes = [0,0.32,0.72,1]
            bounce.duration = 0.27
            bounce.calculationMode = .cubic
            layer?.add(bounce, forKey:"audnext.pin")
        }
    }

    override func menu(for event: NSEvent) -> NSMenu? { nearby() }

    func nearby() -> NSMenu? {
        guard isEnabled, let player = playback, player.active, let book = player.album else { return nil }
        let menu = NSMenu()
        menu.autoenablesItems = false
        let start = player.transportStart, end = player.transportEnd
        let pins = player.pins.filter { $0 >= start && $0 < end }
        let current = player.transportPosition
        let first = pins.firstIndex { $0 >= current } ?? pins.count
        let lower = max(0,min(first-3,pins.count-6))
        let label = pins.isEmpty ? "还没有书签，点击书签按钮添加" : "回听附近的书签"
        menu.addItem(withTitle:label, action:nil, keyEquivalent:"").isEnabled = false
        if !pins.isEmpty { menu.addItem(.separator()) }
        for at in pins.dropFirst(lower).prefix(6) {
            let chapter = book.chapterIndex(at:at).map { book.chapters[$0].name } ?? ""
            let name = chapter.replacingOccurrences(of:"\n",with:" ")
            let short = name.count > 20 ? String(name.prefix(19)) + "…" : name
            let clock = timestamp(at-start) + String(format:".%03lld",(at-start)%1000)
            let row = menu.addItem(withTitle:short.isEmpty ? clock : clock+"   "+short,
                                   action:#selector(replay(_:)), keyEquivalent:"")
            row.target = self
            row.representedObject = Choice(token:book.token,start:start,end:end,at:at)
            row.toolTip = name
            if abs(current-at) < 650 { row.state = .on }
        }
        return menu
    }

    @objc private func replay(_ item: NSMenuItem) {
        guard isEnabled, let player = playback, player.active, !isHiddenOrHasHiddenAncestor,
              let choice = item.representedObject as? Choice, player.album?.token == choice.token,
              player.transportStart == choice.start, player.transportEnd == choice.end,
              player.pins.contains(choice.at) else { return }
        player.seek(choice.at)
    }
}
