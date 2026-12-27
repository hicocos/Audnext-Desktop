import AppKit

/// Remember one comparison partner only while these controls are open.
/// Both directions commit a real preset. Fast mode is independent.
struct SoundComparison {
    private(set) var alternate: Int?

    mutating func reflect(_ current: Int, in keys: [PanelCommand], original: String) {
        if keys.indices.contains(current), keys[current].key != original { alternate = current }
    }

    func destination(_ current: Int, in keys: [PanelCommand], original: String) -> Int? {
        guard keys.indices.contains(current) else { return nil }
        if keys[current].key == original {
            guard let alternate, keys.indices.contains(alternate), keys[alternate].key != original else { return nil }
            return alternate
        }
        return keys.firstIndex { $0.key == original }
    }

    @MainActor func configure(_ button: DeskButton, _ current: Int, in keys: [PanelCommand], original: String) {
        let next = destination(current,in: keys,original: original)
        let label = next.flatMap { keys[$0].key == original ? nil : "切回" + keys[$0].label } ?? "恢复原声"
        button.title = label
        button.isEnabled = next != nil
        button.setAccessibilityLabel(label)
        button.toolTip = label + "，保留快节奏设置"
    }
}

/// The same preset key appears in the compact picker and in the settings
/// grid. The latter has room for the effect description on a second line.
@MainActor
final class SoundKey: PresetButton, SettingsSurface {
    private let summary: String?
    private let lens = GlassLens()
    private let selectedLight = GlassSpring()
    override var selected: Bool {
        didSet {
            if selected != oldValue {
                selectedLight.set(selected ? 1 : 0, in: self, curve: AUD_SPRING_CONTROL)
            }
        }
    }

    init(_ command: PanelCommand, index: Int, target: AnyObject, action: Selector, detailed: Bool) {
        summary = detailed ? command.hint : nil
        super.init(title: command.label, target: target, action: action,
                   kind: detailed ? .plain : .soft, height: detailed ? 64 : 34, size: 14)
        iconOnly = true
        selectionBehind = true
        radius = 16
        tag = index
        setAccessibilityRole(.radioButton)
        setAccessibilityLabel(command.label)
        setAccessibilityHelp(command.hint ?? "")
        toolTip = command.hint
    }
    required init?(coder: NSCoder) { return nil }
    override func draw(_ dirtyRect: NSRect) {
        let hot = hovering || isHighlighted
        if summary == nil {
            super.draw(dirtyRect)
        } else if Glass.enabled && selected {
            drawGlint()
        } else if Glass.clear {
            if !lens.draw(self,as:.settingsCard,radius:16,inset:1) { Glass.card(self,hot:hot) }
            drawGlint()
        } else {
            (selected ? Palette.soft : hot ? Palette.hover : Palette.rail).setFill()
            NSBezierPath(roundedRect: bounds, xRadius: 12, yRadius: 12).fill()
        }
        let compact = summary == nil
        let center: CGFloat = compact ? bounds.midY : 21
        let icon = Glass.clear ? GlassScene.soundMark(UInt32(tag),night: Glass.dark(self)) : nil
        if let icon {
            let x = compact ? CGFloat(26) : bounds.width - 29
            let pulse = Glass.moves ? max(0,min(1,abs(selectedLight.velocity)*0.11)) : 0
            let height = (compact ? CGFloat(16) : 18) + 4*pulse
            Glass.paint(icon,in: NSRect(x: x-14,y: center-height*0.5,width:28,height:height),
                        fraction:selected || hot ? 1 : 0.77)
        }
        let style = NSMutableParagraphStyle()
        style.lineBreakMode = .byTruncatingTail
        let left: CGFloat = compact && icon != nil ? 48 : 14
        let name = (selected ? "✓ " : "") + title
        let space = compact ? CGFloat(7) : 52
        (name as NSString).draw(in: NSRect(x:left,y:center-10,width:bounds.width-left-space,height:22),
            withAttributes: [.font:NSFont.systemFont(ofSize:14,weight:selected || !compact ? .semibold : .medium),
                              .foregroundColor:selected || hot ? Palette.accent : Palette.ink,.paragraphStyle:style])
        if let summary {
            (summary as NSString).draw(in: NSRect(x:14,y:35,width:bounds.width-26,height:18),
                withAttributes: [.font:NSFont.systemFont(ofSize:12),.foregroundColor:Palette.secondary,.paragraphStyle:style])
        }
    }
}

