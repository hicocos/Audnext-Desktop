import AppKit

/// Font size is a device preference until the reader explicitly saves
/// their appearance to their account. Never write intermediate drag values.
@MainActor
final class ReadingScale: NSObject {
    struct Anchor {
        let y: CGFloat
        let key: Int?
    }
    private let original: Int
    private(set) var draft: Int
    private let slider = MixerSlider(frame: .zero)
    private let number = GlassCounter(.percent)
    private let sample = NSTextField(labelWithString: "")
    private var keys = [DeskButton]()
    private let tray = GlassChoiceGrid()
    var apply: (Int64) -> Bool = { _ in false }
    var previewing: (Bool) -> Void = { _ in }

    init?(_ row: PanelEntry, in card: NSStackView) {
        guard row.flags == 73, (80...150).contains(row.at), !row.actions.isEmpty,
              row.actions.allSatisfy({ $0.action == "appearance.font" && $0.prompt.isEmpty && $0.confirm.isEmpty })
        else { return nil }
        original = Int(row.at)
        draft = original
        super.init()
        let label = NSTextField(labelWithString: row.title)
        label.textColor = Palette.ink
        label.font = .systemFont(ofSize: ReadingStyle.text(15),weight: .semibold)
        number.setAccessibilityLabel(row.title)
        let heading = NSStackView(views: [label,NSView(),number])
        heading.alignment = .centerY
        heading.widthAnchor.constraint(equalToConstant: 580).isActive = true
        card.addArrangedSubview(heading)

        let inset = NSView()
        inset.wantsLayer = true
        inset.layer?.cornerRadius = 13
        inset.layer?.backgroundColor = Palette.accent.withAlphaComponent(0.07).cgColor
        inset.widthAnchor.constraint(equalToConstant: 580).isActive = true
        inset.heightAnchor.constraint(equalToConstant: 51).isActive = true
        sample.translatesAutoresizingMaskIntoConstraints = false
        sample.stringValue = row.detail
        sample.alignment = .center
        sample.textColor = Palette.ink
        sample.lineBreakMode = .byTruncatingTail
        inset.addSubview(sample)
        NSLayoutConstraint.activate([
            sample.centerYAnchor.constraint(equalTo: inset.centerYAnchor),
            sample.centerXAnchor.constraint(equalTo: inset.centerXAnchor),
            sample.widthAnchor.constraint(equalToConstant: 554)
        ])
        card.addArrangedSubview(inset)

        slider.minValue = 80
        slider.maxValue = 150
        slider.graduations = 14
        slider.keyboardStep = 5
        slider.isContinuous = true
        slider.target = self
        slider.action = #selector(move)
        slider.setAccessibilityLabel(row.title + "百分比")
        slider.setAccessibilityHelp("左右键调整，拖动预览，松开后应用到本机")
        slider.endedTracking = { [weak self] in self?.commit() }
        let track = NSStackView()
        track.spacing = 10
        track.alignment = .centerY
        track.widthAnchor.constraint(equalToConstant: 580).isActive = true
        for step in [-5,5] {
            let button = DeskButton(title: step < 0 ? "−" : "+",target:self,action:#selector(adjust(_:)),
                                    kind: .soft,height:32,size:18)
            button.inset = 0
            button.tag = step
            button.widthAnchor.constraint(equalToConstant: 36).isActive = true
            button.toolTip = step < 0 ? "减小 5%" : "增大 5%"
            button.setAccessibilityLabel(button.toolTip)
            track.addArrangedSubview(button)
            keys.append(button)
            if step < 0 {
                slider.setContentHuggingPriority(.init(10),for: .horizontal)
                track.addArrangedSubview(slider)
            }
        }
        card.addArrangedSubview(track)
        tray.well = true
        tray.radius = 16
        tray.edgeInsets = NSEdgeInsets(top:3,left:3,bottom:3,right:3)
        let rowOfKeys = NSStackView()
        rowOfKeys.spacing = 0
        for value in [80,100,120,150] {
            let key = PresetButton(title: String(value)+"%",target:self,action:#selector(adjust(_:)),kind:.plain,height:32)
            key.tag = value
            key.inset = 3
            key.radius = 16
            key.selectionBehind = true
            key.setAccessibilityRole(.radioButton)
            key.setAccessibilityLabel(row.title + "，" + key.title)
            key.widthAnchor.constraint(equalToConstant: 143.5).isActive = true
            rowOfKeys.addArrangedSubview(key)
            keys.append(key)
        }
        tray.addArrangedSubview(rowOfKeys)
        card.addArrangedSubview(tray)
        let hint = NSTextField(wrappingLabelWithString: row.info)
        hint.font = .systemFont(ofSize: ReadingStyle.text(12))
        hint.textColor = Palette.secondary
        hint.preferredMaxLayoutWidth = 580
        hint.widthAnchor.constraint(equalToConstant: 580).isActive = true
        card.addArrangedSubview(hint)
        preview(original, animate: false)
    }

    // Rebuild the other rows at the new size, including the exact cloud
    // confirmation. Anchor this handle in the viewport after reflow.
    var anchor: Anchor? {
        guard let clip = slider.enclosingScrollView?.contentView else { return nil }
        let responder = slider.window?.firstResponder
        return Anchor(y: slider.convert(slider.bounds,to: clip).midY - clip.bounds.minY,
                      key: responder === slider ? -1 : keys.firstIndex { responder === $0 })
    }

    func restore(_ anchor: Anchor, in scroll: NSScrollView) {
        if let key = anchor.key {
            if key == -1 { slider.window?.makeFirstResponder(slider) }
            else if keys.indices.contains(key), keys[key].isEnabled { slider.window?.makeFirstResponder(keys[key]) }
        }
        let clip = scroll.contentView
        clip.layoutSubtreeIfNeeded()
        var wanted = clip.bounds
        wanted.origin.y = slider.convert(slider.bounds,to: clip).midY - anchor.y
        clip.scroll(to: clip.constrainBoundsRect(wanted).origin)
        scroll.reflectScrolledClipView(clip)
    }
    @objc private func move() {
        let next = slider.trackingPointer ? Int((slider.doubleValue / 5).rounded()) * 5 : slider.integerValue
        if next != draft { preview(next) }
        if !slider.trackingPointer { commit() }
    }
    @objc private func adjust(_ key: DeskButton) {
        preview(key.tag < 80 ? draft + key.tag : key.tag)
        commit()
    }
    func preview(_ value: Int, animate: Bool = true) {
        draft = min(150,max(80,value))
        previewing(draft != original)
        number.display(UInt32(draft),animate: animate)
        sample.font = .systemFont(ofSize: CGFloat(draft)*0.15)
        if !slider.trackingPointer { slider.integerValue = draft }
        keys[0].isEnabled = draft > 80
        keys[1].isEnabled = draft < 150
        for key in keys.dropFirst(2) {
            key.selected = key.tag == draft
            key.setAccessibilityValue(key.selected ? 1 : 0)
        }
        tray.select(keys.first { $0.selected },animate: animate)
    }
    private func commit() {
        slider.integerValue = draft
        if draft != original && !apply(Int64(draft)) { revert() }
    }
    func revert() { preview(original, animate:false) }
}
