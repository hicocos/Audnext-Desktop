import AppKit

/// Match against the unabridged source. NSString and AppKit both address
/// UTF-16 so an emoji or a composed initial cannot shift the highlight.
private func highlights(_ text: String, _ word: String) -> [NSRange] {
    guard !word.isEmpty else { return [] }
    let full = text as NSString
    var start = 0
    var ranges = [NSRange]()
    while start < full.length && ranges.count < 32 {
        let range = full.range(of:word, options:.caseInsensitive,
                               range:NSRange(location:start,length:full.length-start))
        guard range.location != NSNotFound, range.length > 0 else { break }
        ranges.append(range)
        start = NSMaxRange(range)
    }
    return ranges
}

/// The handle stays in the same card. Opening a long note is a local
/// disclosure, so selection and scroll state never round-trip to the service.
@MainActor
private final class NoteDisclosure: DeskButton {
    weak var text: NSTextField?
    private var open = false
    init(_ line: NSTextField) {
        text = line
        super.init(title:"展开全文",target:nil,action:nil,kind:.link,height:21,size:12)
        target = self
        action = #selector(change)
        inset = 0
        setAccessibilityLabel(title)
    }
    required init?(coder: NSCoder) { return nil }

    @objc private func change() {
        guard let text else { return }
        open.toggle()
        text.maximumNumberOfLines = open ? 0 : 3
        text.invalidateIntrinsicContentSize()
        title = open ? "收起" : "展开全文"
        setAccessibilityLabel(title)
        invalidateIntrinsicContentSize()
        NSAccessibility.post(element:text,notification:.layoutChanged)
    }
}

extension PanelBoard {
    func buildReading(_ data: PanelData, _ reading: ReadingSummary, in list: NSStackView, previous: Int64?) {
        list.spacing = 9
        let header = card(7)
        seal.stationery = reading.notes ? 1 : 0
        seal.setAccessibilityElement(false)
        seal.widthAnchor.constraint(equalToConstant:80).isActive = true
        seal.heightAnchor.constraint(equalToConstant:64).isActive = true
        header.addArrangedSubview(seal)
        header.heightAnchor.constraint(greaterThanOrEqualToConstant:76).isActive = true

        let actions = NSStackView()
        actions.orientation = .horizontal
        actions.spacing = 6
        for tone in ["main","side"] {
            for c in data.actions where c.tone == tone {
                let button = key([c],c.label,c.icon,tone == "main" ? .primary : .soft)
                actions.addArrangedSubview(button)
            }
        }
        let pages = data.actions.filter { $0.icon?.hasPrefix("chevron-") == true }
        let extras = data.actions.filter {
            !["main","side","utility","tab","activeTab","search","legacy"].contains($0.tone ?? "") &&
            $0.icon?.hasPrefix("chevron-") != true
        }
        if !extras.isEmpty {
            actions.addArrangedSubview(key(extras,"","more-horizontal",.soft,help:"更多操作"))
        }
        let width = 490 - (actions.arrangedSubviews.isEmpty ? 0 : actions.fittingSize.width + 12)
        let headline = label(reading.headline,width,18,bold:true)
        let caption = label(reading.caption,width,13)
        let text = stack([headline,caption])
        text.spacing = 6
        header.addArrangedSubview(text)
        if !actions.arrangedSubviews.isEmpty { header.addArrangedSubview(actions) }
        list.addArrangedSubview(header)
        addToolbar(data.actions,previous:previous,to:list,reading:reading)
        if data.rows.isEmpty {
            let empty = card(26)
            empty.orientation = .vertical
            empty.alignment = .centerX
            empty.spacing = 9
            for (n,value) in [reading.empty,reading.guidance].enumerated() {
                let line = label(value,578,n == 0 ? 17 : 13,bold:n == 0)
                line.alignment = .center
                empty.addArrangedSubview(line)
            }
            if let reset = extras.first(where:{ ["notebook.reset","list.reset","marks.filter"].contains($0.action) }) {
                empty.addArrangedSubview(key([reset],reset.label,reset.icon,.soft))
            }
            list.addArrangedSubview(empty)
        }
        for item in data.rows { readingCard(item,reading,in:list) }
        if !pages.isEmpty {
            let nav = NSStackView(views:[label(reading.location,390,13)])
            for c in pages { nav.addArrangedSubview(key([c],c.label,c.icon,.soft)) }
            list.addArrangedSubview(nav)
        }
    }

