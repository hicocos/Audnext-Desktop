import AppKit

/// Keep the illustration separate from the form and the secure edit controls.
final class CoastView: NSView {
    private let scene = Artwork.image("Coast")

    override func draw(_ dirtyRect: NSRect) {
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

extension NSSearchField {
    var isComposing: Bool { (currentEditor() as? NSTextView)?.hasMarkedText() == true }
}

final class EntryField: NSView {
    let field: NSTextField
    private var editing = false
    private let searching: Bool
    init(_ field: NSTextField, name: String, hint: String) {
        self.field = field
        searching = field is NSSearchField
        super.init(frame: .zero)
        field.placeholderString = hint
        field.setAccessibilityLabel(name)
        field.isBezeled = false
        field.drawsBackground = false
        if let cell = field.cell as? NSSearchFieldCell { cell.searchButtonCell = nil }
        field.focusRingType = .none
        field.font = .systemFont(ofSize: searching ? 14 : 15)
        field.textColor = Palette.ink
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
        let radius: CGFloat = searching ? 17.5 : 9
        let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 1, dy: 1), xRadius: radius, yRadius: radius)
        (focused ? Palette.paper : searching ? Palette.chip : Palette.rail).setFill()
        path.fill()
        (focused ? Palette.accent : searching && !NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast ? Palette.chip : Palette.line).setStroke()
        path.lineWidth = focused ? 1.7 : 1
        path.stroke()
        if searching, let icon = Artwork.icon("search",16) {
            Artwork.draw(icon,rect: NSRect(x: 12,y: floor(bounds.midY - 8),width: 16,height: 16),
                         color: focused ? Palette.accent : Palette.secondary)
        }
    }
    override func mouseDown(with event: NSEvent) { window?.makeFirstResponder(field) }
}
