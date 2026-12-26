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

final class EntryField: NSView {
    let field: NSTextField
    private var editing = false
    init(_ field: NSTextField, name: String, hint: String) {
        self.field = field
        super.init(frame: .zero)
        field.placeholderString = hint
        field.setAccessibilityLabel(name)
        field.isBezeled = false
        field.drawsBackground = false
        field.focusRingType = .none
        field.font = .systemFont(ofSize: 15)
        field.textColor = Palette.ink
        field.translatesAutoresizingMaskIntoConstraints = false
        addSubview(field)
        NSLayoutConstraint.activate([
            heightAnchor.constraint(equalToConstant: 41),
            field.centerYAnchor.constraint(equalTo: centerYAnchor),
            field.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 14),
            field.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -12)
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
        let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 1, dy: 1), xRadius: 9, yRadius: 9)
        (focused ? Palette.paper : Palette.rail).setFill()
        path.fill()
        (focused ? Palette.accent : Palette.line).setStroke()
        path.lineWidth = focused ? 1.7 : 1
        path.stroke()
    }
    override func mouseDown(with event: NSEvent) { window?.makeFirstResponder(field) }
}
