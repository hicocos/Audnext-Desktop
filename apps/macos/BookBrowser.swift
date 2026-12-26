import AppKit

@MainActor
func sidebarItem(_ button: NSButton, symbol: String) {
    button.bezelStyle = .regularSquare
    button.isBordered = false
    button.alignment = .left
    button.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)?
        .withSymbolConfiguration(.init(pointSize: 15, weight: .medium))
    button.imagePosition = .imageLeading
    button.font = .systemFont(ofSize: 14, weight: .medium)
    button.imageHugsTitle = true
    button.heightAnchor.constraint(equalToConstant: 33).isActive = true
    button.cell?.lineBreakMode = .byTruncatingTail
}

@MainActor
final class SectionPicker: NSControl {
    private let titles = ["首页", "收藏", "在听", "书库", "本机下载"]
    private let icons = ["house", "heart", "headphones", "books.vertical", "arrow.down.circle"]
    private let list = NSStackView()
    private var entries: [NSButton] = []
    var selectedSegment = 0 {
        didSet { update() }
    }
    override var isEnabled: Bool {
        didSet { entries.forEach { $0.isEnabled = isEnabled } }
    }
    init() {
        super.init(frame: .zero)
        list.orientation = .vertical
        list.alignment = .leading
        list.spacing = 3
        list.translatesAutoresizingMaskIntoConstraints = false
        addSubview(list)
        for i in titles.indices {
            let b = NSButton(title: titles[i], target: self, action: #selector(selectItem(_:)))
            b.tag = i
            sidebarItem(b, symbol: icons[i])
            b.wantsLayer = true
            b.layer?.cornerRadius = 7
            b.widthAnchor.constraint(equalToConstant: 150).isActive = true
            entries.append(b)
            list.addArrangedSubview(b)
        }
        NSLayoutConstraint.activate([
            list.leadingAnchor.constraint(equalTo: leadingAnchor),
            list.topAnchor.constraint(equalTo: topAnchor),
            list.trailingAnchor.constraint(equalTo: trailingAnchor),
            list.bottomAnchor.constraint(equalTo: bottomAnchor)
        ])
        update()
    }
    required init?(coder: NSCoder) { return nil }
    func setLabel(_ name: String, forSegment index: Int) {
        entries[index].title = name
    }
    @objc private func selectItem(_ sender: NSButton) {
        guard isEnabled else { return }
        selectedSegment = sender.tag
        sendAction(action, to: target)
    }
    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        update()
    }
    private func update() {
        for b in entries {
            let selected = b.tag == selectedSegment
            b.contentTintColor = selected ? .controlAccentColor : .secondaryLabelColor
            b.layer?.backgroundColor = selected ? NSColor.controlAccentColor.withAlphaComponent(0.14).cgColor : nil
            b.font = .systemFont(ofSize: 14, weight: selected ? .semibold : .regular)
            b.setAccessibilityValue(selected ? "已选中" : "")
        }
    }
}

@MainActor
final class ContinueCard: NSView {
    let artwork = NSImageView()
    let name = NSTextField(labelWithString: "")
    let detail = NSTextField(labelWithString: "")
    let progress = DownloadMeter()
    let play = NSButton(title: "继续收听", target: nil, action: nil)
    let more = NSButton(title: "查看专辑", target: nil, action: nil)
    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.cornerRadius = 14
        layer?.masksToBounds = true
        let heading = NSTextField(labelWithString: "接着听")
        heading.textColor = .secondaryLabelColor
        heading.font = .systemFont(ofSize: 12, weight: .semibold)
        name.font = .systemFont(ofSize: 22, weight: .bold)
        detail.textColor = .secondaryLabelColor
        detail.font = .systemFont(ofSize: 12)
        artwork.imageScaling = .scaleProportionallyUpOrDown
        artwork.wantsLayer = true
        artwork.layer?.masksToBounds = true
        artwork.layer?.cornerRadius = 7
        play.controlSize = .large
        play.bezelColor = .controlAccentColor
        play.image = NSImage(systemSymbolName: "play.fill", accessibilityDescription: nil)
        play.imagePosition = .imageLeading
        more.isBordered = false
        more.contentTintColor = .secondaryLabelColor
        for field in [name, detail] {
            field.lineBreakMode = .byTruncatingTail
            field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        }
        let actions = NSStackView(views: [play, more])
        actions.orientation = .vertical
        actions.spacing = 5
        actions.widthAnchor.constraint(equalToConstant: 118).isActive = true
        for v: NSView in [artwork, heading, name, progress, detail, actions] {
            v.translatesAutoresizingMaskIntoConstraints = false
            addSubview(v)
        }
        NSLayoutConstraint.activate([
            artwork.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 17),
            artwork.widthAnchor.constraint(equalToConstant: 78),
            artwork.heightAnchor.constraint(equalToConstant: 96),
            artwork.centerYAnchor.constraint(equalTo: centerYAnchor),
            actions.centerYAnchor.constraint(equalTo: centerYAnchor),
            actions.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -24),
            name.leadingAnchor.constraint(equalTo: artwork.trailingAnchor, constant: 18),
            name.trailingAnchor.constraint(equalTo: actions.leadingAnchor, constant: -24),
            name.centerYAnchor.constraint(equalTo: centerYAnchor, constant: -9),
            heading.bottomAnchor.constraint(equalTo: name.topAnchor, constant: -5),
            heading.leadingAnchor.constraint(equalTo: name.leadingAnchor),
            progress.leadingAnchor.constraint(equalTo: name.leadingAnchor),
            progress.trailingAnchor.constraint(equalTo: name.trailingAnchor),
            progress.heightAnchor.constraint(equalToConstant: 4),
            progress.topAnchor.constraint(equalTo: name.bottomAnchor, constant: 9),
            detail.topAnchor.constraint(equalTo: progress.bottomAnchor, constant: 6),
            detail.leadingAnchor.constraint(equalTo: name.leadingAnchor),
            detail.trailingAnchor.constraint(equalTo: name.trailingAnchor)
        ])
    }
    required init?(coder: NSCoder) { return nil }
    override func draw(_ dirtyRect: NSRect) {
        NSGradient(colors: [.systemMint.withAlphaComponent(0.19), .systemTeal.withAlphaComponent(0.10),
                            .systemBlue.withAlphaComponent(0.13)])?.draw(in: bounds, angle: -16)
    }
}

final class TopAlignedList: NSView {
    override var isFlipped: Bool { true }
}

final class TopAlignedClip: NSClipView {
    override var isFlipped: Bool { true }
}