    private func readingCard(_ item: PanelEntry, _ reading: ReadingSummary, in list: NSStackView) {
        guard let paper = item.paper else { return }
        let row = card(reading.kind == "pick" ? 8 : 11)
        row.highlighted = item.flags == 1
        let fragment = ["notebook","select","marks","compare"].contains(reading.kind)
        let index = !fragment && !paper.number.isEmpty
        var width: CGFloat = 582
        if index {
            let digits = CGFloat(max(2,paper.number.count)) * 9 + 4
            if let move = item.actions.first(where:{ $0.tone == "move" && $0.action == "list.move" }) {
                let handle = ListHandle(self, row:row, command:move, number:paper.number)
                handle.widthAnchor.constraint(equalToConstant:digits+8).isActive = true
                handle.heightAnchor.constraint(equalToConstant:51).isActive = true
                handles.append(handle)
                row.addArrangedSubview(handle)
                width -= digits + 8 + row.spacing
            } else {
                let number = label(paper.number,digits,13,bold:true)
                number.font = .monospacedDigitSystemFont(ofSize:13,weight:.semibold)
                number.alignment = .center
                number.textColor = item.flags == 1 ? Palette.accent : Palette.hint
                row.addArrangedSubview(number)
                width -= digits + row.spacing
            }
        }
        if reading.kind != "pick" {
            let image = NSImageView()
            image.imageScaling = .scaleProportionallyUpOrDown
            image.setAccessibilityElement(false)
            image.widthAnchor.constraint(equalToConstant:48).isActive = true
            image.heightAnchor.constraint(equalToConstant:60).isActive = true
            image.wantsLayer = true
            image.layer?.cornerRadius = 7
            image.layer?.masksToBounds = true
            if let bytes = item.cover, let cover = NSImage(data:bytes) {
                image.image = cover
            } else if let print = GlassScene.bookplate(item.key) {
                image.image = NSImage(cgImage:print,size:NSSize(width:48,height:60))
            } else {
                image.image = Artwork.icon(reading.notes ? "bookmark" : "playlist",25)
                image.contentTintColor = Palette.accent
            }
            if paper.cover.hasPrefix("reading/") { artwork.append((paper.cover,image)) }
            row.addArrangedSubview(image)
            width -= 48 + row.spacing
        }

        let actions = NSStackView()
        actions.spacing = 5
        actions.orientation = .horizontal
        for tone in ["primary","side","quick"] {
            for c in item.actions where c.tone == tone {
                let timed = c.action == "notebook.play" || c.action == "exact"
                let title = tone == "quick" ? "" : timed ? paper.number : c.label
                let kind: DeskButton.Kind = tone == "primary" ? .primary : tone == "quick" ? .quietOnCard : .soft
                let name = "\(c.label) · \(item.title)" + (timed ? " · " + paper.number : "")
                let button = key([c],title,c.icon,kind,help:name)
                if firstResult == nil { firstResult = button }
                actions.addArrangedSubview(button)
            }
        }
        let extra = item.actions.filter { !["primary","side","quick"].contains($0.tone ?? "") }
        if !extra.isEmpty {
            let more = key(extra,"","more-horizontal",.quietOnCard,help:"管理「\(item.title)」")
            if firstResult == nil { firstResult = more }
            actions.addArrangedSubview(more)
        }
        if !actions.arrangedSubviews.isEmpty { width -= actions.fittingSize.width + row.spacing }
        let badgeWidth = paper.badge.isEmpty ? 0 : min(119,CGFloat(paper.badge.count) * 13 + 6)
        let heading = label(item.title,width - (badgeWidth == 0 ? 0 : badgeWidth + 9),15,bold:true)
        heading.displayMatches(item.title,ranges:highlights(item.title,reading.query))
        let line = NSStackView(views:[heading])
        line.spacing = 9
        if badgeWidth > 0 {
            let badge = label(paper.badge,badgeWidth,12,bold:true)
            badge.textColor = paper.warning ? Palette.danger : Palette.accent
            badge.alignment = .right
            line.addArrangedSubview(badge)
        }
        let body = stack([line])
        var info = item.info
        if fragment && item.actions.contains(where:{ $0.action == "notebook.play" }) &&
           info.hasPrefix(paper.number + "  ·  ") {
            info = String(info.dropFirst(paper.number.count + 5))
        } else if fragment && reading.kind == "marks" && !item.actions.contains(where:{ $0.action == "exact" }) {
            info = paper.number + "  ·  " + info
        }
        let meta = label(info,width,12)
        meta.displayMatches(info,ranges:highlights(info,reading.query))
        if fragment && !item.detail.isEmpty {
            let note = NSTextField(wrappingLabelWithString:item.detail)
            note.maximumNumberOfLines = 3
            note.font = .systemFont(ofSize:14)
            note.textColor = Palette.ink
            note.preferredMaxLayoutWidth = width
            note.widthAnchor.constraint(equalToConstant:width).isActive = true
            let rich = NSMutableAttributedString(string:item.detail,attributes:[
                .font: NSFont.systemFont(ofSize:14), .foregroundColor: Palette.ink])
            if !NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast {
                for range in highlights(item.detail,reading.query) {
                    rich.addAttributes([.backgroundColor:Palette.matchPaper,.foregroundColor:Palette.matchInk],range:range)
                }
            }
            note.attributedStringValue = rich
            note.setContentCompressionResistancePriority(.required,for:.vertical)
            body.addArrangedSubview(note)
            if rich.boundingRect(with:NSSize(width:width-5,height:100000),
                                 options:[.usesLineFragmentOrigin,.usesFontLeading]).height > 49 {
                body.addArrangedSubview(NoteDisclosure(note))
            }
        }
        body.addArrangedSubview(meta)
        if !fragment && !item.detail.isEmpty {
            let excerpt = label(item.detail,width,13)
            excerpt.displayMatches(item.detail,ranges:highlights(item.detail,reading.query))
            body.addArrangedSubview(excerpt)
        }
        if reading.kind == "marks" && paper.progress >= 0 {
            let bar = DownloadMeter()
            bar.widthAnchor.constraint(equalToConstant:width).isActive = true
            bar.heightAnchor.constraint(equalToConstant:3).isActive = true
            bar.fraction = CGFloat(paper.progress) / 10000
            bar.setAccessibilityElement(false)
            body.addArrangedSubview(bar)
        }
        row.addArrangedSubview(body)
        // NSStackView's horizontal edge insets do not guarantee vertical
        // breathing room for the tallest view when aligned at its center.
        row.heightAnchor.constraint(greaterThanOrEqualToConstant:reading.kind == "pick" ? 58 : 80).isActive = true
        row.heightAnchor.constraint(greaterThanOrEqualTo:body.heightAnchor,constant:20).isActive = true
        if !actions.arrangedSubviews.isEmpty { row.addArrangedSubview(actions) }
        list.addArrangedSubview(row)
    }
}

