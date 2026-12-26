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
        bounds.fill()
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

/// Draw the native table selection with the same contrast as the sidebar.
final class ListeningRow: NSTableRowView {
    override var interiorBackgroundStyle: NSView.BackgroundStyle { .normal }
    override func drawSelection(in dirtyRect: NSRect) {
        let pill = NSBezierPath(roundedRect: bounds.insetBy(dx: 1, dy: 2), xRadius: 10, yRadius: 10)
        Palette.soft.setFill()
        pill.fill()
        if NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast {
            Palette.accent.setStroke()
            pill.stroke()
        }
    }
}

/// One event path for reused grid tiles and table rows. Keep the button
/// visible on a selected item so it is also discoverable without a mouse.
@MainActor
final class BookActions: NSObject {
    enum Command: Int { case play, detail, favorite }
    let play = DeskButton(title: "", target: nil, action: nil, kind: .main, glyph: "play-fill", height: 36)
    let more = DeskButton(title: "", target: nil, action: nil, kind: .round, glyph: "more-horizontal")
    private let options = NSMenu()
    private weak var host: NSView?
    private var current = false
    private var playable = false
    private var inside = false
    var selected = false { didSet { reveal() } }
    var performAction: (Command) -> Void = { _ in }

    func attach(to view: NSView, artwork: NSView, tile: Bool) {
        host = view
        let area = NSTrackingArea(rect: .zero, options: [.inVisibleRect, .activeInKeyWindow, .mouseEnteredAndExited],
                                  owner: self, userInfo: nil)
        view.addTrackingArea(area)
        more.target = self
        more.action = #selector(showMenu)
        more.setAccessibilityLabel("更多操作")
        more.toolTip = "更多操作"
        play.target = self
        play.action = #selector(start)
        play.isHidden = true
        play.controlHeight = tile ? 36 : 32
        play.iconSize = tile ? 16 : 15
        play.translatesAutoresizingMaskIntoConstraints = false
        view.addSubview(play)
        NSLayoutConstraint.activate(tile ? [
            play.trailingAnchor.constraint(equalTo: artwork.trailingAnchor, constant: -9),
            play.bottomAnchor.constraint(equalTo: artwork.bottomAnchor, constant: -9)
        ] : [
            play.centerXAnchor.constraint(equalTo: artwork.centerXAnchor),
            play.centerYAnchor.constraint(equalTo: artwork.centerYAnchor)
        ])
    }
    func configure(_ book: Book, active: Bool, paused: Bool, enabled: Bool = true) {
        current = active
        playable = enabled && book.quickPlay
        let pause = active && !paused
        let label = pause ? "暂停收听" : active || book.progress > 0 ? "继续收听" : "立即播放"
        play.glyph = pause ? "pause-fill" : "play-fill"
        play.toolTip = label + " · " + book.title
        play.setAccessibilityLabel(play.toolTip)
        more.isHidden = !enabled
        options.removeAllItems()
        if playable { add(label, .play) }
        add("专辑详情", .detail)
        if let saved = book.favorite { add(saved ? "取消收藏" : "加入收藏", .favorite) }
        host?.menu = enabled ? options : nil
        reveal()
    }
    private func add(_ title: String, _ command: Command) {
        let item = NSMenuItem(title: title, action: #selector(run(_:)), keyEquivalent: "")
        item.target = self
        item.tag = command.rawValue
        options.addItem(item)
    }
    private func reveal() { play.isHidden = !playable || !(inside || current || selected) }
    @objc func mouseEntered(with event: NSEvent) { inside = true; reveal() }
    @objc func mouseExited(with event: NSEvent) { inside = false; reveal() }
    @objc private func start() { if playable { performAction(.play) } }
    @objc private func run(_ item: NSMenuItem) {
        if let command = Command(rawValue: item.tag) { performAction(command) }
    }
    @objc private func showMenu() { options.popUp(positioning: nil, at: NSPoint(x: 0, y: more.bounds.maxY), in: more) }
}

final class BookCell: NSTableCellView {
    let actions = BookActions()
    let time = NSTextField(labelWithString: "")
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
        detail.textColor = Palette.secondary
        name.textColor = Palette.ink
        time.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)
        time.textColor = Palette.secondary
        time.setContentHuggingPriority(.required, for: .horizontal)
        time.setContentCompressionResistancePriority(.required, for: .horizontal)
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
        stack.setContentHuggingPriority(.defaultLow, for: .horizontal)
        stack.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let line = NSStackView(views: [art, stack, time, actions.more])
        line.spacing = 15
        line.translatesAutoresizingMaskIntoConstraints = false
        addSubview(line)
        actions.attach(to: self, artwork: art, tile: false)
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
        time.isHidden = book.duration <= 0
        time.stringValue = book.duration > 0 ? timestamp(book.duration) : ""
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
