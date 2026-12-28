import AppKit

/// Shared with the album status strip. Resting marks are cached locally,
/// with no animation work between changes or when the window is hidden.
@MainActor
final class TransferSeal: NSView {
    private let spring = GlassSpring()
    private var tracking: NSTrackingArea?
    private var state: Int32 = 0, progress: Int32 = -1
    private var last: [Int] = []
    private var image: CGImage?
    var stationery: UInt32?

    func display(_ state: Int32, _ fraction: Int32 = -1) {
        guard self.state != state || progress != fraction else { return }
        self.state = state
        progress = fraction
        needsDisplay = true
    }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: .zero, options: [.activeInKeyWindow,.inVisibleRect,.mouseEnteredAndExited],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }
    override func mouseEntered(with event: NSEvent) {
        guard Glass.clear, Glass.moves else { return }
        spring.set(1, in: self, curve: AUD_SPRING_NAV)
    }
    override func mouseExited(with event: NSEvent) { spring.set(0,in:self,curve:AUD_SPRING_LEAVE) }
    override func viewDidChangeEffectiveAppearance() { super.viewDidChangeEffectiveAppearance(); needsDisplay = true }
    override func viewDidHide() { super.viewDidHide(); spring.set(0,in:self,animate:false) }
    override func draw(_ dirtyRect: NSRect) {
        let night = Glass.dark(self)
        let phase = Glass.clear && Glass.moves ? Int((spring.value*60).rounded()) : 0
        let stamp = [Int(state),Int(progress),phase,night ? 1:0]
        if last != stamp {
            last = stamp
            if let stationery {
                image = GlassScene.stationery(stationery, lift: Float(phase)/60, night: night)
            } else {
                image = GlassScene.transfer(state,progress:progress,lift:Float(phase)/60,night:night)
            }
        }
        if let image { Glass.paint(image,in:bounds) }
    }
}

@MainActor
final class BoardButton: DeskButton, SettingsSurface {
    var commands = [PanelCommand]()
    var arrows: ((Int) -> Void)?
    override func keyDown(with event: NSEvent) {
        if let arrows, [123,124].contains(event.keyCode),
           event.modifierFlags.intersection([.command,.control,.option,.shift]).isEmpty {
            arrows(event.keyCode == 123 ? -1 : 1)
        } else { super.keyDown(with: event) }
    }
    override var acceptsFirstResponder: Bool { isEnabled }
}

@MainActor
final class PanelBoard: NSObject {
    weak var firstResult: BoardButton?
    var artwork: [(String, NSImageView)] = []
    private let initial: PanelData
    let run: (PanelCommand) -> Void
    var handles = [ListHandle]()
    weak var dragging: ListHandle?
    let seal = TransferSeal()
    private let header = NSTextField(labelWithString: "")
    private let space = NSTextField(labelWithString: "")
    private let pending = NSTextField(labelWithString: "")
    private let free = NSTextField(labelWithString: "")
    private var meters = [(NSTextField,NSTextField,DownloadMeter)]()
    var filters = [BoardButton]()
    private var showingMenu = false

    init(_ data: PanelData, _ totals: TransferSummary?, in list: NSStackView, previous: Int64?,
         perform: @escaping (PanelCommand) -> Void) {
        initial = data
        run = perform
        super.init()
        if let reading = data.reading {
            buildReading(data, reading, in: list, previous: previous)
            return
        }
        guard let totals else {
            for item in data.rows { add(item,to:list) }
            return
        }
        addSummary(totals, to: list)
        addToolbar(data.actions, previous: previous, to: list)
        if !totals.query.isEmpty, let clear = data.actions.first(where: { $0.tone == "clear" }) {
            let name = label("“\(totals.query)”  ·  \(totals.location)", 505, 13)
            let button = key([clear], clear.label, nil, .soft)
            list.addArrangedSubview(NSStackView(views: [name,button]))
        }
        for item in data.rows { add(item,to:list) }
        let page = data.actions.filter { $0.action == "transfers" && $0.tone == "" && $0.icon?.hasPrefix("chevron-") == true }
        if !page.isEmpty {
            let nav = NSStackView(views:[label(totals.location, 390, 13)])
            for c in page { nav.addArrangedSubview(key([c],c.label,c.icon,.soft)) }
            list.addArrangedSubview(nav)
        }
    }