@MainActor
final class ReadingEditor: NSObject, NSTextViewDelegate, NSTextFieldDelegate {
    private let single = NSTextField()
    private var multi: NSTextView?
    private let count = NSTextField(labelWithString:"")
    private let dialog = NSAlert()
    private var name = false
    private var automatic = false

    private func update() {
        let value = multi?.string ?? single.stringValue
        let size: Int32 = value.utf8.contains(0) ? -1 : aud_reading_length(value,name ? 1 : 0)
        let limit: Int32 = name ? 100 : 2048
        let valid = size >= 0 && (size > 0 || automatic) && size <= limit
        dialog.buttons.first?.isEnabled = valid
        let message = size < 0 ? "请移除无效字符" : size > limit ? "超出 \(size-limit) 个字符" :
                      size == 0 && automatic ? "留空使用章节名和时间" :
                      size == 0 ? (name ? "请输入书单名称" : "请输入备注") : ""
        count.stringValue = message + (size >= 0 ? "    \(size) / \(limit)" : "")
        count.textColor = size < 0 || size > limit ? Palette.danger : Palette.secondary
    }

    func textDidChange(_ notification:Notification) { update() }
    func controlTextDidChange(_ notification:Notification) { update() }

    func run(_ c: PanelCommand) -> String? {
        name = c.action == "list.create" || c.action == "list.rename"
        automatic = c.action == "marks.add" || c.action == "marks.edit"
        dialog.messageText = c.label
        dialog.informativeText = c.prompt
        dialog.addButton(withTitle: c.action == "list.create" ? c.label : "保存")
        dialog.addButton(withTitle: "取消")
        let width: CGFloat = name ? 352 : 400
        let height: CGFloat = name ? 30 : 152
        let frame = NSRect(x:0,y:26,width:width,height:height)
        let view = NSView(frame:NSRect(x:0,y:0,width:width,height:height+26))
        if name {
            single.frame = frame
            single.delegate = self
            single.stringValue = c.value
            single.placeholderString = "书单名称"
            single.setAccessibilityLabel("书单名称")
            view.addSubview(single)
            dialog.window.initialFirstResponder = single
        } else {
            let scroll = NSTextView.scrollableTextView()
            scroll.frame = frame
            guard let field = scroll.documentView as? NSTextView else { return nil }
            field.isRichText = false
            field.isAutomaticLinkDetectionEnabled = false
            field.isAutomaticQuoteSubstitutionEnabled = false
            field.font = .systemFont(ofSize:15)
            field.textContainerInset = NSSize(width:6,height:8)
            field.string = c.value
            field.delegate = self
            field.setAccessibilityLabel("书签备注")
            multi = field
            view.addSubview(scroll)
            dialog.window.initialFirstResponder = field
        }
        count.alignment = .right
        count.font = .monospacedDigitSystemFont(ofSize:12,weight:.regular)
        count.frame = NSRect(x:0,y:0,width:width,height:20)
        view.addSubview(count)
        dialog.accessoryView = view
        update()
        guard dialog.runModal() == .alertFirstButtonReturn else { return nil }
        return multi?.string ?? single.stringValue
    }
}

