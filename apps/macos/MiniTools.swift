import AppKit

/// The folded player stays at its anchored size. Its six keys display
/// live transport values and open the very same controls as the large dock.
@MainActor
final class MiniTools: NSObject {
    private final class Key: DeskButton, SettingsSurface {
        private let lens = GlassLens()
        private let rise = GlassSpring()
        var palette: UInt32 = 0
        var move: (UInt16) -> Bool = { _ in false }
        var detail = "" {
            didSet {
                guard detail != oldValue else { return }
                needsDisplay = true
                toolTip = title + " · " + detail
                setAccessibilityValue(detail)
            }
        }
        override var hovering: Bool {
            didSet {
                if hovering != oldValue { rise.set(hovering ? 1:0,in:self,curve:AUD_SPRING_CONTROL) }
            }
        }
        override var acceptsFirstResponder: Bool { isEnabled }
        override func keyDown(with event: NSEvent) {
            if event.modifierFlags.intersection([.command,.control,.option,.shift]).isEmpty {
                if event.keyCode == 36 || event.keyCode == 76 { performClick(nil); return }
                if move(event.keyCode) { return }
            }
            super.keyDown(with:event)
        }
        override func draw(_ dirtyRect: NSRect) {
            drawSettingsTile(lens,palette:palette,hint:detail,activation:rise.value,compact:true)
        }
    }

    private let popup = NSPopover()
    private let stack = NSStackView()
    private let now = NSTextField(labelWithString:"")
    private let player: PlaybackController
    private var keys = [Key]()
    private var token: UInt64 = 0
    private var revision = 0
    var select: (String) -> Void = { _ in }
    private static let tools: [(String,String,String,UInt32)] = [
        ("speed","播放倍速","audio-lines",0), ("skip","片头片尾","skip-forward",2),
        ("sound","音效","equalizer",1), ("timer","定时关闭","timer",4),
        ("volume","应用音量","volume",5), ("settings","全部设置","settings",6)
    ]

    init(_ player: PlaybackController) {
        self.player = player
        super.init()
        stack.orientation = .vertical
        stack.spacing = 8
        stack.alignment = .leading
        stack.edgeInsets = NSEdgeInsets(top:16,left:16,bottom:16,right:16)
        let label = NSTextField(labelWithString:"播放工具")
        label.font = .systemFont(ofSize:17,weight:.semibold)
        label.textColor = Palette.ink
        now.font = .systemFont(ofSize:13)
        now.textColor = Palette.secondary
        now.lineBreakMode = .byTruncatingTail
        now.setContentCompressionResistancePriority(.defaultLow,for:.horizontal)
        let heading = NSStackView(views:[label,NSView(),now])
        heading.alignment = .centerY
        heading.widthAnchor.constraint(equalToConstant:346).isActive = true
        stack.addArrangedSubview(heading)
        stack.setCustomSpacing(12,after:heading)
        for row in 0..<3 {
            let line = NSStackView()
            line.spacing = 8
            for col in 0..<2 {
                let index = row*2+col
                let (_,title,icon,colour) = Self.tools[index]
                let control = Key(title:title,target:self,action:#selector(choose(_:)),kind:.plain,glyph:icon,height:62)
                control.palette = colour
                control.widthAnchor.constraint(equalToConstant:169).isActive = true
                control.radius = 17
                control.tag = index
                control.setAccessibilityLabel(title)
                control.move = { [weak self] code in self?.move(from:index,key:code) ?? false }
                line.addArrangedSubview(control)
                keys.append(control)
            }
            stack.addArrangedSubview(line)
        }
        stack.frame.size = NSSize(width:378,height:stack.fittingSize.height)
    }

    private func move(from index:Int,key:UInt16) -> Bool {
        var next = index
        switch key {
        case 123: if index%2 == 1 { next -= 1 }
        case 124: if index%2 == 0 { next += 1 }
        case 125: next += 2
        case 126: next -= 2
        case 115: next = 0
        case 119: next = keys.count-1
        default: return false
        }
        if keys.indices.contains(next), keys[next].isEnabled { stack.window?.makeFirstResponder(keys[next]) }
        return true
    }
    @objc private func choose(_ button: NSButton) {
        guard popup.isShown, button.isEnabled, keys.indices.contains(button.tag) else { return }
        let action = Self.tools[button.tag].0
        let source = token, ticket = revision
        popup.close()
        DispatchQueue.main.async { [weak self] in
            guard let self, ticket == revision, player.active, source == player.transportRate.token else { return }
            select(action)
        }
    }
    func dismiss() {
        revision += 1
        token = 0
        popup.close()
    }
    func show(from anchor: NSButton) {
        if popup.isShown { dismiss(); return }
        guard player.active, player.transportRate.token != 0 else { return }
        revision += 1
        token = player.transportRate.token
        now.stringValue = player.album?.title ?? ""
        now.toolTip = now.stringValue
        update()
        GlassSheet.show(popup,body:stack,from:anchor)
        SettingsMotion.reveal(keys)
    }
    func refresh() {
        guard popup.isShown else { return }
        guard player.active, player.transportRate.token == token else { dismiss(); return }
        update()
    }
    private func update() {
        let state = player.listening
        let volume = player.volume
        let sleep = sleepLabel(player.sleep,track:player.queue.track != 0)
        keys[0].detail = String(format:"%g×", Double(player.speed)/100) +
            (player.transportRate.independent != 0 ? " · 本书":" · 默认")
        keys[1].detail = state.intro == 0 && state.outro == 0 ? "未设置" :
            "头 \(state.intro) 秒 · 尾 \(state.outro) 秒"
        keys[2].detail = (state.effect.isEmpty ? "原声" : state.effect) + (state.fast ? " · 快节奏":"")
        keys[3].detail = sleep.isEmpty ? "未设置":sleep
        keys[4].detail = volume.disconnected != 0 ? "设备已断开" :
            (volume.muted == 1 || volume.percent == 0) ? "已静音" : String(volume.percent)+"%"
        keys[5].detail = "我的收听"
    }

    func preview(from anchor: NSButton) async {
        show(from:anchor)
        guard popup.isShown, keys.count == 6, move(from:0,key:125), !keys[3].detail.isEmpty else { exit(186) }
        await withCheckedContinuation { done in snapshot(stack.window,"minitools") { done.resume() } }
        dismiss()
    }
}

/// When folded, the tool key also receives the wheel and right-click
/// gestures of the volume control it replaces. Keep the same mixer, so
/// trackpad deltas and pending changes survive a layout switch.
@MainActor
final class MiniToolButton: DeskButton {
    private weak var mixer: VolumeButton?
    private var muted = false

