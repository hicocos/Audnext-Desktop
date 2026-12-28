import AppKit
import UniformTypeIdentifiers

@MainActor
protocol SettingsSurface: AnyObject {}

private final class CommandButton: DeskButton, SettingsSurface {
    var menuArrow: (CommandButton, UInt16) -> Bool = { _,_ in false }
    override var acceptsFirstResponder: Bool { destination && isEnabled || super.acceptsFirstResponder }
    override func keyDown(with event: NSEvent) {
        if destination, event.modifierFlags.intersection([.command,.control,.option,.shift]).isEmpty,
           menuArrow(self,event.keyCode) { return }
        super.keyDown(with: event)
    }
    var nightSample = false { didSet { if nightSample != oldValue { needsDisplay = true } } }
    private let menuLens = GlassLens()
    private let activation = GlassSpring()
    override var hovering: Bool {
        didSet {
            if destination, hovering != oldValue {
                activation.set(hovering ? 1 : 0, in: self, curve: hovering ? AUD_SPRING_CONTROL : AUD_SPRING_LEAVE)
            }
        }
    }
    let command: PanelCommand
    private let destination: Bool

    init(_ command: PanelCommand, _ receiver: AnyObject, _ selector: Selector, menu: Bool = false, insetCard: Bool = false) {
        self.command = command
        destination = menu
        let kind: Kind
        switch command.tone {
        case "remove": kind = .danger
        case "primary": kind = .primary
        default: kind = menu ? .plain : insetCard ? .quietOnCard : .soft
        }
        let symbol = command.icon.flatMap { $0.isEmpty ? nil : $0 }
        super.init(title: command.label, target: receiver, action: selector, kind: kind,
                   glyph: symbol, height: menu ? 60 : 31, size: 13)
        inset = 11
        radius = menu ? 12 : 9
        iconSize = 15
        gap = 6
        selected = command.tone == "selected" || command.tone == "activeTab"
        let hint = command.hint ?? ""
        setAccessibilityLabel(command.label)
        if !hint.isEmpty { setAccessibilityHelp(hint) }
        else if !command.confirm.isEmpty { setAccessibilityHelp(command.confirm) }
    }
    required init?(coder: NSCoder) { return nil }
    override func draw(_ dirtyRect: NSRect) {
        let layout = command.action == "mini.line"
        if destination && (command.action == "appearance.material" || layout) {
            let night = (nightSample || Glass.dark(self)) ? "Night" : "Day"
            let prefix = layout ? (command.arg == 0 ? "MiniWide" : "MiniLine") : (command.arg == 0 ? "Liquid" : "Classic")
            let art = prefix + night
            let body = NSBezierPath(roundedRect: bounds.insetBy(dx: 1, dy: 1), xRadius: 17, yRadius: 17)
            (hovering || isHighlighted ? Palette.hover : Palette.paper).setFill()
            body.fill()
            let photo = NSRect(x: 7, y: 7, width: bounds.width - 14, height: layout ? 95 : 72)
            NSGraphicsContext.saveGraphicsState()
            NSBezierPath(roundedRect: photo, xRadius: 12, yRadius: 12).addClip()
            NSImage(named: art)?.draw(in: photo, from: .zero, operation: .sourceOver, fraction: 1,
                respectFlipped: true, hints: [.interpolation: NSImageInterpolation.high.rawValue])
            if !layout && command.arg == 0 { refractSample(in:photo) }
            NSGraphicsContext.restoreGraphicsState()
            let label = layout ? command.label : command.arg == 0 ? "液态玻璃" : "经典"
            (label as NSString).draw(at: NSPoint(x: 14,y: photo.maxY+7), withAttributes: [
                .font: NSFont.systemFont(ofSize: 14, weight: .semibold),
                .foregroundColor: selected ? Palette.accent : Palette.ink])
            let circle = NSRect(x: bounds.width-32, y: photo.maxY+7, width: 18, height: 18)
            let dot = NSBezierPath(ovalIn: circle)
            if selected {
                Palette.accent.setFill()
                dot.fill()
                let tick = NSBezierPath()
                tick.move(to: NSPoint(x: circle.minX + 4.5,y: circle.midY))
                tick.line(to: NSPoint(x: circle.minX + 8,y: circle.midY+3))
                tick.line(to: NSPoint(x: circle.minX + 13.5,y: circle.midY-3))
                tick.lineWidth = 1.9
                tick.lineCapStyle = .round
                tick.lineJoinStyle = .round
                Palette.paper.setStroke()
                tick.stroke()
            } else { Palette.line.setStroke(); dot.stroke() }
            (selected ? Palette.accent : Palette.line).setStroke()
            body.lineWidth = selected ? 2 : 1
            body.stroke()
            drawGlint()
            return
        }
        guard destination else { super.draw(dirtyRect); return }
        drawSettingsTile(menuLens, palette:command.badge ?? 0, hint:command.hint ?? "", activation:activation.value,
                         compact:command.action == "tools.now" && bounds.width < 300)
    }
}

final class PanelCard: NSStackView, SettingsSurface {
    var insetGlass = false
    private let face = GlassLens()
    var highlighted = false
    override func draw(_ dirtyRect: NSRect) {
        if Glass.clear {
            if !insetGlass || highlighted || !face.draw(self, as: .settingsCard, radius: 17, inset: 1.5) {
                Glass.card(self, selected: highlighted)
            }
        } else {
            (highlighted ? Palette.soft : Palette.rail).setFill()
            NSBezierPath(roundedRect: bounds, xRadius: 13, yRadius: 13).fill()
        }
    }
}

