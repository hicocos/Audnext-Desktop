import AppKit

@MainActor
final class CoverGrid: NSCollectionView {
    var open: (Int) -> Void = { _ in }
    var selectedBook: Int { selectionIndexPaths.first?.item ?? -1 }

    func prepare() {
        let flow = NSCollectionViewFlowLayout()
        flow.scrollDirection = .vertical
        flow.itemSize = NSSize(width: 148, height: 234)
        flow.minimumInteritemSpacing = 6
        flow.minimumLineSpacing = 9
        flow.sectionInset = NSEdgeInsets(top: 12, left: 12, bottom: 12, right: 12)
        collectionViewLayout = flow
        isSelectable = true
        allowsEmptySelection = true
        allowsMultipleSelection = false
        backgroundColors = [.controlBackgroundColor]
        register(CoverTile.self, forItemWithIdentifier: CoverTile.key)
        let click = NSClickGestureRecognizer(target: self, action: #selector(openBook(_:)))
        click.numberOfClicksRequired = 2
        addGestureRecognizer(click)
        setAccessibilityLabel("封面网格")
    }
    @objc private func openBook(_ recognizer: NSClickGestureRecognizer) {
        guard let path = indexPathForItem(at: recognizer.location(in: self)) else { return }
        open(path.item)
    }
    override func keyDown(with event: NSEvent) {
        if (event.keyCode == 36 || event.keyCode == 76) && selectedBook >= 0 {
            open(selectedBook)
        } else { super.keyDown(with: event) }
    }
    func tile(_ row: Int) -> CoverTile? {
        item(at: IndexPath(item: row, section: 0)) as? CoverTile
    }
}

private final class TileSurface: NSView {
    var marked = false { didSet { needsDisplay = true } }
    override func draw(_ dirtyRect: NSRect) {
        if marked {
            let shape = NSBezierPath(roundedRect: bounds.insetBy(dx: 1, dy: 1), xRadius: 11, yRadius: 11)
            NSColor.controlAccentColor.withAlphaComponent(0.15).setFill()
            shape.fill()
            NSColor.controlAccentColor.setStroke()
            shape.lineWidth = 1.5
            shape.stroke()
        }
    }
}

@MainActor
final class CoverTile: NSCollectionViewItem {
    static let key = NSUserInterfaceItemIdentifier("CoverTile")
    private let surface = TileSurface(frame: NSRect(x: 0, y: 0, width: 148, height: 234))
    private let plate = NSView()
    private let spine = NSView()
    private let printTitle = NSTextField(wrappingLabelWithString: "")
    private let picture = NSImageView()
    private let name = NSTextField(labelWithString: "")
    let subtitle = NSTextField(labelWithString: "")
    private let meter = DownloadMeter()
    override var isSelected: Bool { didSet { surface.marked = isSelected } }