    func card(_ inset: CGFloat = 14) -> PanelCard {
        let box = PanelCard()
        box.insetGlass = true
        box.orientation = .horizontal
        box.alignment = .centerY
        box.spacing = 12
        box.edgeInsets = NSEdgeInsets(top: inset,left:16,bottom:inset,right:16)
        box.widthAnchor.constraint(equalToConstant:614).isActive = true
        return box
    }
    func stack(_ views: [NSView]) -> NSStackView {
        let box = NSStackView(views: views)
        box.orientation = .vertical
        box.alignment = .leading
        box.spacing = 5
        return box
    }
    func label(_ text: String, _ w: CGFloat, _ size: CGFloat, bold: Bool = false) -> NSTextField {
        let value = NSTextField(labelWithString: text)
        value.font = .systemFont(ofSize: size,weight: bold ? .semibold : .regular)
        value.textColor = bold ? Palette.ink : Palette.secondary
        value.lineBreakMode = .byTruncatingTail
        value.toolTip = text
        value.widthAnchor.constraint(equalToConstant:w).isActive = true
        return value
    }

    private func addSummary(_ summary: TransferSummary, to list: NSStackView) {
        let strip = card(6)
        seal.setAccessibilityElement(false)
        seal.widthAnchor.constraint(equalToConstant:95).isActive = true
        seal.heightAnchor.constraint(equalToConstant:76).isActive = true
        strip.addArrangedSubview(seal)
        header.font = .monospacedDigitSystemFont(ofSize:20,weight:.semibold)
        header.textColor = Palette.ink
        pending.font = .monospacedDigitSystemFont(ofSize:13,weight:.semibold)
        pending.textColor = Palette.accent
        for field in [space,free] {
            field.textColor = Palette.secondary
            field.font = .monospacedDigitSystemFont(ofSize:12,weight:.regular)
        }
        for (i,group) in [[header,space],[pending,free]].enumerated() {
            for field in group {
                field.lineBreakMode = .byTruncatingTail
                field.alignment = i == 0 ? .left:.right
                field.widthAnchor.constraint(equalToConstant:i == 0 ? 252:209).isActive = true
            }
            let column = stack(group)
            column.spacing = 7
            strip.addArrangedSubview(column)
        }
        list.addArrangedSubview(strip)
        display(summary, rows:initial.rows)
    }

    private func display(_ s: TransferSummary, rows: [PanelEntry]) {
        let active = rows.first { $0.meter?.state == 2 }?.meter
        seal.display(s.pending > 0 ? 2 : s.failed > 0 ? 5 : s.paused > 0 ? 3 : s.ready > 0 ? 4 : 0,
                     Int32(active?.fraction ?? -1))
        header.stringValue = "\(s.ready) 本可离线收听"
        space.stringValue = "总时长 \(s.duration)  ·  已保存 \(s.size)"
        pending.stringValue = "排队与下载 \(s.pending)    暂停 \(s.paused)    失败 \(s.failed)"
        free.stringValue = s.free.isEmpty ? "本机共 \(s.count) 本" : "磁盘可用 \(s.free)"
        for label in [header,space,pending,free] { label.toolTip = label.stringValue }
    }

    func key(_ commands:[PanelCommand], _ title:String, _ glyph:String?,
                     _ kind:DeskButton.Kind, help: String? = nil) -> BoardButton {
        let key = BoardButton(title:title,target:self,action:#selector(choose(_:)),kind:kind,
                                 glyph:glyph?.isEmpty == false ? glyph:nil,height:31,size:13)
        key.commands = commands
        key.radius = 15
        key.iconSize = 15
        key.inset = title.isEmpty ? 0:10
        key.gap = 5
        key.toolTip = help ?? title
        key.setAccessibilityLabel(help ?? title)
        if title.isEmpty { key.widthAnchor.constraint(equalToConstant:32).isActive = true }
        return key
    }

