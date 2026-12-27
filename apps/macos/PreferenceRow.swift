import AppKit

/// One reversible setting in an ordinary library panel. Keep the controls
/// alive across writes. The reader reply decides the selected value, while
/// key focus, scroll position and the moving selection remain local.
@MainActor
final class PreferenceRow: NSObject {
    private(set) var entry: PanelEntry
    private let detail = NSTextField(wrappingLabelWithString: "")
    private var toggle: GlassSwitch?
    private var choices = [PresetButton]()
    private var grid: GlassChoiceGrid?
    var perform: (PanelCommand) -> Bool = { _ in false }
    var action: String { entry.actions[0].action }

    /// Never turn an action requiring confirmation into a direct switch.
    static func accepts(_ row: PanelEntry) -> Bool {
        guard let first = row.actions.first,
              row.actions.allSatisfy({ $0.action == first.action && $0.confirm.isEmpty && $0.prompt.isEmpty })
        else { return false }
        switch row.flags {
        case 71: return row.actions.count == 1 && (0...1).contains(row.at) && first.arg == 1 - row.at
        case 72: return (2...6).contains(row.actions.count) && row.actions.filter { $0.tone == "selected" }.count == 1
        default: return false
        }
    }

    init(_ row: PanelEntry, in card: NSStackView) {
        entry = row
        super.init()
        let binary = row.flags == 71
        let width: CGFloat = binary ? 510 : 580
        let title = NSTextField(wrappingLabelWithString: row.title)
        title.font = .systemFont(ofSize: ReadingStyle.text(15), weight: .semibold)
        title.textColor = Palette.ink
        let column = NSStackView()
        column.orientation = .vertical
        column.spacing = 5
        column.alignment = .leading
        for label in [title, detail] {
            label.preferredMaxLayoutWidth = width
            label.widthAnchor.constraint(equalToConstant: width).isActive = true
            column.addArrangedSubview(label)
        }
        detail.font = .systemFont(ofSize: ReadingStyle.text(12.5))
        detail.textColor = Palette.secondary
        if binary {
            let key = GlassSwitch(frame: .zero)
            key.state = row.at == 1 ? .on : .off
            key.setAccessibilityLabel(row.title)
            key.setAccessibilityHelp(row.info)
            key.target = self
            key.action = #selector(change(_:))
            let strip = NSStackView(views: [column, NSView(), key.surface])
            strip.widthAnchor.constraint(equalToConstant: 580).isActive = true
            strip.alignment = .centerY
            strip.spacing = 6
            card.addArrangedSubview(strip)
            toggle = key
            column.addGestureRecognizer(NSClickGestureRecognizer(target:self,action:#selector(tapDescription)))
        } else {
            card.addArrangedSubview(column)
            let strip = NSStackView()
            strip.spacing = 0
            let tray = GlassChoiceGrid()
            tray.well = true
            tray.radius = 16
            tray.edgeInsets = NSEdgeInsets(top: 3, left: 3, bottom: 3, right: 3)
            tray.setAccessibilityLabel(row.title)
            let n = row.actions.count
            let part = floor(574 / CGFloat(n))
            for (index, cmd) in row.actions.enumerated() {
                let label = cmd.label.hasPrefix("✓ ") ? String(cmd.label.dropFirst(2)) : cmd.label
                let key = PresetButton(title: label, target: self, action: #selector(selectChoice(_:)),
                                       kind: .plain, height: 34, size: 13)
                key.radius = 16
                key.inset = 4
                key.tag = index
                key.setAccessibilityRole(.radioButton)
                key.setAccessibilityLabel(row.title + "，" + label)
                key.selectionBehind = true
                key.widthAnchor.constraint(equalToConstant: index+1 == n ? 574-CGFloat(index)*part : part).isActive = true
                choices.append(key)
                strip.addArrangedSubview(key)
            }
            tray.addArrangedSubview(strip)
            card.addArrangedSubview(tray)
            grid = tray
        }
        update(row, animate: false)
    }

    // Theme changes rebuild the confirmation with a new value. Preserve
    // the position of its indicator and the user's native key focus.
    var selectedIndex: Int? { choices.firstIndex { $0.selected } }

    func choice(_ value: Int64) -> NSControl? {
        guard let index = entry.actions.firstIndex(where: { $0.arg == value }),
              choices.indices.contains(index) else { return nil }
        return choices[index]
    }

    func animateSelection(from index: Int) {
        guard choices.indices.contains(index), let selectedIndex, selectedIndex != index else { return }
        grid?.select(choices[selectedIndex], from: choices[index])
    }

    func matches(_ row: PanelEntry) -> Bool {
        guard row.flags == entry.flags, row.title == entry.title, Self.accepts(row),
              row.actions.count == entry.actions.count, row.actions.first?.action == action else { return false }
        return toggle != nil || row.actions.map(\.arg) == entry.actions.map(\.arg)
    }

    func update(_ row: PanelEntry, animate: Bool = true) {
        entry = row
        detail.isHidden = row.info.isEmpty
        if detail.stringValue != row.info { detail.stringValue = row.info }
        if let toggle {
            toggle.state = row.at == 1 ? .on : .off
        } else {
            for (index, key) in choices.enumerated() {
                key.selected = row.actions[index].tone == "selected"
                key.setAccessibilityValue(key.selected ? 1 : 0)
                key.font = .systemFont(ofSize: 13, weight: key.selected ? .semibold : .medium)
            }
            grid?.select(choices.first { $0.selected }, animate: animate)
        }
    }

    @objc private func tapDescription() {
        guard let toggle, toggle.isEnabled else { return }
        toggle.state = toggle.state == .on ? .off : .on
        change(toggle)
    }

    @objc private func change(_ sender: NSSwitch) {
        guard sender.state != (entry.at == 1 ? .on : .off) else { return }
        if !perform(entry.actions[0]) { update(entry) }
    }

    @objc private func selectChoice(_ key: NSButton) {
        guard choices.indices.contains(key.tag), !choices[key.tag].selected else { return }
        _ = perform(entry.actions[key.tag])
    }
}