    override func loadView() {
        view = surface
        plate.wantsLayer = true
        plate.layer?.cornerRadius = 8
        plate.layer?.masksToBounds = true
        spine.wantsLayer = true
        spine.layer?.backgroundColor = NSColor.black.withAlphaComponent(0.14).cgColor
        printTitle.font = .systemFont(ofSize: 18, weight: .medium)
        printTitle.textColor = .white
        printTitle.maximumNumberOfLines = 3
        printTitle.lineBreakMode = .byTruncatingTail
        printTitle.preferredMaxLayoutWidth = 103
        let symbol = NSImageView()
        symbol.image = NSImage(systemSymbolName: "books.vertical", accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: 19, weight: .regular))
        symbol.contentTintColor = .white.withAlphaComponent(0.8)
        for child in [spine, printTitle, symbol] as [NSView] {
            child.translatesAutoresizingMaskIntoConstraints = false
            plate.addSubview(child)
        }
        picture.wantsLayer = true
        picture.layer?.cornerRadius = 8
        picture.layer?.masksToBounds = true
        picture.imageScaling = .scaleProportionallyUpOrDown
        name.font = .systemFont(ofSize: 15, weight: .semibold)
        subtitle.font = .systemFont(ofSize: 12)
        subtitle.textColor = .secondaryLabelColor
        for field in [name, subtitle] {
            field.lineBreakMode = .byTruncatingTail
            field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        }
        for child in [plate, picture, name, subtitle, meter] as [NSView] {
            child.translatesAutoresizingMaskIntoConstraints = false
            surface.addSubview(child)
        }
        NSLayoutConstraint.activate([
            plate.leadingAnchor.constraint(equalTo: surface.leadingAnchor, constant: 7),
            plate.topAnchor.constraint(equalTo: surface.topAnchor, constant: 8),
            plate.widthAnchor.constraint(equalToConstant: 134),
            plate.heightAnchor.constraint(equalToConstant: 164),
            picture.leadingAnchor.constraint(equalTo: plate.leadingAnchor),
            picture.trailingAnchor.constraint(equalTo: plate.trailingAnchor),
            picture.topAnchor.constraint(equalTo: plate.topAnchor),
            picture.bottomAnchor.constraint(equalTo: plate.bottomAnchor),
            spine.widthAnchor.constraint(equalToConstant: 8),
            spine.leadingAnchor.constraint(equalTo: plate.leadingAnchor),
            spine.topAnchor.constraint(equalTo: plate.topAnchor),
            spine.bottomAnchor.constraint(equalTo: plate.bottomAnchor),
            printTitle.leadingAnchor.constraint(equalTo: plate.leadingAnchor, constant: 18),
            printTitle.trailingAnchor.constraint(equalTo: plate.trailingAnchor, constant: -13),
            printTitle.topAnchor.constraint(equalTo: plate.topAnchor, constant: 15),
            symbol.trailingAnchor.constraint(equalTo: plate.trailingAnchor, constant: -14),
            symbol.bottomAnchor.constraint(equalTo: plate.bottomAnchor, constant: -13),
            name.leadingAnchor.constraint(equalTo: plate.leadingAnchor),
            name.trailingAnchor.constraint(equalTo: plate.trailingAnchor),
            name.topAnchor.constraint(equalTo: plate.bottomAnchor, constant: 7),
            subtitle.leadingAnchor.constraint(equalTo: name.leadingAnchor),
            subtitle.trailingAnchor.constraint(equalTo: name.trailingAnchor),
            subtitle.topAnchor.constraint(equalTo: name.bottomAnchor, constant: 2),
            meter.leadingAnchor.constraint(equalTo: name.leadingAnchor),
            meter.trailingAnchor.constraint(equalTo: name.trailingAnchor),
            meter.heightAnchor.constraint(equalToConstant: 3),
            meter.topAnchor.constraint(equalTo: subtitle.bottomAnchor, constant: 5)
        ])
    }

    func display(_ book: Book, cover: NSImage?) {
        _ = view
        let hash = book.id.utf8.reduce(UInt32(2166136261)) { ($0 ^ UInt32($1)) &* 16777619 }
        let palette = [0x1b6065, 0x524a7b, 0x30537c, 0x854b41, 0x355e55, 0x744763]
        let rgb = palette[Int(hash) % palette.count]
        plate.layer?.backgroundColor = NSColor(srgbRed: CGFloat((rgb >> 16) & 255) / 255,
            green: CGFloat((rgb >> 8) & 255) / 255, blue: CGFloat(rgb & 255) / 255, alpha: 1).cgColor
        printTitle.stringValue = book.title
        name.stringValue = book.title
        subtitle.stringValue = book.subtitle
        meter.isHidden = book.progress < 0 || book.progress >= 10000
        meter.fraction = CGFloat(max(0, book.progress)) / 10000
        surface.toolTip = book.title + "\n" + book.subtitle
        surface.setAccessibilityLabel(book.title + " " + book.subtitle)
        show(cover)
    }
    func show(_ cover: NSImage?) {
        picture.image = cover
        plate.isHidden = cover != nil
    }
}
