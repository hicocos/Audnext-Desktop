import AppKit

/// Keep the illustration separate from the form and the secure edit controls.
final class CoastView: NSView {
    private let scene = Artwork.image("Coast")

    override func draw(_ dirtyRect: NSRect) {
        if Glass.clear { return }
        NSBezierPath(rect: bounds).addClip()
        Palette.nightInk.setFill()
        bounds.fill()
        guard let scene, bounds.width > 0, bounds.height > 0 else { return }
        let scale = max(bounds.width / scene.size.width, bounds.height / scene.size.height)
        let w = scene.size.width * scale, h = scene.size.height * scale
        scene.draw(in: NSRect(x: (bounds.width - w) / 2, y: (bounds.height - h) / 2,
                              width: w, height: h))
    }
}

extension NSTextField {
    /// The standard translucent placeholder can disappear over a bright
    /// fold or a dark player. Keep the hint adaptive while editing.
    var entryHint: String {
        get { placeholderAttributedString?.string ?? "" }
        set {
            placeholderAttributedString = NSAttributedString(string: newValue, attributes: [
                .font: font ?? NSFont.systemFont(ofSize: 14), .foregroundColor: Palette.hint])
        }
    }
}

extension NSSearchField {
    var isComposing: Bool { (currentEditor() as? NSTextView)?.hasMarkedText() == true }
}

final class EntryField: NSView {
    let field: NSTextField
    private var editing = false
    private let lens = GlassLens()
    private let searching: Bool
    init(_ field: NSTextField, name: String, hint: String) {
        self.field = field
        searching = field is NSSearchField
        super.init(frame: .zero)
        field.setAccessibilityLabel(name)
        field.isBezeled = false
        field.drawsBackground = false
        if let cell = field.cell as? NSSearchFieldCell { cell.searchButtonCell = nil }
        field.focusRingType = .none
        field.font = .systemFont(ofSize: searching ? 14 : 15)
        field.textColor = Palette.ink
        field.entryHint = hint
        field.translatesAutoresizingMaskIntoConstraints = false
        addSubview(field)
        NSLayoutConstraint.activate([
            heightAnchor.constraint(equalToConstant: searching ? 37 : 41),
            field.centerYAnchor.constraint(equalTo: centerYAnchor),
            field.leadingAnchor.constraint(equalTo: leadingAnchor, constant: searching ? 32 : 14),
            field.trailingAnchor.constraint(equalTo: trailingAnchor, constant: searching ? -8 : -12)
        ])
        for event in [NSControl.textDidBeginEditingNotification, NSControl.textDidEndEditingNotification] {
            NotificationCenter.default.addObserver(self, selector: #selector(update(_:)), name: event, object: field)
        }
    }
    required init?(coder: NSCoder) { return nil }
    @objc private func update(_ note: Notification) {
        editing = note.name == NSControl.textDidBeginEditingNotification
        needsDisplay = true
    }
    override func draw(_ dirtyRect: NSRect) {
        let focused = editing || field.currentEditor() != nil
        let radius: CGFloat = searching ? 17.5 : Glass.enabled ? 15 : 9
        let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 1, dy: 1), xRadius: radius, yRadius: radius)
        if Glass.clear {
            if !searching || !lens.draw(self, as: .field, radius: radius) {
                let dark = Glass.dark(self)
                (dark ? NSColor.black : NSColor.white).withAlphaComponent(
                    dark ? (focused ? 0.28 : 0.19) : (focused ? 0.82 : 0.56)).setFill()
                path.fill()
            }
            (focused ? Palette.accent : NSColor.white.withAlphaComponent(Glass.dark(self) ? 0.21 : 0.72)).setStroke()
        } else {
            (focused ? Palette.paper : searching ? Palette.chip : Palette.rail).setFill()
            path.fill()
            (focused ? Palette.accent : searching && !NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast ? Palette.chip : Palette.line).setStroke()
        }
        path.lineWidth = focused ? 1.7 : 1
        path.stroke()
        if searching, let icon = Artwork.icon("search",16) {
            Artwork.draw(icon,rect: NSRect(x: 12,y: floor(bounds.midY - 8),width: 16,height: 16),
                         color: focused ? Palette.accent : Palette.secondary)
        }
    }
    override func mouseDown(with event: NSEvent) { window?.makeFirstResponder(field) }
}

/// The secure edit controls are siblings of this surface. Its only source
/// is the bundled illustration underneath the form.
final class SignInGlass: NSView {
    private let lens = GlassLens()
    override func draw(_ dirtyRect: NSRect) {
        guard Glass.clear else { lens.clear(); return }
        // visibleRect can include drawing outside the view on macOS 14+.
        // Constrain the refracting slab to the form, including short windows.
        let frame = bounds.intersection(visibleRect)
        guard !frame.isEmpty else { return }
        if !lens.draw(self, rect: frame, as: .login, radius: 32, inset: 9) {
            Palette.paper.setFill()
            NSBezierPath(roundedRect: frame.insetBy(dx: 9, dy: 9), xRadius: 32, yRadius: 32).fill()
        }
    }
}

final class MaterialButton: DeskButton {
    init() {
        super.init(title: "界面材质", target: nil, action: nil, kind: .glass, glyph: "sliders", height: 36)
        target = self
        action = #selector(openOptions)
        opticalRole = .inverse
        radius = 18
        toolTip = "液态玻璃、经典、透明度与动效"
    }
    required init?(coder: NSCoder) { return nil }

    @objc func openOptions() {
        let menu = NSMenu()
        for (i, name) in ["液态玻璃", "经典", "降低透明度", "减弱动效"].enumerated() {
            if i == 2 {
                if Glass.classic { break }
                menu.addItem(.separator())
            }
            let item = menu.addItem(withTitle: name, action: #selector(change(_:)), keyEquivalent: "")
            item.tag = i
            item.target = self
            let mask: UInt32 = [1, 1, 2, 4][i]
            item.state = ((Glass.flags & mask != 0) == (i != 0)) ? .on : .off
        }
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: -6), in: self)
    }
    @objc private func change(_ item: NSMenuItem) {
        let mask: UInt32 = [1, 1, 2, 4][item.tag]
        let flags: UInt32 = item.tag < 2 ? UInt32(item.tag) : ((Glass.flags ^ mask) & mask)
        if aud_material_set(mask, flags) == 1 {
            Glass.refresh()
        } else {
            let alert = NSAlert()
            alert.messageText = "无法保存界面材质"
            alert.informativeText = "请检查本机存储权限。"
            if let window { alert.beginSheetModal(for: window) }
        }
    }
}