@MainActor
final class LibraryPanel: NSObject, NSWindowDelegate, NSSearchFieldDelegate {
    private let shelf: Shelf
    private let sheet = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 672, height: 480),
                                styleMask: [.titled, .closable], backing: .buffered, defer: false)
    private let backdrop = GlassSheet()
    private let header = NSTextField(labelWithString: "")
    private let back = DeskButton(title: "", target: nil, action: nil, kind: .round, glyph: "arrow-left")
    private let filter = NSSearchField()
    private let transferField = NSSearchField()
    private lazy var transferBox = EntryField(transferField,name:"搜索下载",hint:"搜索本机下载  ⌘F")
    private var transferSearch: PanelCommand?
    private var searchDelay: Task<Void,Never>?
    private var pendingSearch = false
    private lazy var filterBox = EntryField(filter, name: "查找设置和功能", hint: "查找设置和功能  ⌘K")
    private struct Group {
        let words: String
        let box: NSStackView
        let tab: DeskButton
        let commands: [CommandButton]
        let grid: PlayingGrid?
        let id: String
    }
    weak var playback: PlaybackController?
    private weak var activeCard: PlayingSettings?
    func refreshPlaying() {
        guard let activeCard, !activeCard.isHiddenOrHasHiddenAncestor, sheet.sheetParent != nil else { return }
        activeCard.refresh()
    }
    private var toolGroups: [Group] = []
    private var selectedGroup = ""
    private var toolFocus: (String,Int64)?
    private weak var soleTool: CommandButton?
    private let suggestions = PanelCard()
    private weak var firstSuggestion: DeskButton?
    private var materialKeys = [CommandButton]()
    private var materialSwitches = [String:GlassSwitch]()
    private var materialSample: CommandButton? { materialKeys.first { $0.command.arg == 0 } }
    private var miniLayouts = [CommandButton]()
    private var soundControls: SoundSettings?
    private var preferences = [String:PreferenceRow]()
    private var readingScale: ReadingScale?
    private var rowCount = 0
    private let categories = NSScrollView()
    private let tabs = GlassChoiceGrid()
    private var bodyLeading: NSLayoutConstraint!
    private var bodyWidth: NSLayoutConstraint!
    private let spinner = NSProgressIndicator()
    private var transferMonitor: Task<Void,Never>?
    private var downloads: PanelBoard?
    private var illustrated: Task<Void,Never>?
    private var boardScope = ""
    private var previousFilter: Int64?
    private var rootRequest = true
    private var accessTicket: Int64 = 0
    private let note = NSTextField(wrappingLabelWithString: "")
    private let scroll = NSScrollView()
    private let list = NSStackView()
    private var task: Task<Void,Never>?
    private var editingPreference = false
    private var running = false {
        didSet {
            if running && !editingPreference { spinner.startAnimation(nil) }
            else { spinner.stopAnimation(nil) }
        }
    }
    private var batchActive = false
    private var stopBatch = false
    private lazy var close = DeskButton(title: "完成", target: self, action: #selector(closeRequested), kind: .primary)
    private var changingPassword = false
    private(set) var downloadsEdited = false
    private(set) var recordsEdited = false
    var dismissed: () -> Void = {}
    var playbackStopped: () -> Void = {}
    var shortcutsChanged: ([PanelCommand]) -> Void = { _ in }
    var listeningChanged: (Shelf.ToolState) -> Void = { _ in }
    var styleChanged: (AudDisplay, AudTimerOptions) -> Void = { _,_ in }
    var miniChanged: (UInt32,AudTimerOptions) -> Void = { _,_ in }
    var discovery: () -> Void = {}
    var profileChanged: (String,Data?) -> Void = { _,_ in }
    var navigate: (PanelData) -> Void = { _ in }
    var playerTool: (PanelData?,Bool) -> Void = { _,_ in }
    private var pendingTool: PanelData?
    private var fromMini = false
    var failed: (Error) -> Void = { _ in }

    init(_ shelf: Shelf) {
        self.shelf = shelf
        super.init()
        sheet.delegate = self
        sheet.isReleasedWhenClosed = false
        header.font = .systemFont(ofSize: 21, weight: .bold)
        header.lineBreakMode = .byTruncatingTail
        sheet.backgroundColor = Palette.paper
        header.textColor = Palette.ink
        note.textColor = Palette.secondary
        note.maximumNumberOfLines = 2
        close.keyEquivalent = "\u{1b}"
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isDisplayedWhenStopped = false
        spinner.setAccessibilityLabel("正在处理")
        back.target = self
        back.action = #selector(goBack)
        back.keyEquivalent = "["
        back.keyEquivalentModifierMask = .command
        back.isHidden = true
        filter.delegate = self
        filter.controlSize = .large
        filterBox.isHidden = true
        filterBox.widthAnchor.constraint(equalToConstant: 245).isActive = true
        transferField.delegate = self
        transferField.controlSize = .large
        transferBox.isHidden = true
        transferBox.widthAnchor.constraint(equalToConstant:245).isActive = true
        let heading = NSStackView(views: [back,header,NSView(),spinner,filterBox,transferBox])
        heading.distribution = .fill
        header.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        heading.alignment = .centerY
        heading.spacing = 8
        sheet.contentView = backdrop
        let content = backdrop
        for view in [heading, close, note, categories, scroll] as [NSView] {
            content.addSubview(view)
            view.translatesAutoresizingMaskIntoConstraints = false
        }
        categories.contentView = TopAlignedClip(frame: .zero)
        categories.prepareVerticalList()
        categories.isHidden = true
        tabs.orientation = .vertical
        tabs.rail = true
        tabs.radius = 20
        tabs.spacing = 4
        tabs.alignment = .leading
        tabs.edgeInsets = NSEdgeInsets(top: 11,left: 10,bottom: 11,right: 10)
        tabs.translatesAutoresizingMaskIntoConstraints = false
        categories.documentView = tabs
        scroll.contentView = TopAlignedClip(frame: .zero)
        scroll.prepareVerticalList()
        list.orientation = .vertical
        list.alignment = .leading
        list.spacing = 11
        list.edgeInsets = NSEdgeInsets(top: 8, left: 0, bottom: 12, right: 0)
        list.translatesAutoresizingMaskIntoConstraints = false
        scroll.documentView = list
        bodyLeading = scroll.leadingAnchor.constraint(equalTo: note.leadingAnchor)
        bodyWidth = list.widthAnchor.constraint(equalToConstant: 614)
        NSLayoutConstraint.activate([
            categories.leadingAnchor.constraint(equalTo: note.leadingAnchor),
            categories.topAnchor.constraint(equalTo: scroll.topAnchor),
            categories.bottomAnchor.constraint(equalTo: scroll.bottomAnchor),
            categories.widthAnchor.constraint(equalToConstant: 174),
            tabs.leadingAnchor.constraint(equalTo: categories.contentView.leadingAnchor),
            tabs.topAnchor.constraint(equalTo: categories.contentView.topAnchor),
            tabs.widthAnchor.constraint(equalToConstant: 166),
            heading.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: 22),
            heading.topAnchor.constraint(equalTo: content.topAnchor, constant: 18),
            close.centerYAnchor.constraint(equalTo: header.centerYAnchor),
            close.trailingAnchor.constraint(equalTo: content.trailingAnchor, constant: -22),
            heading.trailingAnchor.constraint(equalTo: close.leadingAnchor, constant: -14),
            note.leadingAnchor.constraint(equalTo: heading.leadingAnchor),
            note.trailingAnchor.constraint(equalTo: close.trailingAnchor),
            note.topAnchor.constraint(equalTo: heading.bottomAnchor, constant: 7),
            scroll.topAnchor.constraint(equalTo: note.bottomAnchor, constant: 6),
            scroll.bottomAnchor.constraint(equalTo: content.bottomAnchor, constant: -15),
            bodyLeading,
            scroll.trailingAnchor.constraint(equalTo: note.trailingAnchor),
            list.leadingAnchor.constraint(equalTo: scroll.contentView.leadingAnchor),
            list.topAnchor.constraint(equalTo: scroll.contentView.topAnchor),
            bodyWidth
        ])
        installSuggestions()
    }

    func show(_ parent: NSWindow, action: String, key: String = "", value: String = "", arg: Int64 = 0,
              fromMini: Bool = false) {
        guard sheet.sheetParent == nil, parent.attachedSheet == nil else { return }
        downloadsEdited = false
        recordsEdited = false
        rootRequest = true
        back.isHidden = true
        header.stringValue = "Audnext"
        clear()
        let h = min(570, max(340, parent.contentLayoutRect.height - 76))
        sheet.appearance = parent.appearance
        sheet.setContentSize(NSSize(width: 672, height: h))
        backdrop.open(over: parent)
        self.fromMini = fromMini
        pendingTool = nil
        close.title = fromMini ? "回到小窗" : "完成"
        // Wait for the native sheet to release the key window before
        // showing another popover or restoring the floating player.
        parent.beginSheet(sheet) { [weak self] result in
            guard let self else { return }
            let route = pendingTool
            pendingTool = nil
            guard result == .OK && (fromMini || route != nil) else { return }
            // AppKit can invoke the completion before clearing attachedSheet.
            // Do not order out its parent while that teardown is in progress.
            DispatchQueue.main.async { [weak self, weak parent] in
                guard let self, let parent, parent.attachedSheet == nil, parent.isVisible else { return }
                self.playerTool(route,fromMini)
            }
        }
        request(action, key: key, value: value, arg: arg)
    }

    func previewAccess(_ parent: NSWindow, address: String, username: String) async throws {
        guard CommandLine.arguments.contains("--download-smoke") else { return }
        let panel = try await shelf.panel("access.open", key: address, value: username, scroll: -1)
        let actions = Set(panel.rows.flatMap { $0.actions.map { $0.action } })
        guard panel.flags == 41, actions == ["access.prepare","access.existing","access.wallet","access.preview","access.recover"]
        else { exit(96) }
        sheet.setContentSize(NSSize(width: 672, height: 430))
        backdrop.open(over: parent)
        parent.beginSheet(sheet, completionHandler: nil)
        render(panel)
        await withCheckedContinuation { done in snapshot(sheet, "access") { done.resume() } }
        dismiss()
    }

    func previewNotebook(_ parent: NSWindow, key: String, position: Int64) async throws {
        guard CommandLine.arguments.contains("--offline-smoke"),
              key.hasPrefix("10000000-0000-4000-8000-000000000043/") else { exit(98) }
        let marked = try await shelf.panel("instant.add", key: key, arg: position)
        guard marked.navigate == "marked" else { exit(98) }
        _ = try await shelf.panel("marks.add", key: key, value: "记下海边的这段对话，明天再听一遍。", arg: 9600)
        _ = try await shelf.panel("marks.add", key: key, value: "回家时再听这段雨声。\n第一遍听见屋檐滴水，第二遍才听清脚步。\n再往后，远处有人轻轻关上了窗。\n下次从这里开始。", arg: 13600)
        let data = try await shelf.panel("notebook", scroll: -1)
        guard data.rows.count == 3 else { exit(98) }
        sheet.setContentSize(NSSize(width: 672, height: 530))
        backdrop.open(over: parent)
        parent.beginSheet(sheet, completionHandler: nil)
        render(data)
        await withCheckedContinuation { done in snapshot(sheet, "notebook") { done.resume() } }
        guard transferSearch?.action == "notebook.search", downloads != nil else { exit(220) }
        sheet.makeFirstResponder(transferField)
        transferField.stringValue = "海边"
        findDownloads(immediate:true)
        await searchDelay?.value
        await task?.value
        guard transferSearch?.value == "海边", rowCount == 1 else { exit(221) }
        await withCheckedContinuation { done in snapshot(sheet, "notequery") { done.resume() } }
        guard resetDownloadFilter() else { exit(222) }
        await searchDelay?.value
        await task?.value
        guard let token = transferSearch?.key, rowCount == 3 else { exit(223) }
        let selection = try await shelf.panel("notebook.select",key:token,scroll:0)
        guard let all = selection.actions.first(where: { $0.action == "notebook.pick" }) else { exit(224) }
        let picked = try await shelf.panel(all.action,key:all.key,scroll:0)
        guard picked.rows.allSatisfy({ $0.flags == 1 }) else { exit(225) }
        render(picked)
        await withCheckedContinuation { done in snapshot(sheet, "notepick") { done.resume() } }
        let marks = try await shelf.panel("marks",scroll:-1)
        guard marks.rows.count == 3, marks.rows[1].paper?.progress == 6000 else { exit(226) }
        render(marks)
        await withCheckedContinuation { done in snapshot(sheet, "albumbookmarks") { done.resume() } }
        let lists = try await shelf.panel("lists",scroll:-1)
        guard lists.rows.count == 5, !lists.actions.contains(where: { $0.action == "list.create" }) else { exit(227) }
        render(lists)
        await withCheckedContinuation { done in snapshot(sheet, "listoffline") { done.resume() } }
        let saved = try await shelf.panel("transfers.sort",key:"1",scroll: -1)
        guard saved.transfers?.ready == 1, saved.rows.count == 4, saved.rows[0].meter?.fraction == 10000,
              saved.rows[1].meter?.state == 3, saved.rows[2].meter?.state == 5, saved.rows[3].transfer?.warning == true else { exit(119) }
        render(saved)
        await withCheckedContinuation { done in snapshot(sheet, "saved") { done.resume() } }
        guard !transferBox.isHidden, transferSearch != nil else { exit(211) }
        // Supersede the first query before its debounce can fire. Neither
        // request may close the panel or switch the source under the player.
        sheet.makeFirstResponder(transferField)
        transferField.stringValue = "山海"
        findDownloads()
        transferField.stringValue = "暮色"
        findDownloads(immediate:true)
        await searchDelay?.value
        await task?.value
        guard rowCount == 1, transferSearch?.value == "暮色", transferField.stringValue == "暮色" else { exit(212) }
        await withCheckedContinuation { done in snapshot(sheet,"queuefind") { done.resume() } }
        guard resetDownloadFilter() else { exit(213) }
        await searchDelay?.value
        await task?.value
        guard rowCount == 4, transferSearch?.value == "" else { exit(214) }
        let cleanup = try await shelf.panel("batch.remove",scroll:0)
        guard let failed = cleanup.actions.first(where:{ $0.action == "batch.failed" }) else { exit(215) }
        let selected = try await shelf.panel(failed.action,key:failed.key,scroll:0)
        guard selected.rows.count == 3, selected.rows.filter({$0.flags==1}).count == 1,
              selected.rows[1].flags == 1, selected.rows[1].meter?.state == 5 else { exit(216) }
        render(selected)
        await withCheckedContinuation { done in snapshot(sheet,"cleanup") { done.resume() } }
        dismiss()
    }

    func previewNow(_ token: UInt64) async {
        guard CommandLine.arguments.contains("--offline-smoke") else { return }
        for _ in 0..<150 where running { try? await Task.sleep(nanoseconds:25_000_000) }
        guard token != 0, fromMini, sheet.sheetParent != nil,
              let group = toolGroups.first, group.tab.selected, group.commands.count == 6,
              group.grid?.columns == 2, activeCard != nil, group.commands[2].command.arg == 5,
              group.commands[4].command.arg == 6,
              group.commands.allSatisfy({ $0.command.action == "tools.now" && $0.command.key == String(token) }),
              let mini = group.commands.first(where: { $0.command.arg == 4 }) else { exit(168) }
        await withCheckedContinuation { done in snapshot(sheet,"nowtools") { done.resume() } }
        filter.stringValue = "跳过片头"
        filterTools(top:true)
        let matches = toolGroups.filter { !$0.box.isHidden }.flatMap { $0.commands }.filter { !$0.isHidden }
        guard matches.count == 1, matches[0].command.arg == 2, group.grid?.columns == 1 else { exit(169) }
        filter.stringValue = ""
        filterTools(top:true)
        if (try? await shelf.panel("tools.now",key:"0",arg:4)) != nil { exit(170) }
        backdrop.layoutSubtreeIfNeeded()
        guard mini.window === sheet, !mini.isHidden else { exit(179) }
        performCommand(mini)
        await task?.value
        guard !running, !fromMini else { exit(180) }
    }

    func preview(_ parent: NSWindow) async throws {
        guard CommandLine.arguments.contains("--download-smoke") else { return }
        sheet.setContentSize(NSSize(width: 672, height: 530))
        backdrop.open(over: parent)
        parent.beginSheet(sheet, completionHandler: nil)
        let lists = try await shelf.panel("lists",scroll:-1)
        guard lists.rows.count == 5, let mix = lists.rows.first(where:{ $0.title == "周末去海边" }) else { exit(228) }
        render(lists)
        await illustrated?.value
        await withCheckedContinuation { done in snapshot(sheet, "lists") { done.resume() } }
        let mixed = try await shelf.panel("list.view",key:mix.key,scroll:0)
        guard mixed.rows.count == 6, mixed.reading?.kind == "list",
              let add = mixed.actions.first(where:{ $0.action == "list.catalog" }) else { exit(229) }
        render(mixed)
        await illustrated?.value
        await withCheckedContinuation { done in snapshot(sheet, "listdetail") { done.resume() } }
        guard let board = downloads, board.handles.count == 6 else { exit(232) }
        let origin = board.handles[0]
        let destination = board.handles[1]
        board.dragging = origin
        board.paintMove(origin,destination)
        guard board.handles[2].card?.highlighted == true, board.handles[3].card?.highlighted == false else { exit(233) }
        await withCheckedContinuation { done in snapshot(sheet, "listmove") { done.resume() } }
        guard board.cancelMove(), board.handles[1].card?.highlighted == false else { exit(234) }
        let catalog = try await shelf.panel(add.action,key:add.key,scroll:0)
        guard let select = catalog.rows.first?.actions.first(where:{ $0.action == "list.catalog.toggle" }) else { exit(230) }
        let chosen = try await shelf.panel(select.action,key:select.key,arg:select.arg,scroll:0)
        guard chosen.rows.first?.flags == 1 else { exit(231) }
        render(chosen)
        await illustrated?.value
        await withCheckedContinuation { done in snapshot(sheet, "listadd") { done.resume() } }
        for op in ["inbox", "tools", "account", "points", "storage", "listen", "playback", "sound", "transfers", "recent", "home.edit", "sync.center", "appearance"] {
            let nested = ["account", "points", "sound"].contains(op)
            let value = try await shelf.panel(op, arg: op == "listen" ? 30 : 0, scroll: nested ? 0 : -1)
            guard !value.rows.isEmpty else { exit(93) }
            render(value)
            let image = ["home.edit": "shortcuts", "sync.center": "sync"][op] ?? op
            await withCheckedContinuation { done in snapshot(sheet, image) { done.resume() } }
            if op == "account" {
                let old = sheet.appearance
                sheet.appearance = NSAppearance(named:.darkAqua)
                await withCheckedContinuation { done in snapshot(sheet, "accountnight") { done.resume() } }
                sheet.appearance = old
            }
            if op == "tools" {
                guard let first = toolGroups.first(where: { $0.id == "播放与声音" }),
                      let look = toolGroups.first(where: { $0.id == "外观与隐私" }) else { exit(159) }
                chooseCategory(look.tab)
                await withCheckedContinuation { done in snapshot(sheet, "toolslide") { done.resume() } }
                guard look.tab.selected, !look.box.isHidden, first.box.isHidden else { exit(160) }
                await withCheckedContinuation { done in snapshot(sheet, "toolstyle") { done.resume() } }
                chooseCategory(first.tab)
                filter.stringValue = "封面 缓存"
                filterTools(top: true)
                let shown = toolGroups.filter { !$0.box.isHidden }
                guard shown.count == 1, shown.first?.commands.first(where: { !$0.isHidden })?.command.action == "storage" else { exit(99) }
                guard soleTool?.command.action == "storage" else { exit(172) }
                await withCheckedContinuation { done in snapshot(sheet, "toolsearch") { done.resume() } }
                filter.stringValue = "锁屏"
                filterTools(top: true)
                guard soleTool == nil, suggestions.isHidden else { exit(173) }
                filter.stringValue = "自定义壁纸"
                filterTools(top: true)
                guard !suggestions.isHidden, soleTool == nil else { exit(174) }
                await withCheckedContinuation { done in snapshot(sheet, "toolempty") { done.resume() } }
                guard clearFilter(), suggestions.isHidden, let firstSuggestion else { exit(175) }
                suggest(firstSuggestion)
                guard filter.stringValue == "播放设置" else { exit(183) }
                guard soleTool?.command.action == "playback" else { exit(176) }
                guard clearFilter() else { exit(184) }
            }
            if op == "appearance" {
                if let sample = materialSample {
                    let point = sample.convert(NSPoint(x:sample.bounds.width*0.46,y:42),to:nil)
                    if let hover = NSEvent.mouseEvent(with:.mouseMoved,location:point,modifierFlags:[],
                        timestamp:ProcessInfo.processInfo.systemUptime,windowNumber:sheet.windowNumber,
                        context:nil,eventNumber:0,clickCount:0,pressure:0) {
                        sample.mouseEntered(with:hover)
                        await withCheckedContinuation { done in snapshot(sheet,"materialsample") { done.resume() } }
                        sample.mouseExited(with:hover)
                    }
                }
                guard let readingScale, readingScale.draft == 100 else { exit(165) }
                readingScale.preview(120)
                guard readingScale.draft == 120, ReadingStyle.current.percent == 100 else { exit(166) }
                readingScale.restore(.init(y: scroll.contentView.bounds.height * 0.50, key: nil),in: scroll)
                await withCheckedContinuation { done in snapshot(sheet, "readingscale") { done.resume() } }
                readingScale.revert()
                guard readingScale.draft == 100 else { exit(167) }
                let mini = try await shelf.panel("mini",scroll:0)
                render(mini)
                guard miniLayouts.count == 2, miniLayouts[0].selected else { exit(188) }
                for i in [1,0] {
                    for (action,value) in [("mini.line",i),("mini.pin",1-i),("mini.night",i)] {
                        let next = try await shelf.panel(action,arg:Int64(value),scroll:0)
                        guard refreshPreferences(next,changed:action) else { exit(189) }
                    }
                    let options = await shelf.miniOptions()
                    guard miniLayouts[i].selected, miniLayouts[i].nightSample == (i==1),
                          options == (i==1 ? 5:6) else { exit(190) }
                    if i==1 {
                        await withCheckedContinuation { done in snapshot(sheet,"miniprefs") { done.resume() } }
                    }
                }
            }
            if op == "playback" {
                guard let jump = preferences["playback.jump"], let auto = preferences["playback.next"] else { exit(156) }
                for (operation,number) in [("playback.jump",30),("playback.next",0),("playback.jump",15),("playback.next",1)] {
                    let new = try await shelf.panel(operation, arg: Int64(number), scroll: 0)
                    guard refreshPreferences(new, changed: operation), jump === preferences["playback.jump"],
                          auto === preferences["playback.next"] else { exit(157) }
                    if operation == "playback.next" && number == 0 {
                        guard auto.entry.at == 0, jump.entry.actions.first(where: { $0.tone == "selected" })?.arg == 30 else { exit(158) }
                        await withCheckedContinuation { done in snapshot(sheet, "playbackchoices") { done.resume() } }
                    }
                }
            }
            if op == "sound" {
                guard !back.isHidden, value.previous == "播放设置" else { exit(94) }
                for key in ["clear","original"] {
                    let choice = try await shelf.panel("sound.select", key:key, scroll:0)
                    guard choice.previous == "播放设置", refreshPreferences(choice,changed:"sound.select") else { exit(163) }
                    if key == "clear" {
                        await withCheckedContinuation { done in snapshot(sheet,"sounddetail") { done.resume() } }
                    }
                }
                let parent = try await shelf.panel("panel.back", scroll: 0)
                guard parent.title == "播放设置" else { exit(95) }
                render(parent,returning:true)
            }
        }
        dismiss()
    }

    func focusTools() -> Bool {
        guard sheet.sheetParent != nil, !filterBox.isHidden, !running else { return false }
        sheet.makeFirstResponder(filter)
        filter.selectText(nil)
        return true
    }

    private func filterTools(top: Bool, selecting: Bool = false) {
        guard !filterBox.isHidden else { return }
        let query = filter.stringValue.prefix(80).lowercased().split(whereSeparator: { $0.isWhitespace })
        func matches(_ words: String) -> Bool { query.allSatisfy { words.contains($0) } }
        func rank(_ key: CommandButton, in group: Group) -> Int {
            let words = [key.title, key.command.hint ?? "", key.command.keywords ?? ""].joined(separator:" ").lowercased()
            if matches(words) { return 2 }
            return matches(group.id + " " + words) ? 1 : 0
        }
        let best = toolGroups.flatMap { group in group.commands.map { rank($0,in:group) } }.max() ?? 0
        let groups = toolGroups.filter { group in
            best == 0 ? matches(group.words) : group.commands.contains { rank($0,in:group) == best }
        }
        if query.isEmpty && !groups.contains(where: { $0.id == selectedGroup }) {
            selectedGroup = groups.first?.id ?? ""
        }
        let all = !query.isEmpty && !selecting
        for group in toolGroups {
            let found = groups.contains { $0.tab === group.tab }
            group.tab.isHidden = !found
            group.tab.selected = found && (all ? groups.count == 1 : group.id == selectedGroup)
            group.tab.setAccessibilityValue(group.tab.selected ? 1 : 0)
            group.box.isHidden = !found || (!all && !group.tab.selected)
            for key in group.commands { key.isHidden = !found || rank(key,in:group) != best }
            group.grid?.arrange(search: !query.isEmpty)
        }
        refreshPlaying()
        let shown = groups.filter { !$0.box.isHidden }.flatMap { $0.commands }.filter { !$0.isHidden }
        soleTool = nil
        if !query.isEmpty, shown.count == 1, let key = shown.first, key.command.enter == true,
           key.command.confirm.isEmpty, key.command.prompt.isEmpty { soleTool = key }
        let empty = groups.isEmpty
        suggestions.isHidden = !empty
        scroll.isHidden = empty
        categories.isHidden = empty
        let chosen = toolGroups.first { $0.tab.selected }
        tabs.select(chosen?.tab, animate: selecting)
        if let chosen, selecting || groups.count == 1 { chosen.tab.scrollToVisible(chosen.tab.bounds) }
        let hint = soleTool == nil ? "按 ↓ 选择，Esc 清除搜索" : "按回车打开，Esc 清除搜索"
        note.stringValue = query.isEmpty || empty ? "" : "找到 " + String(shown.count) + " 个结果，" + hint
        if top {
            scroll.contentView.scroll(to: .zero)
            scroll.reflectScrolledClipView(scroll.contentView)
        }
    }

    private func setFilter(_ text: String) {
        guard !running, !filterBox.isHidden, !filter.isComposing else { return }
        sheet.makeFirstResponder(filter)
        filter.stringValue = text
        if let editor = filter.currentEditor() as? NSTextView {
            if editor.string != text { editor.string = text }
            editor.selectAll(nil)
        }
        filterTools(top:true)
    }

    @objc private func suggest(_ key: DeskButton) { setFilter(key.title) }
    @objc private func showAllTools() { setFilter("") }
    private func clearFilter() -> Bool {
        guard !running, !filterBox.isHidden, !filter.stringValue.isEmpty, !filter.isComposing else { return false }
        showAllTools()
        return true
    }

    private func installSuggestions() {
        suggestions.orientation = .vertical
        suggestions.insetGlass = true
        suggestions.alignment = .centerX
        suggestions.spacing = 11
        suggestions.edgeInsets = NSEdgeInsets(top:23,left:24,bottom:23,right:24)
        suggestions.isHidden = true
        suggestions.translatesAutoresizingMaskIntoConstraints = false
        backdrop.addSubview(suggestions)
        NSLayoutConstraint.activate([
            suggestions.centerXAnchor.constraint(equalTo:backdrop.centerXAnchor),
            suggestions.centerYAnchor.constraint(equalTo:scroll.centerYAnchor),
            suggestions.widthAnchor.constraint(equalToConstant: 326)
        ])
        let icon = DeskButton(title:"",target:nil,action:nil,kind:.soft,glyph:"search",height:54)
        icon.radius = 27
        icon.iconSize = 24
        icon.selected = true
        icon.setAccessibilityElement(false)
        icon.isEnabled = false
        icon.widthAnchor.constraint(equalToConstant:54).isActive = true
        suggestions.addArrangedSubview(icon)
        let title = NSTextField(labelWithString:"没找到相关设置")
        title.font = .systemFont(ofSize:18,weight:.semibold)
        title.textColor = Palette.ink
        suggestions.addArrangedSubview(title)
        let detail = NSTextField(labelWithString:"换个关键词，或试试这些常用功能")
        detail.textColor = Palette.secondary
        detail.font = .systemFont(ofSize:13)
        suggestions.addArrangedSubview(detail)
        let common = NSStackView()
        common.spacing = 8
        for term in ["播放设置","音效","外观","下载"] {
            let key = DeskButton(title:term,target:self,action:#selector(suggest(_:)),kind:.soft,height:34)
            if firstSuggestion == nil { firstSuggestion = key }
            common.addArrangedSubview(key)
        }
        suggestions.addArrangedSubview(common)
        let reset = DeskButton(title:"查看全部设置",target:self,action:#selector(showAllTools),kind:.link,height:30)
        suggestions.addArrangedSubview(reset)
    }

    @objc private func chooseCategory(_ sender: DeskButton) {
        guard !running, let group = toolGroups.first(where: { $0.tab === sender }) else { return }
        let prior = toolGroups.firstIndex { $0.id == selectedGroup } ?? 0
        let current = toolGroups.firstIndex { $0.tab === sender } ?? 0
        let different = selectedGroup != group.id || !sender.selected
        selectedGroup = group.id
        filterTools(top: true, selecting: true)
        if different {
            backdrop.layoutSubtreeIfNeeded()
            SettingsMotion.reveal(group.commands.filter { !$0.isHidden }, direction: prior <= current ? 1 : -1)
        }
    }

    private func moveCategory(_ tab: DeskButton, key: UInt16) -> Bool {
        let shown = toolGroups.filter { !$0.tab.isHidden }
        guard !running, let index = shown.firstIndex(where: { $0.tab === tab }) else { return false }
        var next = index
        switch key {
        case 124: // Right enters the action column.
            if !tab.selected { chooseCategory(tab) }
            if let first = shown[index].commands.first(where: { !$0.isHidden }) {
                first.scrollToVisible(first.bounds)
                sheet.makeFirstResponder(first)
            }
            return true
        case 125: next = min(index+1,shown.count-1)
        case 126: next = max(0,index-1)
        case 115: next = 0
        case 119: next = shown.count-1
        default: return false
        }
        let target = shown[next].tab
        sheet.makeFirstResponder(target)
        chooseCategory(target)
        return true
    }

    private func moveCommand(_ button: CommandButton, key: UInt16) -> Bool {
        let shown = toolGroups.filter { !$0.box.isHidden }
        guard !running else { return false }
        if let group = shown.first(where: { $0.commands.contains(button) }),
           group.grid?.columns == 2, let index = group.commands.firstIndex(of:button) {
            var next = index
            switch key {
            case 123 where index%2 == 1: next -= 1
            case 124 where index%2 == 0: next += 1
            case 125: next += 2
            case 126: next -= 2
            case 115: next = 0
            case 119: next = group.commands.count-1
            default: break
            }
            if next < 0 { return focusTools() }
            if next != index || key == 124 {
                if group.commands.indices.contains(next) {
                    let target = group.commands[next]
                    target.scrollToVisible(target.bounds)
                    sheet.makeFirstResponder(target)
                }
                return true
            }
        }
        if key == 123, let group = shown.first(where: { $0.commands.contains(button) }) {
            group.tab.scrollToVisible(group.tab.bounds)
            return sheet.makeFirstResponder(group.tab)
        }
        guard key == 125 || key == 126 else { return false }
        let items = shown.flatMap { $0.commands }.filter { !$0.isHidden }
        guard let index = items.firstIndex(of: button) else { return false }
        let next = index + (key == 125 ? 1 : -1)
        if next < 0 { return focusTools() }
        if items.indices.contains(next) {
            items[next].scrollToVisible(items[next].bounds)
            sheet.makeFirstResponder(items[next])
        }
        return true
    }

    func focusDownloads() -> Bool {
        guard sheet.isKeyWindow, transferSearch != nil, !transferField.isComposing else { return false }
        sheet.makeFirstResponder(transferField)
        transferField.selectText(nil)
        return true
    }

    private func findDownloads(immediate:Bool = false) {
        searchDelay?.cancel()
        guard transferSearch != nil, !transferField.isComposing else { return }
        pendingSearch = true
        searchDelay = Task { [weak self] in
            if !immediate {
                let remote = self?.transferSearch?.action == "list.catalog.search"
                try? await Task.sleep(nanoseconds: remote ? 350_000_000 : 180_000_000)
            }
            while !Task.isCancelled, let self, transferSearch != nil {
                if !running && !transferField.isComposing && sheet.attachedSheet == nil {
                    guard let command = transferSearch else { return }
                    pendingSearch = false
                    let text = transferField.stringValue.trimmingCharacters(in:.whitespacesAndNewlines)
                    if text == command.value { return }
                    guard text.unicodeScalars.count <= 120 else { note.stringValue = "请输入 120 字以内的关键词"; return }
                    request(command.action,key:command.action == "transfers" ? "live" : command.key,
                            value:text,arg:command.arg)
                    return
                }
                try? await Task.sleep(nanoseconds:60_000_000)
            }
        }
    }

    private func resetDownloadFilter() -> Bool {
        guard transferSearch != nil, !transferField.isComposing, !transferField.stringValue.isEmpty else { return false }
        sheet.makeFirstResponder(transferField)
        transferField.stringValue = ""
        transferField.currentEditor()?.string = ""
        findDownloads(immediate:true)
        return true
    }

    func controlTextDidChange(_ notification: Notification) {
        if let field = notification.object as? NSSearchField, field === transferField {
            findDownloads()
            return
        }
        if !filter.isComposing { filterTools(top: true) }
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy command: Selector) -> Bool {
        if control === transferField && !textView.hasMarkedText() {
            if command == #selector(NSResponder.cancelOperation(_:)) { return resetDownloadFilter() }
            if command == #selector(NSResponder.insertNewline(_:)) { findDownloads(immediate:true); return true }
            if command == #selector(NSResponder.moveDown(_:)) { downloads?.focusSelection(); return true }
        }
        guard !running, control === filter, !textView.hasMarkedText() else { return false }
        if command == #selector(NSResponder.cancelOperation(_:)) { return clearFilter() }
        let enter = command == #selector(NSResponder.insertNewline(_:))
        guard enter || command == #selector(NSResponder.moveDown(_:)) else { return false }
        if !suggestions.isHidden { sheet.makeFirstResponder(firstSuggestion); return true }
        if enter, let soleTool { performCommand(soleTool); return true }
        if let group = toolGroups.first(where: { !$0.box.isHidden && !$0.commands.isEmpty }),
           let button = group.commands.first(where: { !$0.isHidden }) {
            button.scrollToVisible(button.bounds)
            sheet.makeFirstResponder(button)
        }
        return true
    }

    private func clear(keepingDownloads:Bool = false) {
        if !keepingDownloads {
            searchDelay?.cancel()
            pendingSearch = false
            transferSearch = nil
            previousFilter = nil
            transferBox.isHidden = true
            transferField.stringValue = ""
        }
        transferMonitor?.cancel()
        transferMonitor = nil
        illustrated?.cancel()
        illustrated = nil
        downloads = nil
        soundControls = nil
        readingScale = nil
        preferences.removeAll()
        miniLayouts.removeAll()
        materialKeys.removeAll()
        materialSwitches.removeAll()
        activeCard = nil
        rowCount = 0
        tabs.select(nil, animate: false)
        toolGroups.removeAll()
        soleTool = nil
        suggestions.isHidden = true
        scroll.isHidden = false
        for v in tabs.arrangedSubviews { tabs.removeArrangedSubview(v); v.removeFromSuperview() }
        categories.isHidden = true
        bodyLeading.constant = 0
        bodyWidth.constant = 614
        filterBox.isHidden = true
        for v in list.arrangedSubviews { list.removeArrangedSubview(v); v.removeFromSuperview() }
    }

    private func endBatch() {
        batchActive = false
        stopBatch = false
        close.title = "完成"
    }

    @objc func dismiss() { endSheet(returning: false) }

    private func endSheet(returning: Bool) {
        task?.cancel()
        endBatch()
        running = false
        guard let parent = sheet.sheetParent else { return }
        if accessTicket != 0 {
            let key = accessTicket
            accessTicket = 0
            Task { [shelf] in _ = try? await shelf.panel("access.cancel", arg: key) }
        }
        fromMini = false
        parent.endSheet(sheet,returnCode: returning ? .OK : .cancel)
        backdrop.reset()
        filter.stringValue = ""
        selectedGroup = ""
        toolFocus = nil
        clear()
        dismissed()
    }
    @objc private func goBack() {
        if !running && !back.isHidden {
            request("panel.back", key: "", value: "", arg: 0)
        }
    }

    @objc private func closeRequested() {
        if downloads?.cancelMove() == true { return }
        if NSApp.currentEvent?.type == .keyDown, NSApp.currentEvent?.keyCode == 53,
           transferField.isComposing || resetDownloadFilter() || filter.isComposing || clearFilter() { return }
        if batchActive {
            stopBatch = true
            close.title = "正在停止…"
            return
        }
        if !running || !changingPassword { endSheet(returning: true) }
    }
    func windowShouldClose(_ sender: NSWindow) -> Bool { closeRequested(); return false }

    private func request(_ action: String, key: String, value: String, arg: Int64, image: URL? = nil) {
        guard !running else { return }
        if action == "discover" {
            dismiss()
            discovery()
            return
        }
        let position = rootRequest ? Int64(-1) : Int64(max(0,scroll.contentView.bounds.origin.y))
        editingPreference = action == "mini.line" || action == "appearance.material" || materialSwitches[action] != nil ||
            preferences[action] != nil || (soundControls != nil && action.hasPrefix("sound.")) ||
            (readingScale != nil && action == "appearance.font")
        running = true
        changingPassword = action == "account.password" || ["access.recover","access.renew","access.confirm","access.verified","access.register","access.prepare"].contains(action)
        if action.hasPrefix("transfers.") || action == "list.download" { downloadsEdited = true }
        if !editingPreference && !(action == "transfers" && key == "live") && action != transferSearch?.action {
            note.textColor = .secondaryLabelColor
            note.stringValue = changingPassword ? "正在提交，请稍候…" : "正在读取…"
        }
        task = Task { [weak self, shelf] in
            do {
                var data = try await shelf.panel(action, key: key, value: value, arg: arg, image: image, scroll: position)
                try Task.checkCancellation()
                if data.navigate == "verify", let retry = data.actions.first, let host = self?.sheet {
                    let proof = try await Verification(step: 3, prompt: data.next).ask(host)
                    try Task.checkCancellation()
                    data = try await shelf.panel(retry.action, key: retry.key, value: proof, arg: retry.arg, scroll: position)
                }
                try Task.checkCancellation()
                guard let self else { return }
                if data.navigate == "batch" {
                    batchActive = true
                    downloadsEdited = true
                    close.title = "停止后续"
                    clear()
                    let bar = DownloadMeter()
                    bar.widthAnchor.constraint(equalToConstant:606).isActive = true
                    bar.heightAnchor.constraint(equalToConstant:7).isActive = true
                    bar.setAccessibilityElement(true)
                    bar.setAccessibilityRole(.progressIndicator)
                    bar.setAccessibilityLabel(data.title)
                    list.addArrangedSubview(bar)
                    while data.navigate == "batch" {
                        bar.fraction = CGFloat(data.value)/10000
                        header.stringValue = data.title
                        note.stringValue = data.note
                        data = try await shelf.panel(stopBatch ? "batch.stop" : "batch.next",
                                                     key: data.next, scroll: 0)
                        try Task.checkCancellation()
                    }
                    endBatch()
                }
                if action.hasPrefix("sound.") {
                    let tools = await shelf.listeningTools()
                    try Task.checkCancellation()
                    listeningChanged(tools)
                }
                if action.hasPrefix("home.") {
                    let links = try await shelf.panel("home.links")
                    try Task.checkCancellation()
                    shortcutsChanged(links.actions)
                }
                if action == "mini" || action.hasPrefix("mini.") {
                    let layout = await shelf.miniOptions()
                    let timer = await shelf.timerOptions()
                    try Task.checkCancellation()
                    miniChanged(layout,timer)
                    sheet.appearance = sheet.sheetParent?.appearance
                }
                if action == "appearance" || action.hasPrefix("appearance.") {
                    let display = await shelf.displayStyle()
                    let options = await shelf.timerOptions()
                    try Task.checkCancellation()
                    styleChanged(display, options)
                    sheet.appearance = sheet.sheetParent?.appearance
                }
                if data.navigate == "save" {
                    let picker = NSSavePanel()
                    let records = data.value > 0
                    picker.nameFieldStringValue = records ? "Audnext-个人记录-\(data.value).json" : "Audnext-听书笔记.txt"
                    picker.allowedContentTypes = records ? [.json] : [.plainText]
                    picker.canCreateDirectories = true
                    picker.isExtensionHidden = false
                    picker.message = "导出的内容未加密，请选择安全的位置保存"
                    if data.flags == 1 {
                        picker.allowedContentTypes = [UTType(filenameExtension:"srt") ?? .plainText]
                        picker.nameFieldStringValue = "Audnext-校时字幕.srt"
                    }
                    let answer = await picker.beginSheetModal(for: sheet)
                    try Task.checkCancellation()
                    let output = answer == .OK && picker.url?.isFileURL == true ? picker.url?.path : nil
                    data = try await shelf.panel("export.save", key: data.next, value: output ?? "")
                    try Task.checkCancellation()
                }
                running = false
                if action == "records.remove" || action == "records.confirm" || action == "sync.apply" { recordsEdited = true }
                if action == "sync.apply" && data.flags == 51 { playbackStopped() }
                if data.navigate == "detail" { recordsEdited = false }
                if data.navigate == "saved" {
                    note.stringValue = data.note
                } else if data.navigate == "copy" {
                    NSPasteboard.general.clearContents()
                    note.stringValue = NSPasteboard.general.setString(data.note, forType: .string) ? (action.hasSuffix(".copy") ? "备注已复制" : "链接已复制") : "无法写入剪贴板"
                } else if data.navigate == "player.tool" && action == "tools.now" {
                    pendingTool = data
                    endSheet(returning: true)
                } else if !data.navigate.isEmpty {
                    dismiss()
                    navigate(data)
                } else if !refreshPreferences(data, changed: action) {
                    let anchor = action == "appearance.font" ? readingScale?.anchor : nil
                    let source = appearanceControl(action, arg)
                    let clip = scroll.contentView
                    let y = source.map { $0.convert($0.bounds, to:clip).minY - clip.bounds.minY }
                    let focused = source != nil && source === sheet.firstResponder
                    let selected = action == "appearance.theme" ? preferences[action]?.selectedIndex : nil
                    render(data,returning:action == "panel.back")
                    if let anchor { readingScale?.restore(anchor, in: scroll) }
                    if let selected { preferences[action]?.animateSelection(from:selected) }
                    if let y, let key = appearanceControl(action, arg) {
                        if focused { sheet.makeFirstResponder(key) }
                        clip.layoutSubtreeIfNeeded()
                        var bounds = clip.bounds
                        bounds.origin.y = key.convert(key.bounds,to:clip).minY - y
                        clip.scroll(to:clip.constrainBoundsRect(bounds).origin)
                        scroll.reflectScrolledClipView(clip)
                    }
                }
            } catch {
                guard let self, !Task.isCancelled else { return }
                endBatch()
                running = false
                if (error as? ShelfError)?.signedOut == true { dismiss(); failed(error); return }
                soundControls?.restoreSwitch()
                if action == "appearance.font" { readingScale?.revert() }
                if let option = preferences[action] { option.update(option.entry) }
                if let toggle = materialSwitches[action] { toggle.state = arg == 0 ? .on : .off }
                note.textColor = .systemRed
                note.stringValue = (error as? ShelfError)?.message ?? "读取失败，请重试"
            }
        }
    }

    @objc private func performCommand(_ button: CommandButton) {
        guard !running, button.window === sheet else { return }
        let op = button.command.action
        if (op == "appearance.material" || op == "mini.line") && button.selected { return }
        runCommand(button.command)
    }

    private func runCommand(_ c: PanelCommand) {
        guard !running, sheet.sheetParent != nil else { return }
        if !filterBox.isHidden { toolFocus = (c.action,c.arg) }
        if c.action == "avatar.choose" {
            let picker = NSOpenPanel()
            picker.canChooseDirectories = false
            picker.allowsMultipleSelection = false
            picker.allowedContentTypes = [.jpeg,.png,.webP]
            picker.message = "选择头像图片，在本机裁剪后再确认上传"
            picker.beginSheetModal(for: sheet) { [weak self] result in
                guard let self, result == .OK, let file = picker.url, sheet.sheetParent != nil else { return }
                request(c.action,key:c.key,value:"",arg:0,image:file)
            }
            return
        }
        if !c.confirm.isEmpty && !confirmChoice(c.label, c.confirm, c.label, destructive: c.tone == "remove") { return }
        var input = c.value
        var key = c.key
        if !c.prompt.isEmpty && ["list.create","list.rename","marks.add","marks.edit","notebook.edit"].contains(c.action) {
            guard let text = ReadingEditor().run(c) else { return }
            input = text
        } else if !c.prompt.isEmpty {
            let dialog = NSAlert()
            dialog.messageText = c.label
            dialog.informativeText = c.prompt
            let feedback = c.action == "feedback.send"
            let recovery = c.action == "access.recover"
            let wallet = c.action == "access.wallet"
            let binding = c.action == "account.telegram.bind" || c.action == "access.preview"
            let renewal = c.action == "points.preview" || c.action == "access.preview"
            let registering = c.action == "access.register"
            let preparing = c.action == "access.prepare" || c.action == "access.existing"
            let needs = Int(c.key) ?? 0
            let changing = c.action == "account.password" || recovery || registering
            let submit = feedback ? "提交至站点" : (renewal ? "预览期限" : (binding ? "确认绑定" : "确定"))
            let prepareTitle = (needs & 2) != 0 && c.action == "access.prepare" ? "发送验证码" : "下一步"
            if preparing { dialog.addButton(withTitle: prepareTitle) }
            else if registering { dialog.addButton(withTitle: "创建账号") }
            else { dialog.addButton(withTitle: recovery ? "确认重置密码" : (changing ? "保存新密码" : submit)) }
            dialog.addButton(withTitle: "取消")
            if preparing {
                let email = NSTextField()
                let invite = NSSecureTextField()
                let telegram = NSSecureTextField()
                var fields: [NSTextField] = []
                if (needs & 2) != 0 {
                    email.placeholderString = "邮箱地址"
                    fields.append(email)
                }
                invite.placeholderString = (needs & 1) != 0 ? "邀请码" : "邀请码（可选）"
                fields.append(invite)
                if (needs & 4) != 0 {
                    telegram.placeholderString = "12 位 Telegram 绑定码"
                    fields.append(telegram)
                }
                let area = NSView(frame: NSRect(x: 0, y: 0, width: 340, height: CGFloat(fields.count * 40 - 12)))
                for (n, box) in fields.reversed().enumerated() {
                    box.frame = NSRect(x: 0, y: CGFloat(n * 40), width: 340, height: 28)
                    box.setAccessibilityLabel(box.placeholderString ?? "")
                    area.addSubview(box)
                }
                dialog.accessoryView = area
                dialog.window.initialFirstResponder = fields.first
                defer { for box in fields { box.stringValue = "" } }
                guard dialog.runModal() == .alertFirstButtonReturn else { return }
                let info = ["email": email.stringValue, "invite": invite.stringValue, "telegram": telegram.stringValue]
                guard let data = try? JSONSerialization.data(withJSONObject: info) else { return }
                key = String(decoding: data, as: UTF8.self)
            } else if changing {
                let codeRequired = !registering || c.key == "email"
                let area = NSView(frame: NSRect(x: 0, y: 0, width: 340, height: codeRequired ? 108 : 68))
                func field(_ label: String, _ y: CGFloat) -> NSSecureTextField {
                    let entry = NSSecureTextField(frame: NSRect(x: 0, y: y, width: 340, height: 28))
                    entry.placeholderString = label
                    entry.setAccessibilityLabel(label)
                    area.addSubview(entry)
                    return entry
                }
                let first = registering ? "6 位邮箱验证码" : (recovery ? "43 位一次性恢复码" : "当前密码")
                let current = codeRequired ? field(first, 80) : NSSecureTextField()
                let next = field("新密码", 40)
                let confirmation = field("确认新密码", 0)
                dialog.accessoryView = area
                dialog.window.initialFirstResponder = codeRequired ? current : next
                defer { current.stringValue = ""; next.stringValue = ""; confirmation.stringValue = "" }
                guard dialog.runModal() == .alertFirstButtonReturn else { return }
                guard next.stringValue.utf8.elementsEqual(confirmation.stringValue.utf8) else {
                    note.textColor = .systemRed
                    note.stringValue = "两次输入的新密码不一致，请重新填写"
                    return
                }
                key = current.stringValue
                input = next.stringValue
            } else if binding || renewal || wallet || c.action == "account.email.verify" {
                let secret = NSSecureTextField(frame: NSRect(x: 0, y: 40, width: 340, height: 28))
                let code = NSSecureTextField(frame: NSRect(x: 0, y: 0, width: 340, height: 28))
                let area = NSView(frame: NSRect(x: 0, y: 0, width: 340, height: binding ? 68 : 28))
                if binding {
                    secret.placeholderString = "当前站点密码"
                    secret.setAccessibilityLabel("当前站点密码")
                    area.addSubview(secret)
                }
                code.placeholderString = wallet ? "当前站点密码" : (renewal ? "续期码" : (binding ? "12 位绑定码" : "6 位邮箱验证码"))
                code.setAccessibilityLabel(code.placeholderString!)
                area.addSubview(code)
                dialog.accessoryView = area
                dialog.window.initialFirstResponder = binding ? secret : code
                defer { secret.stringValue = ""; code.stringValue = "" }
                guard dialog.runModal() == .alertFirstButtonReturn else { return }
                if binding { key = code.stringValue }
                input = binding ? secret.stringValue : code.stringValue
            } else if feedback {
                let scroll = NSTextView.scrollableTextView()
                scroll.frame = NSRect(x:0,y:0,width:388,height:136)
                guard let field = scroll.documentView as? NSTextView else { return }
                field.isRichText = false
                field.isAutomaticLinkDetectionEnabled = false
                field.font = .systemFont(ofSize: 14)
                field.string = c.value
                dialog.accessoryView = scroll
                dialog.window.initialFirstResponder = field
                guard dialog.runModal() == .alertFirstButtonReturn else { return }
                input = field.string
            } else {
                let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 340, height: 28))
                field.stringValue = c.value
                dialog.accessoryView = field
                dialog.window.initialFirstResponder = field
                guard dialog.runModal() == .alertFirstButtonReturn else { return }
                input = field.stringValue
            }
        }
        request(c.action, key: key, value: input, arg: c.arg)
    }

    private func line(_ text: String, width: CGFloat, size: CGFloat, bold: Bool = false) -> NSTextField {
        let v = NSTextField(wrappingLabelWithString: text)
        v.textColor = Palette.ink
        v.preferredMaxLayoutWidth = width
        v.widthAnchor.constraint(equalToConstant: width).isActive = true
        v.font = .systemFont(ofSize: ReadingStyle.text(size), weight: bold ? .semibold : .regular)
        v.isSelectable = true
        return v
    }

    private func appearanceControl(_ action: String, _ arg: Int64) -> NSControl? {
        switch action {
        case "appearance.theme": return preferences[action]?.choice(arg)
        case "appearance.material": return materialKeys.first { $0.command.arg == arg }
        default: return materialSwitches[action]
        }
    }

    private func materialChoices(_ item: PanelEntry, in box: NSStackView) {
        let commands = item.actions
        let mini = item.flags == 74
        let styles = NSStackView()
        styles.spacing = 12
        for command in commands where command.action == "appearance.material" || (mini && command.action == "mini.line") {
            let button = CommandButton(command, self, #selector(performCommand(_:)), menu: true)
            if mini {
                miniLayouts.append(button)
                button.nightSample = item.at == 1
            } else { materialKeys.append(button) }
            button.menuArrow = { [weak self] _,code in
                guard let self, !running, [123,124,115,119].contains(code) else { return false }
                let keys = mini ? miniLayouts : materialKeys
                guard keys.count == 2 else { return false }
                let next = keys[code == 123 || code == 115 ? 0:1]
                sheet.makeFirstResponder(next)
                next.scrollToVisible(next.bounds)
                performCommand(next)
                return true
            }
            button.controlHeight = mini ? 137 : 114
            button.radius = 17
            button.widthAnchor.constraint(equalToConstant: 284).isActive = true
            button.setAccessibilityRole(.radioButton)
            button.setAccessibilityValue(button.selected ? 1 : 0)
            styles.addArrangedSubview(button)
        }
        box.addArrangedSubview(styles)
        if mini { return }
        if !Glass.classic && !Glass.clear && Glass.flags & AUD_MATERIAL_OPAQUE == 0 {
            box.addArrangedSubview(line("系统已限制透明效果，当前显示实色背景。", width: 580, size: 12))
        }
        let options = NSStackView()
        options.spacing = 12
        for command in commands where command.action != "appearance.material" {
            let toggle = GlassSwitch(frame: .zero)
            toggle.tag = command.action == "appearance.transparency" ? 0 : 1
            toggle.state = command.arg == 0 ? .on : .off
            toggle.target = self
            toggle.action = #selector(changeMaterial(_:))
            let title = toggle.tag == 0 ? "降低透明度" : "减弱动效"
            let label = NSTextField(labelWithString: title)
            label.textColor = Palette.ink
            label.font = .systemFont(ofSize: ReadingStyle.text(13), weight: .medium)
            label.tag = toggle.tag
            label.addGestureRecognizer(NSClickGestureRecognizer(target:self, action:#selector(tapMaterialLabel(_:))))
            materialSwitches[command.action] = toggle
            toggle.setAccessibilityLabel(title)
            let row = NSStackView(views: [label,NSView(),toggle.surface])
            row.alignment = .centerY
            row.widthAnchor.constraint(equalToConstant: 284).isActive = true
            row.edgeInsets = NSEdgeInsets(top: 4, left: 5, bottom: 0, right: 5)
            options.addArrangedSubview(row)
        }
        if !options.arrangedSubviews.isEmpty { box.addArrangedSubview(options) }
    }

    @objc private func tapMaterialLabel(_ sender: NSClickGestureRecognizer) {
        guard !running, let label = sender.view as? NSTextField,
              let key = materialSwitches.values.first(where: { $0.tag == label.tag }), key.isEnabled else { return }
        key.state = key.state == .on ? .off : .on
        changeMaterial(key)
    }

    @objc private func changeMaterial(_ sender: NSSwitch) {
        let action = sender.tag == 0 ? "appearance.transparency" : "appearance.motion"
        let value: Int64 = sender.state == .on ? 1 : 0
        if running { sender.state = value == 0 ? .on : .off; return }
        request(action, key: "", value: "", arg: value)
    }

    private func actions(_ commands: [PanelCommand], in stack: NSStackView, width: CGFloat, insetCard: Bool = false) {
        var row = NSStackView()
        var used: CGFloat = 0
        var tabs = false
        for command in commands {
            let tab = command.tone == "tab" || command.tone == "activeTab"
            if tabs && !tab { row = NSStackView(); used = 0 }
            tabs = tab
            let b = CommandButton(command, self, #selector(performCommand(_:)), insetCard: insetCard)
            let natural = b.intrinsicContentSize.width
            if natural > width {
                b.widthAnchor.constraint(equalToConstant: width).isActive = true
                b.toolTip = command.label
            }
            let w = min(width,natural) + 7
            if used + w > width { row = NSStackView(); used = 0 }
            if used == 0 { stack.addArrangedSubview(row); row.spacing = 7 }
            row.addArrangedSubview(b)
            used += w
        }
    }

    @objc private func selectPeriod(_ sender: NSButton) {
        if !running { note.stringValue = sender.toolTip ?? "" }
    }

    private func addJournal(_ data: PanelData) {
        let hours = data.flags == 32
        let cols = hours ? 6 : 7
        let width: CGFloat = hours ? 95 : 80
        let calendar = NSStackView()
        calendar.orientation = .vertical
        calendar.alignment = .leading
        calendar.spacing = 6
        func newLine() -> NSStackView {
            let row = NSStackView()
            row.orientation = .horizontal
            row.spacing = 6
            calendar.addArrangedSubview(row)
            return row
        }
        if !hours {
            let days = newLine()
            for day in ["一","二","三","四","五","六","日"] {
                let label = NSTextField(labelWithString: day)
                label.alignment = .center
                label.textColor = .secondaryLabelColor
                label.widthAnchor.constraint(equalToConstant: width).isActive = true
                days.addArrangedSubview(label)
            }
        }
        let offset = hours ? 0 : min(6, max(0,Int(data.value)))
        let cells = data.rows.filter { $0.flags == data.flags }
        var row = newLine()
        for index in 0..<(offset + cells.count) {
            if index > 0 && index % cols == 0 { row = newLine() }
            if index < offset {
                let spacer = NSView()
                spacer.widthAnchor.constraint(equalToConstant: width).isActive = true
                row.addArrangedSubview(spacer)
                continue
            }
            let cell = cells[index - offset]
            let b = NSButton(title: cell.title + "\n" + cell.info, target: self, action: #selector(selectPeriod(_:)))
            b.isBordered = false
            b.bezelStyle = .regularSquare
            b.cell?.wraps = true
            b.font = .monospacedDigitSystemFont(ofSize: 12, weight: cell.at > 0 ? .medium : .regular)
            b.alignment = .center
            b.wantsLayer = true
            b.layer?.cornerRadius = 8
            b.layer?.backgroundColor = cell.at > 0 ?
                NSColor.systemTeal.withAlphaComponent(0.12 + CGFloat(cell.at) * 0.0036).cgColor :
                NSColor.secondaryLabelColor.withAlphaComponent(0.08).cgColor
            b.toolTip = cell.detail
            b.setAccessibilityLabel(cell.detail)
            b.widthAnchor.constraint(equalToConstant: width).isActive = true
            b.heightAnchor.constraint(equalToConstant: 45).isActive = true
            row.addArrangedSubview(b)
        }
        list.addArrangedSubview(calendar)
    }

    // The passive read never creates a navigation entry or sends an action
    // for a task. Keep focus and scroll stable when only byte counts change.
    private func monitorTransfers(_ initial: PanelData) {
        // This cache belongs only to this presentation. Never reuse it
        // after switching editions, changing accounts or dismissing.
        var images = [String:Data]()
        for row in initial.rows { images[row.key] = row.cover }
        transferMonitor = Task { [weak self, shelf] in
            var delay = max(1,initial.transfers?.refresh ?? 1)
            while !Task.isCancelled {
                do {
                    try await Task.sleep(nanoseconds: UInt64(delay)*1_000_000_000)
                    delay = 1
                    guard let self, self.sheet.sheetParent != nil else { return }
                    guard !running, !pendingSearch, !transferField.isComposing, sheet.attachedSheet == nil, NSEvent.pressedMouseButtons == 0 else { continue }
                    var next = try await shelf.panel("transfers.monitor",value: initial.transfers?.query ?? "", arg: initial.value, retained:images)
                    try Task.checkCancellation()
                    guard !running, !pendingSearch, !transferField.isComposing, sheet.attachedSheet == nil, NSEvent.pressedMouseButtons == 0 else { continue }
                    guard let summary = next.transfers else { return }
                    let stable = downloads?.update(next) == true
                    if !stable {
                        next.previous = initial.previous
                        next.offset = Int64(max(0,scroll.contentView.bounds.origin.y))
                        render(next)
                        return
                    }
                    note.stringValue = next.note
                    note.toolTip = next.note
                    if summary.refresh == 0 { return }
                    delay = summary.refresh
                } catch {
                    guard let self, !Task.isCancelled else { return }
                    if (error as? ShelfError)?.signedOut == true { dismiss(); failed(error) }
                    else { note.stringValue = "自动更新已暂停。点刷新可重试。" }
                    return
                }
            }
        }
    }

    private func appendCategory(_ item: PanelEntry) {
        let symbols = ["volume","bookmark","download","history","user-round","sun","book-open","headphones"]
        let standard = (61...68).contains(item.flags)
        let glyph = standard ? symbols[item.flags-61] : "bell"
        let tab = SettingsCategory(title: item.title, target: self, action: #selector(chooseCategory(_:)),
                                   kind: .rail, glyph: glyph, height: 41, size: 14)
        tab.selectionBehind = true
        tab.setAccessibilityRole(.radioButton)
        tab.navigate = { [weak self] key, code in self?.moveCategory(key, key: code) ?? false }
        tab.inset = 12
        tab.gap = 10
        tab.widthAnchor.constraint(equalToConstant: 146).isActive = true
        tabs.addArrangedSubview(tab)
        let box = NSStackView()
        box.orientation = .vertical
        box.spacing = 8
        box.alignment = .leading
        box.edgeInsets = NSEdgeInsets(top: 6,left: 0,bottom: 6,right: 0)
        let title = line(item.title, width: 434, size: 18, bold: true)
        box.addArrangedSubview(title)
        box.setCustomSpacing(14, after: title)
        let grid: PlayingGrid?
        if item.flags == 68, let playback, let first = item.actions.first,
           let token = UInt64(first.key), token != 0 {
            let card = PlayingSettings(player:playback,token:token)
            card.available = { [weak self] in self?.running == false }
            activeCard = card
            box.addArrangedSubview(card)
            let matrix = PlayingGrid(frame:.zero)
            box.addArrangedSubview(matrix)
            grid = matrix
        } else {
            grid = nil
            for value in [item.info,item.detail] where !value.isEmpty {
                let detail = line(value,width: 425,size: 13)
                detail.textColor = Palette.secondary
                box.addArrangedSubview(detail)
            }
        }
        var commands = [CommandButton]()
        var words = [item.title,item.info,item.detail,standard ? item.key : ""]
        for command in item.actions {
            words.append(command.label)
            words.append(command.hint ?? "")
            words.append(command.keywords ?? "")
            let button = CommandButton(command,self,#selector(performCommand(_:)),menu: true)
            button.menuArrow = { [weak self] key, code in self?.moveCommand(key, key: code) ?? false }
            button.controlHeight = 68
            if let grid { grid.addSubview(button) }
            else {
                button.widthAnchor.constraint(equalToConstant: 434).isActive = true
                box.addArrangedSubview(button)
            }
            commands.append(button)
        }
        toolGroups.append(Group(words: words.joined(separator: " ").lowercased(), box: box, tab: tab,
                                commands: commands, grid: grid, id: item.title))
        list.addArrangedSubview(box)
    }

    private func refreshPreferences(_ data: PanelData, changed action: String) -> Bool {
        if let soundControls, action.hasPrefix("sound."), soundControls.apply(data) {
            note.stringValue = data.note
            note.textColor = Palette.secondary
            return true
        }
        // Changing theme also rewrites the confirmation for saving to the account.
        guard action != "appearance.theme", preferences[action] != nil || action == "mini.line",
              header.stringValue == data.title, rowCount == data.rows.count,
              !data.rows.contains(where: { $0.actions.contains { $0.action == "bedtime.play" } })
        else { return false }
        let changed = data.rows.filter { PreferenceRow.accepts($0) }
        guard changed.count == preferences.count, changed.allSatisfy({
            preferences[$0.actions[0].action]?.matches($0) == true
        }) else { return false }
        note.stringValue = data.note
        note.textColor = Palette.secondary
        if action.hasPrefix("mini."), let layouts = data.rows.first(where: { $0.flags == 74 }) {
            guard layouts.actions.count == miniLayouts.count else { return false }
            for (key,cmd) in zip(miniLayouts,layouts.actions) {
                key.nightSample = layouts.at == 1
                let selected = cmd.tone == "selected"
                if selected && !key.selected { key.finishPopover() }
                key.selected = selected
                key.setAccessibilityValue(selected ? 1:0)
            }
        }
        for row in changed { preferences[row.actions[0].action]?.update(row) }
        return true
    }

    private func render(_ data: PanelData, returning: Bool = false) {
        if data.flags == 21 { profileChanged(data.rows.first?.title ?? "", data.picture) }
        let change = !rootRequest && header.stringValue != data.title &&
            (returning || data.flags == 61 || data.previous?.isEmpty == false)
        rootRequest = false
        if data.flags == 41 { accessTicket = data.value }
        if fromMini && !batchActive { close.title = "回到小窗" }
        let parent = data.previous ?? ""
        back.isHidden = parent.isEmpty
        back.toolTip = "返回" + parent + "  (⌘[)"
        back.setAccessibilityLabel("返回" + parent)
        header.stringValue = data.title
        note.stringValue = data.note
        note.textColor = Palette.secondary
        let scope = data.reading?.kind ?? (data.transfers != nil ? "transfers" : "")
        let searchable = data.transfers != nil || data.actions.contains { $0.tone == "search" }
        let oldTab = boardScope == scope ? previousFilter : nil
        clear(keepingDownloads: searchable && scope == boardScope)
        boardScope = scope
        rowCount = data.rows.count
        let tools = data.flags == 61
        let isSettings = data.flags == 21 || data.flags == 22 || data.rows.contains { (70...74).contains($0.flags) }
        let miniPage = data.rows.first?.flags == 74
        list.spacing = miniPage ? 8 : 11
        list.edgeInsets = NSEdgeInsets(top: miniPage ? 4 : 8, left: 0, bottom: miniPage ? 7 : 12, right: 0)
        filterBox.isHidden = !tools
        categories.isHidden = !tools
        if tools {
            bodyLeading.constant = 180
            bodyWidth.constant = 434
        }
        if searchable {
            let placeholder = data.reading?.placeholder ?? "搜索本机下载"
            transferField.entryHint = placeholder + "  ⌘F"
            transferField.setAccessibilityLabel(placeholder)
        }
        if let reading = data.reading {
            transferSearch = data.actions.first { $0.tone == "search" }
            transferBox.isHidden = transferSearch == nil
            if searchable && !pendingSearch && !transferField.isComposing &&
               transferField.stringValue.trimmingCharacters(in:.whitespacesAndNewlines) != reading.query {
                transferField.stringValue = reading.query
                transferField.currentEditor()?.string = reading.query
            }
            let board = PanelBoard(data, nil, in: list, previous: oldTab) { [weak self] command in
                self?.runCommand(command)
            }
            previousFilter = data.actions.first { $0.tone == "activeTab" }?.arg
            downloads = board
            if !board.artwork.isEmpty {
                illustrated = Task { [weak self, weak board, shelf] in
                    try? await Task.sleep(nanoseconds: 60_000_000)
                    guard !Task.isCancelled, let board, self?.downloads === board else { return }
                    // Fill the same four slots as the main shelf, in visual
                    // order. One authorized result can supply several rows.
                    var seen = Set<String>()
                    var keys = board.artwork.map { $0.0 }.filter { seen.insert($0).inserted }.makeIterator()
                    await withTaskGroup(of: (String,Data?).self) { group in
                        for _ in 0..<4 {
                            guard let key = keys.next() else { break }
                            group.addTask { (key, try? await shelf.thumbnail(key)) }
                        }
                        while let (key,bytes) = await group.next() {
                            guard !Task.isCancelled, self?.downloads === board else {
                                group.cancelAll()
                                return
                            }
                            if let next = keys.next() {
                                group.addTask { (next, try? await shelf.thumbnail(next)) }
                            }
                            guard let bytes, let cover = NSImage(data:bytes) else { continue }
                            for (other,picture) in board.artwork where other == key {
                                picture.image = cover
                                picture.contentTintColor = nil
                            }
                        }
                    }
                }
            }
        } else if let summary = data.transfers {
            transferBox.isHidden = false
            transferSearch = data.actions.first { !$0.prompt.isEmpty }
            if !pendingSearch && !transferField.isComposing &&
               transferField.stringValue.trimmingCharacters(in:.whitespacesAndNewlines) != summary.query {
                transferField.stringValue = summary.query
                transferField.currentEditor()?.string = summary.query
            }
            let board = PanelBoard(data, summary, in: list, previous: previousFilter) { [weak self] command in
                self?.runCommand(command)
            }
            previousFilter = data.actions.first(where: { $0.tone == "activeTab" })?.arg
            downloads = board
        } else if data.flags == 75 {
            actions(data.actions,in:list,width:604)
            downloads = PanelBoard(data,nil,in:list,previous:nil) { [weak self] command in
                self?.runCommand(command)
            }
        } else if data.flags == 21, let user = data.rows.first, user.flags == 21 {
            let card = PanelCard()
            card.insetGlass = true
            card.orientation = .horizontal
            card.alignment = .centerY
            card.spacing = 14
            card.edgeInsets = NSEdgeInsets(top:12,left:17,bottom:12,right:17)
            card.widthAnchor.constraint(equalToConstant:614).isActive = true
            card.heightAnchor.constraint(greaterThanOrEqualToConstant:88).isActive = true
            let photo = NSImageView()
            photo.widthAnchor.constraint(equalToConstant:64).isActive = true
            photo.heightAnchor.constraint(equalToConstant:64).isActive = true
            photo.wantsLayer = true
            photo.layer?.cornerRadius = 32
            photo.layer?.masksToBounds = true
            photo.setAccessibilityLabel("账号头像")
            if let bytes = data.picture, let image = NSImage(data:bytes) {
                photo.image = image
                photo.imageScaling = .scaleProportionallyUpOrDown
            } else {
                photo.image = Artwork.icon("user-round",36)
                photo.imageScaling = .scaleNone
                photo.contentTintColor = Palette.accent
                photo.layer?.backgroundColor = Palette.soft.cgColor
            }
            let name = NSTextField(labelWithString:user.title)
            name.font = .systemFont(ofSize: ReadingStyle.text(18), weight:.semibold)
            name.textColor = Palette.ink
            name.lineBreakMode = .byTruncatingTail
            name.isSelectable = true
            name.setContentCompressionResistancePriority(.defaultLow,for:.horizontal)
            let role = NSTextField(labelWithString:user.info)
            role.font = .systemFont(ofSize:13,weight:.medium)
            role.textColor = Palette.accent
            let labels = NSStackView(views:[name,role])
            labels.orientation = .vertical
            labels.alignment = .leading
            labels.spacing = 4
            labels.setContentHuggingPriority(.defaultLow,for:.horizontal)
            let commands = NSStackView()
            commands.orientation = .vertical
            commands.alignment = .trailing
            commands.spacing = 6
            actions(data.actions,in:commands,width:310,insetCard:true)
            card.addArrangedSubview(photo)
            card.addArrangedSubview(labels)
            card.addArrangedSubview(NSView())
            card.addArrangedSubview(commands)
            list.addArrangedSubview(card)
        } else if let bytes = data.picture, let image = NSImage(data: bytes) {
            let photo = NSImageView(image:image)
            let side: CGFloat = data.flags == 22 ? 202 : 78
            photo.widthAnchor.constraint(equalToConstant: side).isActive = true
            photo.heightAnchor.constraint(equalToConstant: side).isActive = true
            photo.imageScaling = .scaleProportionallyUpOrDown
            photo.wantsLayer = true
            photo.layer?.cornerRadius = data.flags == 22 ? 12 : side/2
            photo.layer?.masksToBounds = true
            photo.setAccessibilityLabel(data.flags == 22 ? "裁剪预览" : "账号头像")
            let commands = NSStackView()
            commands.orientation = .vertical
            commands.alignment = .leading
            actions(data.actions, in: commands, width: 580-side)
            let group = NSStackView(views:[photo,commands])
            group.spacing = 16
            list.addArrangedSubview(group)
        } else if data.flags == 69, let panel = SoundSettings(data,in: list) {
            panel.perform = { [weak self, weak panel] command in
                guard let self, let panel, soundControls === panel, !running, sheet.sheetParent != nil,
                      command.confirm.isEmpty, command.prompt.isEmpty else { return false }
                request(command.action,key:command.key,value:command.value,arg:command.arg)
                return true
            }
            soundControls = panel
        } else {
            actions(data.actions, in: list, width: 604)
        }
        var plotted = false
        for item in data.rows where data.flags != 69 && data.flags != 75 && data.transfers == nil && data.reading == nil {
            if data.flags == 21 && item.flags == 21 { continue }
            if (data.flags == 31 || data.flags == 32) && item.flags == data.flags {
                if !plotted { addJournal(data); plotted = true }
                continue
            }
            if tools {
                appendCategory(item)
                continue
            }
            let box = PanelCard()
            box.highlighted = item.flags == 1
            box.insetGlass = isSettings
            box.orientation = .vertical
            box.alignment = .leading
            box.spacing = miniPage ? 6 : 8
            let padding: CGFloat = miniPage ? 10 : 15
            box.edgeInsets = NSEdgeInsets(top: padding, left: 17, bottom: padding, right: 17)
            box.widthAnchor.constraint(equalToConstant: 614).isActive = true
            if let scale = ReadingScale(item, in: box) {
                scale.previewing = { [weak self, saved = data.note] preview in
                    let label = preview ? "正在预览阅读字号，松开滑杆后应用到本机" : saved
                    self?.note.stringValue = label
                    self?.note.toolTip = label
                }
                scale.apply = { [weak self, weak scale] value in
                    guard let self, let scale, !running, readingScale === scale, sheet.sheetParent != nil else { return false }
                    request("appearance.font", key: "", value: "", arg: value)
                    return true
                }
                readingScale = scale
                list.addArrangedSubview(box)
                continue
            }
            if PreferenceRow.accepts(item) {
                let setting = PreferenceRow(item, in: box)
                setting.perform = { [weak self, weak setting] command in
                    guard let self, let setting, !running, preferences[command.action] === setting,
                          sheet.sheetParent != nil else { return false }
                    request(command.action, key: command.key, value: command.value, arg: command.arg)
                    return true
                }
                preferences[setting.action] = setting
                list.addArrangedSubview(box)
                continue
            }
            if let emblem = item.emblem {
                let icon = NSImageView()
                icon.contentTintColor = Palette.accent
                icon.image = Artwork.icon(emblem,18)
                icon.imageScaling = .scaleProportionallyUpOrDown
                icon.widthAnchor.constraint(equalToConstant: 18).isActive = true
                icon.heightAnchor.constraint(equalToConstant: 18).isActive = true
                let title = line(item.title, width: item.meter == nil ? 550 : 435, size: 15, bold: true)
                if item.flags == 1 { title.textColor = Palette.accent }
                let row = NSStackView(views: [icon,title])
                row.spacing = 10
                if let meter = item.meter {
                    let info = line(item.info,width: 107,size: 12)
                    info.alignment = .right
                    info.textColor = Palette.accent
                    row.addArrangedSubview(info)
                    box.addArrangedSubview(row)
                    let progress = DownloadMeter()
                    progress.widthAnchor.constraint(equalToConstant: 580).isActive = true
                    progress.heightAnchor.constraint(equalToConstant: 4).isActive = true
                    progress.fraction = CGFloat(meter.fraction)/10000
                    progress.setAccessibilityLabel("已收听 · " + item.title)
                    box.addArrangedSubview(progress)
                } else { box.addArrangedSubview(row) }
            } else if !item.title.isEmpty {
                let title = line(item.title, width: 580, size: 15, bold: true)
                if item.flags == 1 { title.textColor = Palette.accent }
                box.addArrangedSubview(title)
            }
            if !item.info.isEmpty && item.meter == nil {
                let info = line(item.info, width: 580, size: 12)
                info.textColor = Palette.secondary
                box.addArrangedSubview(info)
            }
            if !item.detail.isEmpty { box.addArrangedSubview(line(item.detail, width: 580, size: 14)) }
            if item.flags == 70 || item.flags == 74 { materialChoices(item, in: box) }
            else { actions(item.actions, in: box, width: 580, insetCard: true) }
            list.addArrangedSubview(box)
        }
        if tools { filterTools(top: false) }
        if data.transfers == nil && data.reading == nil { previousFilter = nil }
        if let summary = data.transfers, summary.refresh > 0 { monitorTransfers(data) }
        list.layoutSubtreeIfNeeded()
        let clip = scroll.contentView
        let position = min(CGFloat(data.offset ?? 0), max(0, list.bounds.height - clip.bounds.height))
        clip.scroll(to: NSPoint(x: 0, y: position))
        scroll.reflectScrolledClipView(clip)
        SettingsMotion.page(header:header,body:list,note:note,rail:tabs,returning:returning,animate:change)
        if tools {
            let shown = toolGroups.filter { !$0.box.isHidden }.flatMap { $0.commands }.filter { !$0.isHidden }
            if let (target,arg) = toolFocus,
               let button = shown.first(where: { $0.command.action == target && $0.command.arg == arg }) {
                sheet.makeFirstResponder(button)
                button.scrollToVisible(button.bounds)
            } else { sheet.makeFirstResponder(filter) }
            toolFocus = nil
            if position == 0 { SettingsMotion.reveal(shown) }
        }
    }
}