@MainActor
final class SoundSettings: NSObject {
    private let grid = GlassChoiceGrid()
    private var choices = [PanelCommand]()
    private var buttons = [SoundKey]()
    private var selected = -1
    private var comparison = SoundComparison()
    private let original: String
    private let fast = GlassSwitch(frame: .zero)
    private var fastAction: PanelCommand
    private lazy var compare = DeskButton(title:"恢复原声",target:self,action:#selector(contrast),kind:.soft,height:32)
    var perform: (PanelCommand) -> Bool = { _ in false }

    init?(_ data: PanelData, in list: NSStackView) {
        guard data.flags == 69, let reset = data.actions.first(where: { $0.action == "sound.select" }),
              let toggle = data.actions.first(where: { $0.action == "sound.fast" }) else { return nil }
        fastAction = toggle
        original = reset.key
        super.init()
        choices = data.rows.compactMap { $0.actions.first }
        guard choices.count == data.rows.count, !choices.isEmpty else { return nil }
        fast.target = self
        fast.action = #selector(toggleFast)
        fast.setAccessibilityLabel("快节奏")
        fast.setAccessibilityHelp("缩短较长的静音，可与任一音效同时使用")
        let label = NSTextField(labelWithString: "快节奏")
        label.font = .systemFont(ofSize: 14,weight: .semibold)
        label.textColor = Palette.ink
        let hint = NSTextField(labelWithString: "缩短较长的静音，可与音效一起使用")
        hint.textColor = Palette.secondary
        hint.font = .systemFont(ofSize: 12)
        let toolbar = NSStackView(views: [label,fast.surface,hint,NSView(),compare])
        toolbar.widthAnchor.constraint(equalToConstant: 614).isActive = true
        toolbar.spacing = 10
        toolbar.alignment = .centerY
        list.addArrangedSubview(toolbar)
        grid.orientation = .vertical
        grid.alignment = .leading
        grid.spacing = 8
        for start in stride(from: 0,to: choices.count,by: 3) {
            let row = NSStackView()
            row.spacing = 8
            for i in start..<min(start+3,choices.count) {
                let key = SoundKey(choices[i],index:i,target:self,action:#selector(choose(_:)),detailed:true)
                key.widthAnchor.constraint(equalToConstant:199).isActive = true
                buttons.append(key)
                row.addArrangedSubview(key)
            }
            grid.addArrangedSubview(row)
        }
        list.addArrangedSubview(grid)
        _ = apply(data)
    }

    func apply(_ data: PanelData) -> Bool {
        let values = data.rows.compactMap { $0.actions.first }
        guard data.flags == 69, choices.map(\.key) == values.map(\.key),
              let index = values.firstIndex(where: { $0.tone == "selected" }),
              let toggle = data.actions.first(where: { $0.action == "sound.fast" }) else { return false }
        fastAction = toggle
        restoreSwitch()
        for (i,button) in buttons.enumerated() {
            button.selected = index == i
            button.setAccessibilityValue(button.selected ? 1 : 0)
        }
        grid.select(buttons[index],animate: selected >= 0)
        selected = index
        comparison.reflect(selected,in: choices,original: original)
        comparison.configure(compare,selected,in: choices,original: original)
        return true
    }

    func restoreSwitch() { fast.state = fastAction.arg == 0 ? .on : .off }
    @objc private func toggleFast() {
        if !perform(fastAction) { restoreSwitch() }
    }
    @objc private func contrast() {
        guard let next = comparison.destination(selected,in: choices,original: original) else { return }
        _ = perform(choices[next])
    }
    @objc private func choose(_ button: NSButton) {
        if choices.indices.contains(button.tag), button.tag != selected { _ = perform(choices[button.tag]) }
    }
}
