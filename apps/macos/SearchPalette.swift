import AppKit

/// Shown only on a deliberate visit to search. Commands are short-lived
/// tokens validated against the account's current history by the reader.
@MainActor
final class SearchPalette: NSView, GlassSource {
    private var source: GlassScene?
    private var capture: Task<Void,Never>?
    var glassPlane: GlassPlane? {
        guard Glass.clear, let source else { return nil }
        return GlassPlane(scene:source,frame:bounds)
    }
    private let lens = GlassLens()
    private let header = NSTextField(labelWithString:"")
    private let manage = DeskButton(title:"管理",target:nil,action:nil,kind:.link)
    private let hint = NSTextField(wrappingLabelWithString:"")
    private var commands: [PanelCommand] = []
    private var choices: [DeskButton] = []
    private var removals: [PanelCommand?] = []
    private var removeButtons: [DeskButton] = []
    private var offline = false
    private(set) var changing = false
    private var deletionKey = false
    private var cursor: Int? {
        didSet {
            for item in choices { item.selected = item.tag == cursor }
        }
    }
    private var separator: CGFloat = 0
    private var reading: Task<Void,Never>?
    private(set) var requested = false
    var onManage: () -> Void = {}
    var onScope: (UInt32) -> Void = { _ in }
    var onChoice: (String,UInt32) -> Void = { _,_ in }
    var onFailure: (Error) -> Void = { _ in }
    override var isFlipped: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame:frameRect)
        wantsLayer = true
        isHidden = true
        header.font = .systemFont(ofSize:15, weight:.semibold)
        header.textColor = Palette.ink
        header.lineBreakMode = .byTruncatingTail
        manage.setAccessibilityLabel("管理搜索历史")
        manage.target = self
        manage.action = #selector(edit)
        hint.font = .systemFont(ofSize:13)
        hint.textColor = Palette.secondary
        for view in [header,hint,manage] as [NSView] { addSubview(view) }
    }
    required init?(coder: NSCoder) { return nil }

    private weak var reader: Shelf?
    private weak var anchor: NSView?
    func show(_ shelf: Shelf, under field: NSView, local: Bool, offline: Bool) {
        guard !requested else { return }
        self.offline = offline
        reader = shelf
        anchor = field
        requested = true
        reading = Task { [weak self] in
            do {
                let history = try await shelf.panel("search.history",arg:local ? 1:0)
                guard let self, !Task.isCancelled, self.requested, self.window?.attachedSheet == nil,
                      !field.isHiddenOrHasHiddenAncestor else { return }
                self.populate(history)
            } catch {
                guard let self, !Task.isCancelled else { return }
                self.dismiss()
                self.onFailure(error)
            }
        }
    }
    func dismiss() {
        guard requested else { return }
        requested = false
        deletionKey = false
        reading?.cancel()
        reading = nil
        clearRows()
        reader = nil
        anchor = nil
    }
    private func clearRows() {
        changing = false
        isHidden = true
        commands.removeAll()
        choices.forEach { $0.removeFromSuperview() }
        choices.removeAll()
        removals.removeAll()
        removeButtons.forEach { $0.removeFromSuperview() }
        removeButtons.removeAll()
        header.stringValue = ""
        hint.stringValue = ""
        cursor = nil
        capture?.cancel()
        capture = nil
        source = nil
        lens.clear()
    }

    private func populate(_ data: PanelData, replacing: Bool = false) {
        guard let host = superview, let field = anchor else { return }
        let maxRows = Int(min(5,max(1,(host.bounds.height-230)/42)))
        header.stringValue = data.title
        let raw = data.rows.filter { $0.actions.first?.action == "search.choose" }.prefix(maxRows)
        for row in raw {
            guard let command = row.actions.first else { continue }
            let item = DeskButton(title:row.title,target:self,action:#selector(chosen(_:)),kind:.plain,glyph:"history",height:39,size:14)
            item.leading = true
            item.trailingInset = 57
            item.iconSize = 15
            item.gap = 11
            item.tag = choices.count
            item.toolTip = row.title + " · " + row.info
            item.setAccessibilityLabel(item.toolTip)
            let suffix = HistorySuffix(labelWithString:row.info)
            suffix.alignment = .right
            suffix.font = .systemFont(ofSize:12)
            suffix.textColor = Palette.secondary
            item.addSubview(suffix)
            choices.append(item)
            commands.append(command)
            addSubview(item)
            let remove = row.actions.first { $0.action == "search.remove" }
            removals.append(remove)
            let button = DeskButton(title:"×",target:self,action:#selector(erase(_:)),kind:.plain,height:30,size:18)
            button.tag = item.tag
            button.inset = 0
            button.isHidden = remove == nil
            button.toolTip = "移除这条搜索记录 · " + row.title + " (⌦)"
            button.setAccessibilityLabel("移除搜索记录 · " + row.title)
            removeButtons.append(button)
            addSubview(button)
        }
        hint.isHidden = !commands.isEmpty
        if commands.isEmpty {
            hint.stringValue = data.rows.isEmpty ? data.note:"按回车或打开搜索结果后，关键词会出现在这里。"
        }
        if !offline {
            for (index,label) in ["书目","作者","演播者","本机"].enumerated() {
                let item = DeskButton(title:label,target:self,action:#selector(chosen(_:)),kind:.soft,height:32,size:13)
                item.inset = 2
                item.tag = choices.count
                item.setAccessibilityLabel("搜索 · " + label)
                item.toolTip = "搜索" + label + " (⌘\(index+1))"
                choices.append(item)
                addSubview(item)
            }
        }
        let f = host.convert(field.bounds,from:field)
        let w = min(host.bounds.width-32,max(336,min(446,f.width+16)))
        let h: CGFloat = 65 + (commands.isEmpty ? 47 : CGFloat(commands.count)*41) + (offline ? 0:48)
        let top = host.isFlipped ? f.maxY - 1:f.minY - h + 1
        frame = NSRect(x:max(8,min(f.minX-8,host.bounds.maxX-w-10)),y:top,width:w,height:h)
        // Limit the capture to the region under this panel. It is still
        // hidden, so its labels can never be reflected into the material.
        if Glass.clear, let root = host.window?.contentView {
            captureBackdrop(root,area:root.convert(frame,from:host))
        }
        isHidden = false
        needsDisplay = true
        needsLayout = true
        if !replacing { revealCatalog(self,picker:true) }
    }

    private func captureBackdrop(_ root: NSView, area: NSRect) {
        if root.bounds.contains(area), let bitmap = root.bitmapImageRepForCachingDisplay(in:area) {
            root.cacheDisplay(in:area,to:bitmap)
            if let image = bitmap.cgImage {
                capture = Task { [weak self] in
                    let backdrop = await GlassScene.frosted(image)
                    guard let self, !Task.isCancelled, self.requested, Glass.clear else { return }
                    self.source = backdrop
                    self.needsDisplay = true
                }
            }
        }
    }
    override func viewDidHide() {
        super.viewDidHide()
        lens.clear()
    }
    override func layout() {
        super.layout()
        let width = bounds.width
        header.frame = NSRect(x:28,y:21,width:max(0,width-120),height:22)
        manage.frame = NSRect(x:width-80,y:16,width:58,height:30)
        var y: CGFloat = 48
        if commands.isEmpty {
            hint.frame = NSRect(x:28,y:y+4,width:max(0,width-56),height:40)
            y += 47
        }
        for item in choices.prefix(commands.count) {
            item.frame = NSRect(x:19,y:y,width:max(0,width-72),height:39)
            if let suffix = item.subviews.first(where:{$0 is HistorySuffix}) {
                suffix.frame = NSRect(x:item.bounds.width-63,y:11,width:52,height:17)
            }
            removeButtons[item.tag].frame = NSRect(x:width-50,y:y+4,width:30,height:30)
            y += 41
        }
        separator = y + 3
        let segment = (width-46)/4
        for (n,item) in choices.dropFirst(commands.count).enumerated() {
            item.frame = NSRect(x:24+CGFloat(n)*segment,y:y+12,width:segment-5,height:32)
        }
    }
    override func draw(_ dirtyRect: NSRect) {
        if !lens.draw(self,as:.finderSheet,radius:22,inset:8) {
            let sheet = NSBezierPath(roundedRect:bounds.insetBy(dx:8,dy:8),xRadius:22,yRadius:22)
            Palette.paper.setFill()
            sheet.fill()
            Palette.line.setStroke()
            sheet.stroke()
        }
        if choices.count > commands.count {
            Palette.line.setFill()
            NSRect(x:27,y:separator,width:max(0,bounds.width-54),height:1).fill()
        }
    }

    @objc private func edit() {
        dismiss()
        onManage()
    }
    @objc private func erase(_ sender: NSButton) {
        guard removeButtons.indices.contains(sender.tag), removeButtons[sender.tag] === sender else { return }
        removeEntry(sender.tag)
    }
    private func removeEntry(_ index: Int) {
        guard !changing, requested, let shelf = reader, removals.indices.contains(index),
              let command = removals[index] else { return }
        changing = true
        reading?.cancel()
        reading = Task { [weak self] in
            do {
                let data = try await shelf.panel(command.action,key:command.key,arg:command.arg)
                guard let self, !Task.isCancelled, self.requested else { return }
                // The reader issues new per-scope row tokens after a deletion.
                // Never apply a command from the previous order to a new term.
                let cursor = self.cursor
                self.clearRows()
                self.populate(data,replacing:true)
                if let cursor, !self.commands.isEmpty {
                    self.cursor = min(cursor,self.commands.count-1)
                }
            } catch {
                guard let self, !Task.isCancelled else { return }
                self.dismiss()
                self.onFailure(error)
            }
        }
    }
    @objc private func chosen(_ sender: NSButton) {
        let index = sender.tag
        guard !changing, requested, choices.indices.contains(index), choices[index] === sender else { return }
        if index >= commands.count {
            let mode = [UInt32(0),256,512,3][index-commands.count]
            dismiss()
            onScope(mode)
            return
        }
        let command = commands[index]
        guard let shelf = reader else { return }
        reading?.cancel()
        reading = Task { [weak self] in
            do {
                let selected = try await shelf.panel(command.action,key:command.key,arg:command.arg)
                guard let self, !Task.isCancelled, selected.navigate == "search" else { return }
                self.dismiss()
                self.onChoice(selected.note,UInt32(clamping:selected.value))
            } catch {
                guard let self, !Task.isCancelled else { return }
                self.dismiss()
                self.onFailure(error)
            }
        }
    }

    /// Keep the field editor active, including while navigating the list.
    /// An unhandled key always continues through the normal responder chain.
    func handle(_ key: UInt16, repeating: Bool = false) -> Bool {
        guard requested, !isHidden else { return false }
        if !repeating { deletionKey = false }
        switch key {
        case 53: dismiss()
        case 125:
            guard !choices.isEmpty else { return false }
            cursor = min(choices.count-1,(cursor ?? -1)+1)
        case 126:
            guard let index = cursor else { return false }
            cursor = index == 0 ? nil:index-1
        case 123,124:
            guard let index = cursor, index >= commands.count else { return false }
            cursor = commands.count + (index-commands.count+(key == 124 ? 1:3))%4
        case 117:
            // A held Forward Delete must never erase the next term that
            // takes the vacated row, nor text in the active field editor.
            if repeating && deletionKey { return true }
            guard let cursor, removals.indices.contains(cursor) else { return false }
            if !repeating {
                deletionKey = true
                removeEntry(cursor)
            }
        case 36,76:
            guard let cursor, choices.indices.contains(cursor) else { return false }
            chosen(choices[cursor])
        default: return false
        }
        return true
    }
}

private final class HistorySuffix: NSTextField {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}