/// Local drags never put a book title, identifier or operation on the pasteboard.
@MainActor
final class ListHandle: NSView {
    private weak var owner: PanelBoard?
    weak var card: PanelCard?
    let command: PanelCommand
    let number: String

    init(_ board: PanelBoard, row: PanelCard, command: PanelCommand, number: String) {
        owner = board
        card = row
        self.command = command
        self.number = number
        super.init(frame:.zero)
        toolTip = "拖动调整顺序，或点击指定目标位置"
        setAccessibilityElement(true)
        setAccessibilityRole(.button)
        setAccessibilityLabel("第 \(number) 项，调整顺序")
    }
    required init?(coder: NSCoder) { return nil }
    override func resetCursorRects() {
        super.resetCursorRects()
        addCursorRect(bounds,cursor:.openHand)
    }
    override func draw(_ dirtyRect: NSRect) {
        let title = NSAttributedString(string:number,attributes:[
            .font:NSFont.monospacedDigitSystemFont(ofSize:13,weight:.semibold),.foregroundColor:Palette.accent])
        title.draw(at:NSPoint(x:bounds.midX-title.size().width/2,y:bounds.midY))
        Palette.hint.setFill()
        for row in 0...1 {
            for col in -1...1 {
                let dot = NSRect(x:bounds.midX+CGFloat(col*5)-1.3,y:bounds.midY-8-CGFloat(row*5),width:2.6,height:2.6)
                NSBezierPath(ovalIn:dot).fill()
            }
        }
    }
    override func accessibilityPerformPress() -> Bool {
        guard let owner, window != nil else { return false }
        owner.run(command)
        return true
    }
    override func mouseDown(with event:NSEvent) {
        guard let owner, window != nil else { return }
        _ = owner.cancelMove()
        owner.dragging = self
        owner.paintMove(self,nil)
    }
    override func mouseDragged(with event:NSEvent) {
        guard let owner, owner.dragging === self else { return }
        _ = autoscroll(with:event)
        owner.paintMove(self,owner.destination(event.locationInWindow))
    }
    override func mouseUp(with event:NSEvent) {
        guard let owner, owner.dragging === self else { return }
        let to = owner.destination(event.locationInWindow)
        _ = owner.cancelMove()
        guard window != nil, let to else { return }
        if to === self {
            if bounds.contains(convert(event.locationInWindow,from:nil)) { owner.run(command) }
            return
        }
        guard to.command.arg != command.arg else { return }
        var move = command
        move.prompt = ""
        move.value = to.number
        owner.run(move)
    }
}

extension PanelBoard {
    func destination(_ point:NSPoint) -> ListHandle? {
        handles.first { handle in
            guard let card = handle.card else { return false }
            return card.visibleRect.contains(card.convert(point,from:nil))
        }
    }
    func paintMove(_ source:ListHandle?, _ target:ListHandle?) {
        for grip in handles {
            let lifted = source?.command.arg == grip.command.arg
            let selected = !lifted && target?.command.arg == grip.command.arg
            guard let card = grip.card else { continue }
            card.alphaValue = lifted ? 0.65 : 1
            if card.highlighted != selected {
                card.highlighted = selected
                card.needsDisplay = true
            }
        }
    }
    func cancelMove() -> Bool {
        guard dragging != nil else { return false }
        dragging = nil
        paintMove(nil,nil)
        return true
    }
}
