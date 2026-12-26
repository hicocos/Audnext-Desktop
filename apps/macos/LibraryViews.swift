import AppKit

// Reflect the acknowledged byte count immediately, including a resumed
// transfer. Expose the same percentage to VoiceOver.
final class DownloadMeter: NSView {
    var luminous = false
    var fraction: CGFloat = 0 {
        didSet {
            setAccessibilityValue("\(Int(fraction * 100))%")
            needsDisplay = true
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        let radius = bounds.height / 2
        let track = NSBezierPath(roundedRect: bounds, xRadius: radius, yRadius: radius)
        (luminous ? NSColor.white.withAlphaComponent(0.24) : Palette.rule).setFill()
        track.fill()
        track.addClip()
        (luminous ? Palette.mint : Palette.accent).setFill()
        var fill = bounds
        fill.size.width *= min(1, max(0, fraction))
        fill.fill()
    }
}

// Draw the same adaptive base in the window and in cached view snapshots.
final class LibraryBackground: NSView {
    override func draw(_ dirtyRect: NSRect) {
        Palette.paper.setFill()
        dirtyRect.fill()
    }
}

final class PaintedView: NSView {
    let surface: NSColor
    let rounding: CGFloat
    init(_ surface: NSColor, radius: CGFloat = 0) {
        self.surface = surface
        rounding = radius
        super.init(frame: .zero)
    }
    required init?(coder: NSCoder) { return nil }
    override func draw(_ dirtyRect: NSRect) {
        surface.setFill()
        NSBezierPath(roundedRect: bounds, xRadius: rounding, yRadius: rounding).fill()
    }
}

final class BookCell: NSTableCellView {
    let art = NSImageView()
    let completion = DownloadMeter()
    let name = NSTextField(labelWithString: "")
    let detail = NSTextField(labelWithString: "")

    init(key: NSUserInterfaceItemIdentifier) {
        super.init(frame: .zero)
        identifier = key
        art.imageScaling = .scaleProportionallyUpOrDown
        art.wantsLayer = true
        art.layer?.cornerRadius = 6
        art.layer?.masksToBounds = true
        name.font = .systemFont(ofSize: 15, weight: .semibold)
        detail.font = .systemFont(ofSize: 13)
        detail.textColor = .secondaryLabelColor
        for label in [name, detail] {
            label.lineBreakMode = .byTruncatingTail
            label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        }
        completion.heightAnchor.constraint(equalToConstant: 3).isActive = true
        completion.widthAnchor.constraint(equalToConstant: 142).isActive = true
        let stack = NSStackView(views: [name, detail, completion])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 5
        let line = NSStackView(views: [art, stack])
        line.spacing = 15
        line.translatesAutoresizingMaskIntoConstraints = false
        addSubview(line)
        NSLayoutConstraint.activate([
            art.widthAnchor.constraint(equalToConstant: 48),
            art.heightAnchor.constraint(equalToConstant: 60),
            line.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 7),
            line.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10),
            line.centerYAnchor.constraint(equalTo: centerYAnchor)
        ])
    }

    func updateProgress(_ book: Book) {
        completion.isHidden = book.progress <= 0 || book.progress >= 10000
        completion.fraction = CGFloat(max(0, book.progress)) / 10000
        detail.stringValue = book.subtitle
        detail.toolTip = book.subtitle
    }

    required init?(coder: NSCoder) { return nil }
}

final class ChapterCell: NSTableCellView {
    let name = NSTextField(labelWithString: "")
    let time = NSTextField(labelWithString: "")

    init(key: NSUserInterfaceItemIdentifier) {
        super.init(frame: .zero)
        identifier = key
        name.lineBreakMode = .byTruncatingTail
        name.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        time.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        time.textColor = .secondaryLabelColor
        for label in [name, time] {
            label.translatesAutoresizingMaskIntoConstraints = false
            addSubview(label)
            label.centerYAnchor.constraint(equalTo: centerYAnchor).isActive = true
        }
        NSLayoutConstraint.activate([
            name.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 8),
            name.trailingAnchor.constraint(equalTo: time.leadingAnchor, constant: -14),
            time.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10)
        ])
    }

    required init?(coder: NSCoder) { return nil }
}