    init(target: AnyObject,action: Selector) {
        super.init(title:"",target:target,action:action,kind:.round,height:32)
        iconSize = 17
        imagePosition = .noImage
        font = .monospacedDigitSystemFont(ofSize:10,weight:.semibold)
        attach(nil)
    }
    required init?(coder: NSCoder) { return nil }

    func attach(_ button: VolumeButton?) {
        mixer = button
        title = ""
        muted = false
        glyph = button == nil ? "settings":"sliders"
        toolTip = button == nil ? "收听设置 (⌘K)":"播放工具 · 滚轮调音量，右键静音"
        setAccessibilityLabel(button == nil ? "收听设置":"播放工具")
        setAccessibilityHelp(toolTip)
        setAccessibilityValue(nil)
        needsDisplay = true
    }

    func indicate(_ percent: UInt32?, current: UInt32, silent: Bool) {
        guard mixer != nil else { return }
        let value = percent.map { String($0) + "%" } ?? ""
        if title != value {
            let appeared = title.isEmpty
            glyph = value.isEmpty ? "sliders" : nil
            title = value
            if appeared { MiniPlayer.reveal(self,offset:2,delay:0,scale:0.88) }
        }
        if muted != silent { muted = silent; needsDisplay = true }
        let state = silent ? "已静音" : String(percent ?? current) + "%"
        let hint = "播放工具 · 音量 " + state + " · 滚轮调音量，右键静音"
        if toolTip != hint {
            toolTip = hint
            setAccessibilityValue(state)
        }
    }
    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        if mixer != nil, muted, title.isEmpty {
            let marker = NSBezierPath(ovalIn:NSRect(x:bounds.width-10,y:3,width:7,height:7))
            NSColor.systemOrange.setFill()
            marker.fill()
            Palette.paper.setStroke()
            marker.stroke()
        }
    }
    override func scrollWheel(with event: NSEvent) {
        guard let mixer, isEnabled else { super.scrollWheel(with:event); return }
        mixer.scrollWheel(with:event)
    }
    override func rightMouseDown(with event: NSEvent) {
        guard let mixer, isEnabled else { super.rightMouseDown(with:event); return }
        mixer.rightMouseDown(with:event)
    }
}
