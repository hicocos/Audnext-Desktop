import AppKit

/// A shortcut only changes the editor's draft. Each end of the chapter
/// owns a separate sliding marker, so entering a custom value clears just
/// the marker for that end.
@MainActor
final class SkipChoices: NSObject {
    let tray = GlassChoiceGrid()
    private var keys = [PresetButton]()
    var change: (Int) -> Void = { _ in }

    init(_ side: String) {
        super.init()
        tray.well = true
        tray.edgeInsets = NSEdgeInsets(top: 3,left: 3,bottom: 3,right: 3)
        tray.radius = 14
        tray.setAccessibilityLabel(side + "常用秒数")
        let line = NSStackView()
        line.spacing = 0
        for seconds in [0,5,10,15,30,60] {
            let label = seconds == 0 ? "关" : String(seconds)+" 秒"
            let key = PresetButton(title:label,target:self,action:#selector(select(_:)),kind:.plain,height:28,size:12)
            key.tag = seconds
            key.inset = 2
            key.radius = 14
            key.selectionBehind = true
            key.widthAnchor.constraint(equalToConstant: seconds == 0 ? 44:48).isActive = true
            key.setAccessibilityRole(.radioButton)
            let tip = seconds == 0 ? "关闭" + side + "跳过" : side + "跳过 " + label
            key.setAccessibilityLabel(tip)
            key.toolTip = tip
            line.addArrangedSubview(key)
            keys.append(key)
        }
        tray.addArrangedSubview(line)
    }
    func reflect(_ value: Int?, enabled: Bool, animate: Bool) {
        for key in keys {
            key.isEnabled = enabled
            key.selected = key.tag == value
            key.setAccessibilityValue(key.selected ? 1 : 0)
        }
        tray.select(keys.first { $0.selected },animate:animate)
    }
    @objc private func select(_ key: NSButton) {
        guard key.isEnabled else { return }
        change(key.tag)
    }
    func preview(_ seconds: Int) {
        if let match = keys.first(where: { $0.tag == seconds }) { select(match) }
    }
}