    @objc private func choose(_ sender:BoardButton) {
        guard sender.window != nil, let first = sender.commands.first else { return }
        if sender.commands.count == 1 && sender.glyph != "more-horizontal" {
            run(first)
            return
        }
        let menu = NSMenu()
        for c in sender.commands {
            if c.tone == "remove", !menu.items.isEmpty { menu.addItem(.separator()) }
            let item = menu.addItem(withTitle:c.label,action:#selector(menuAction(_:)),keyEquivalent:"")
            item.target = self
            item.representedObject = c
            if c.tone == "activeSort" { item.state = .on }
        }
        showingMenu = true
        defer { showingMenu = false }
        menu.popUp(positioning:nil,at:NSPoint(x:0,y:sender.isFlipped ? sender.bounds.maxY:0),in:sender)
    }
    @objc private func menuAction(_ sender:NSMenuItem) {
        guard let c = sender.representedObject as? PanelCommand else { return }
        run(c)
    }

    func focusSelection() {
        if let key = filters.first(where: { $0.selected }) ?? firstResult {
            key.window?.makeFirstResponder(key)
            key.scrollToVisible(key.bounds)
        }
    }

    func addToolbar(_ commands:[PanelCommand], previous:Int64?, to list:NSStackView, reading:ReadingSummary? = nil) {
        let tabs = GlassChoiceGrid()
        tabs.well = true
        tabs.orientation = .horizontal
        tabs.spacing = 1
        tabs.edgeInsets = NSEdgeInsets(top:3,left:3,bottom:3,right:3)
        var selections = [PanelCommand](), sort = [PanelCommand](), tools = [PanelCommand]()

        for c in commands {
            switch c.tone {
            case "tab", "activeTab": selections.append(c)
            case "sort", "activeSort": sort.append(c)
            case "clear": break
            default:
                if c.prompt.isEmpty, c.icon?.hasPrefix("chevron-") != true { tools.append(c) }
            }
        }
        var old: BoardButton?
        for (i,c) in selections.enumerated() {
            let count = c.badge ?? 0
            let compact = count > 99 ? "99+" : "\(count)"
            let caption = count > 0 ? "\(c.label) \(compact)" : c.label
            let button = key([c], caption, nil, .plain, help:"\(c.label)，\(count)" + (reading == nil ? " 本" : " 项"))
            button.inset = 7
            button.selectionBehind = true
            button.selected = c.tone == "activeTab"
            if c.arg == previous { old = button }
            button.arrows = { [weak self] direction in
                guard let self, filters.indices.contains(i+direction) else { return }
                filters[i+direction].performClick(nil)
            }
            filters.append(button)
            tabs.addArrangedSubview(button)
        }
        let line = NSStackView(views:selections.isEmpty ? [] : [tabs])
        line.spacing = 6
        line.alignment = .centerY
        if let current = sort.first(where: { $0.tone == "activeSort" }) {
            let room = tabs.fittingSize.width < 424
            line.addArrangedSubview(key(sort,room ? current.label : "","arrow-up-down",.soft,help:"排序 · \(current.label)"))
        }
        if let reading {
            let utilities = commands.filter { $0.tone == "utility" }
            if selections.isEmpty && utilities.isEmpty { return }
            if selections.isEmpty { line.addArrangedSubview(label(reading.location, 230, 13)) }
            line.addArrangedSubview(NSView())
            for c in utilities {
                line.addArrangedSubview(key([c], c.label, c.icon, .soft))
            }
            line.widthAnchor.constraint(equalToConstant:614).isActive = true
        } else {
            line.addArrangedSubview(key(tools,"","more-horizontal",.soft,help:"更多下载操作"))
        }
        list.addArrangedSubview(line)
        let current = filters.first { $0.selected }
        tabs.select(current,from:old,animate:old != nil)
        if old != nil, old !== current, let current, !(current.window?.firstResponder is NSTextView) {
            current.window?.makeFirstResponder(current)
        }
    }

    private func add(_ item: PanelEntry, to list: NSStackView) {
        let row = card(13)
        guard let presentation = item.transfer, let status = item.meter else {
            row.orientation = .vertical
            row.alignment = .centerX
            row.edgeInsets = NSEdgeInsets(top:27,left:16,bottom:27,right:16)
            let title = label(item.title,575,17,bold:true)
            let sub = label(item.info,575,13)
            title.alignment = .center
            sub.alignment = .center
            row.addArrangedSubview(title)
            row.addArrangedSubview(sub)
            list.addArrangedSubview(row)
            return
        }
        row.highlighted = item.flags == 1
        let art = NSImageView()
        art.imageScaling = .scaleProportionallyUpOrDown
        art.setAccessibilityElement(false)
        art.widthAnchor.constraint(equalToConstant:56).isActive = true
        art.heightAnchor.constraint(equalToConstant:70).isActive = true
        art.wantsLayer = true
        art.layer?.cornerRadius = 8
        art.layer?.masksToBounds = true
        if let bytes = item.cover, let cover = NSImage(data:bytes) {
            art.image = cover
        } else if let print = GlassScene.bookplate(item.key) {
            art.image = NSImage(cgImage:print,size:NSSize(width:56,height:70))
        } else {
            art.image = Artwork.icon("hard-drive",26)
            art.contentTintColor = Palette.accent
        }
        row.addArrangedSubview(art)
        let actions = NSStackView()
        actions.orientation = .horizontal
        actions.spacing = 5
        var more = item.actions
        if let first = more.first, first.tone != "remove" {
            let button = key([first],first.label,first.icon,first.tone == "primary" ? .primary : .soft,
                             help:"\(first.label) · \(item.title)")
            actions.addArrangedSubview(button)
            more.removeFirst()
        }
        if !more.isEmpty {
            let extras = key(more,"","more-horizontal",.quietOnCard,help:"管理「\(item.title)」")
            actions.addArrangedSubview(extras)
        }
        let width = 502 - (actions.arrangedSubviews.isEmpty ? 0 : actions.fittingSize.width + 12)
        let title = label(item.title,width-99,15,bold:true)
        let statusName = label(presentation.label,90,12,bold:true)
        statusName.alignment = .right
        statusName.textColor = presentation.warning ? Palette.danger:Palette.accent
        let head = NSStackView(views:[title,statusName])
        head.spacing = 9
        let info = label(item.info,width,12)
        let body = stack([head,info])
        let caption = label(presentation.caption,width,12)
        if presentation.warning { caption.textColor = Palette.danger }
        caption.isHidden = presentation.caption.isEmpty
        body.addArrangedSubview(caption)
        let bar = DownloadMeter()
        bar.widthAnchor.constraint(equalToConstant:width).isActive = true
        bar.heightAnchor.constraint(equalToConstant:5).isActive = true
        bar.setAccessibilityElement(true)
        bar.setAccessibilityRole(.progressIndicator)
        bar.setAccessibilityLabel((status.state == 4 ? "收听进度 · " : "下载进度 · ") + item.title)
        body.addArrangedSubview(bar)
        setBar(bar,item)
        meters.append((info,caption,bar))
        row.addArrangedSubview(body)
        if !actions.arrangedSubviews.isEmpty { row.addArrangedSubview(actions) }
        list.addArrangedSubview(row)
    }
    private func setBar(_ bar: DownloadMeter, _ item:PanelEntry) {
        let state = item.meter?.state ?? 0
        let value = state == 4 ? item.transfer?.listened : item.meter?.fraction
        bar.isHidden = !(1...4).contains(state) || (value ?? -1) < 0
        if !bar.isHidden { bar.fraction = CGFloat(value ?? 0) / 10000 }
    }

    /// A passive tick must not close a menu, replace a focused button or
    /// change a command's binding behind the user's pointer.
    func update(_ next:PanelData) -> Bool {
        if showingMenu { return true }
        guard let s = next.transfers, next.value == initial.value,
              next.rows.count == initial.rows.count,
              next.actions.map({ $0.label }) == initial.actions.map({ $0.label }),
              next.actions.map({ $0.badge }) == initial.actions.map({ $0.badge }),
              zip(initial.rows,next.rows).allSatisfy({ a,b in
                  a.key == b.key && a.meter?.state == b.meter?.state && a.title == b.title &&
                  a.flags == b.flags && a.transfer?.warning == b.transfer?.warning &&
                  a.transfer?.label == b.transfer?.label && a.actions.map { $0.label } == b.actions.map { $0.label }
              }) else { return false }
        display(s,rows:next.rows)
        for ((label,caption,bar),item) in zip(meters,next.rows) {
            let status = item.transfer?.caption ?? ""
            if caption.stringValue != status {
                caption.stringValue = status
                caption.toolTip = status
                caption.isHidden = status.isEmpty
            }
            if label.stringValue != item.info { label.stringValue = item.info; label.toolTip = item.info }
            setBar(bar,item)
        }
        return true
    }
}
