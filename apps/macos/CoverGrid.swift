import AppKit

@MainActor
final class CoverGrid: NSCollectionView {
    var open: (Int) -> Void = { _ in }
    var selectedBook: Int { selectionIndexPaths.first?.item ?? -1 }

    func prepare() {
        let flow = NSCollectionViewFlowLayout()
        flow.scrollDirection = .vertical
        flow.itemSize = ReadingStyle.tile
        flow.minimumInteritemSpacing = 6
        flow.minimumLineSpacing = 9
        flow.sectionInset = NSEdgeInsets(top: 2, left: 10, bottom: 4, right: 10)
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
    func changeDensity() {
        guard let flow = collectionViewLayout as? NSCollectionViewFlowLayout else { return }
        flow.itemSize = ReadingStyle.tile
        flow.invalidateLayout()
    }

    @objc private func openBook(_ recognizer: NSClickGestureRecognizer) {
        guard let path = indexPathForItem(at: recognizer.location(in: self)) else { return }
        if let actions = tile(path.item)?.actions {
            let buttons: [NSButton] = [actions.play, actions.more, actions.heart]
            for button in buttons where !button.isHidden {
                if button.bounds.contains(recognizer.location(in: button)) { return }
            }
        }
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
    weak var artwork: NSView?
    var marked = false { didSet { needsDisplay = true } }
    override func draw(_ dirtyRect: NSRect) {
        if marked && !Glass.clear {
            let shape = NSBezierPath(roundedRect: bounds.insetBy(dx: 1, dy: 1), xRadius: 11, yRadius: 11)
            Palette.soft.setFill()
            shape.fill()
            Palette.accent.setStroke()
            shape.lineWidth = 1.5
            shape.stroke()
        }
        if Glass.clear, let artwork, !artwork.isHidden, artwork.alphaValue > 0, !artwork.frame.isEmpty {
            let shadow = NSShadow()
            shadow.shadowOffset = NSSize(width: 0, height: -2)
            shadow.shadowBlurRadius = 6
            shadow.shadowColor = NSColor.black.withAlphaComponent(Glass.dark(self) ? 0.45 : 0.22)
            NSGraphicsContext.saveGraphicsState()
            shadow.set()
            Palette.color(0x143847).withAlphaComponent(0.88).setFill()
            NSBezierPath(roundedRect: artwork.frame.insetBy(dx: 1, dy: 0.5), xRadius: 9, yRadius: 9).fill()
            NSGraphicsContext.restoreGraphicsState()
        }
    }
}

private final class BindingPlate: NSView {
    var bookID = "" { didSet { needsDisplay = true } }
    override func draw(_ dirtyRect: NSRect) {
        if let print = GlassScene.bookplate(bookID) {
            Glass.paint(print,in:bounds)
        } else {
            Palette.bookplate(bookID).setFill()
            bounds.fill()
            NSColor.black.withAlphaComponent(0.14).setFill()
            NSRect(x:0,y:0,width:8,height:bounds.height).fill()
        }
    }
}

@MainActor
final class CoverTile: NSCollectionViewItem {
    static let key = NSUserInterfaceItemIdentifier("CoverTile")
    private let surface = TileSurface(frame: NSRect(x: 0, y: 0, width: 138, height: 222))
    private let plate = BindingPlate()
    private let printTitle = NSTextField(wrappingLabelWithString: "")
    private let picture = ShelfCover()
    let actions = BookActions()
    private let name = NSTextField(labelWithString: "")
    let subtitle = NSTextField(labelWithString: "")
    private let meter = DownloadMeter()
    override var isSelected: Bool { didSet { surface.marked = isSelected; actions.selected = isSelected } }

    private var plateHeight, titleTop: NSLayoutConstraint!

    override func loadView() {
        view = surface
        plate.wantsLayer = true
        plate.layer?.cornerRadius = 8
        plate.layer?.masksToBounds = true
        printTitle.font = .systemFont(ofSize: 18, weight: .medium)
        printTitle.textColor = .white
        printTitle.maximumNumberOfLines = 2
        printTitle.alignment = .center
        printTitle.cell?.usesSingleLineMode = false
        printTitle.cell?.wraps = true
        printTitle.cell?.truncatesLastVisibleLine = true
        printTitle.lineBreakMode = .byCharWrapping
        printTitle.preferredMaxLayoutWidth = 93
        printTitle.translatesAutoresizingMaskIntoConstraints = false
        plate.addSubview(printTitle)
        titleTop = printTitle.topAnchor.constraint(equalTo:plate.topAnchor,constant:38)
        picture.corner = 9
        name.textColor = Palette.ink
        name.font = .systemFont(ofSize: 15, weight: .semibold)
        subtitle.font = .systemFont(ofSize: 12)
        subtitle.textColor = Palette.secondary
        for field in [name, subtitle] {
            field.lineBreakMode = .byTruncatingTail
            field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        }
        for child in [plate, picture, name, subtitle, meter] as [NSView] {
            child.translatesAutoresizingMaskIntoConstraints = false
            surface.addSubview(child)
        }
        actions.attach(to:surface,artwork:plate,cover:picture,tile:true,detail:subtitle,meter:meter)
        surface.artwork = plate
        plateHeight = plate.heightAnchor.constraint(equalToConstant: ReadingStyle.height)
        let top = plate.topAnchor.constraint(equalTo: surface.topAnchor, constant: 8)
        let gap = name.topAnchor.constraint(equalTo: plate.bottomAnchor, constant: 7)
        actions.onHover = { [weak surface, weak top, weak gap] inside in
            guard let surface, let top, let gap else { return }
            let lift: CGFloat = inside && Glass.moves ? 3 : 0
            NSAnimationContext.runAnimationGroup { context in
                context.duration = Glass.moves ? 0.16 : 0
                context.timingFunction = CAMediaTimingFunction(name: .easeOut)
                top.animator().constant = 8 - lift
                gap.animator().constant = 7 + lift
            } completionHandler: { [weak surface] in surface?.needsDisplay = true }
            surface.needsDisplay = true
        }
        NSLayoutConstraint.activate([
            plate.leadingAnchor.constraint(equalTo: surface.leadingAnchor, constant: 7),
            top,
            plate.trailingAnchor.constraint(equalTo: surface.trailingAnchor, constant: -7),
            plateHeight,
            picture.leadingAnchor.constraint(equalTo: plate.leadingAnchor, constant: -ShelfCover.margin),
            picture.trailingAnchor.constraint(equalTo: plate.trailingAnchor, constant: ShelfCover.margin),
            picture.topAnchor.constraint(equalTo: plate.topAnchor, constant: -ShelfCover.margin),
            picture.bottomAnchor.constraint(equalTo: plate.bottomAnchor, constant: ShelfCover.margin),
            printTitle.leadingAnchor.constraint(equalTo: plate.leadingAnchor, constant: 14),
            printTitle.trailingAnchor.constraint(equalTo: plate.trailingAnchor, constant: -9),
            titleTop,
            name.leadingAnchor.constraint(equalTo: plate.leadingAnchor),
            name.trailingAnchor.constraint(equalTo: plate.trailingAnchor),
            gap,
            subtitle.leadingAnchor.constraint(equalTo: name.leadingAnchor),
            subtitle.trailingAnchor.constraint(equalTo: name.trailingAnchor),
            subtitle.topAnchor.constraint(equalTo: name.bottomAnchor, constant: 2),
            meter.leadingAnchor.constraint(equalTo: name.leadingAnchor),
            meter.trailingAnchor.constraint(equalTo: name.trailingAnchor),
            meter.heightAnchor.constraint(equalToConstant: 3),
            meter.topAnchor.constraint(equalTo: subtitle.bottomAnchor, constant: 5)
        ])
    }

    func display(_ book: Book, cover: ShelfThumbnail?) {
        _ = view
        plateHeight.constant = ReadingStyle.height
        // Clear both the duration/heart and the play key on short covers.
        titleTop.constant = max(37,(ReadingStyle.height*0.258).rounded())
        printTitle.preferredMaxLayoutWidth = ReadingStyle.width - 23
        printTitle.font = .systemFont(ofSize: ReadingStyle.width < 124 ? 14 : 17, weight: .semibold)
        name.font = .systemFont(ofSize: ReadingStyle.text(15), weight: .semibold)
        subtitle.font = .systemFont(ofSize: ReadingStyle.text(12))
        plate.bookID = book.id
        printTitle.stringValue = book.title
        name.displayMatches(book.title,ranges:book.titleMatches)
        updateProgress(book)
        show(cover)
    }
    func updateProgress(_ book: Book) {
        subtitle.displayMatches(book.byline ?? book.subtitle,ranges:book.byline == nil ? book.creditMatches:book.bylineMatches)
        meter.isHidden = book.completed || book.shelfFraction <= 0 || book.shelfFraction >= 10000
        meter.fraction = CGFloat(max(0, book.shelfFraction)) / 10000
        surface.toolTip = book.title + "\n" + book.subtitle
        surface.setAccessibilityLabel(book.title + " " + book.subtitle)
    }
    var coverView: ShelfCover { picture }
    func hasCover(_ cover: NSImage) -> Bool { !picture.isHidden && picture.image === cover }
    func show(_ cover: ShelfThumbnail?, animate: Bool = false) {
        picture.display(cover,animate:animate)
        picture.isHidden = cover == nil
        plate.isHidden = cover != nil
    }
}
