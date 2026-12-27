import AppKit
import QuartzCore

/// Owns the existing shelf status and commands. Choosing a catalog book
/// adds its name and image, without changing the scroller's height.
@MainActor
final class CatalogFooter: NSView {
    private let lens = GlassLens()
    private let title = NSTextField(labelWithString:"")
    private let jacket = SelectionCover(frame:.zero)
    private var barHeight, trailing, leading, centre: NSLayoutConstraint!
    private var active = false
    private var item = ""
    private var source: Data?
    private var sampling: Task<Void, Never>?
    private var capturedNight = false
    private let reflected = NSImageView()
    private var current: UInt32 = 0
    private var next = false
    let counter = DeskButton(title:"",target:nil,action:nil,kind:.plain,height:33,size:13)
    var onPage: (UInt32) -> Void = { _ in }
    var onOpen: () -> Void = {}
    override var isFlipped: Bool { true }

    func install(_ status: NSTextField, buttons: NSStackView) {
        wantsLayer = true
        counter.isHidden = true
        counter.inset = 5
        counter.target = self
        counter.action = #selector(pages)
        counter.toolTip = "查看已浏览的页码"
        jacket.target = self
        jacket.action = #selector(openSelected)
        jacket.isBordered = false
        jacket.isHidden = true
        jacket.wantsLayer = true
        jacket.focusRingType = .exterior
        title.font = .systemFont(ofSize:15,weight:.semibold)
        title.textColor = Palette.ink
        title.lineBreakMode = .byTruncatingTail
        title.setContentCompressionResistancePriority(.defaultLow,for:.horizontal)
        title.isHidden = true
        title.wantsLayer = true
        reflected.wantsLayer = true
        reflected.imageScaling = .scaleAxesIndependently
        reflected.isHidden = true
        reflected.setAccessibilityElement(false)
        buttons.setHuggingPriority(.required,for:.horizontal)
        for view in [reflected,jacket,title,status,buttons] as [NSView] {
            view.translatesAutoresizingMaskIntoConstraints = false
            addSubview(view)
        }
        trailing = buttons.trailingAnchor.constraint(equalTo:trailingAnchor,constant:-6)
        leading = status.leadingAnchor.constraint(equalTo:leadingAnchor,constant:6)
        centre = status.centerYAnchor.constraint(equalTo:centerYAnchor)
        barHeight = heightAnchor.constraint(equalToConstant:46)
        NSLayoutConstraint.activate([
            barHeight, trailing, leading, centre,
            buttons.centerYAnchor.constraint(equalTo:centerYAnchor),
            counter.widthAnchor.constraint(lessThanOrEqualToConstant:114),
            jacket.leadingAnchor.constraint(equalTo:leadingAnchor,constant:18),
            jacket.centerYAnchor.constraint(equalTo:centerYAnchor),
            jacket.widthAnchor.constraint(equalToConstant:36),
            jacket.heightAnchor.constraint(equalToConstant:44),
            status.trailingAnchor.constraint(lessThanOrEqualTo:buttons.leadingAnchor,constant:-8),
            title.leadingAnchor.constraint(equalTo:status.leadingAnchor),
            title.trailingAnchor.constraint(lessThanOrEqualTo:buttons.leadingAnchor,constant:-8),
            title.centerYAnchor.constraint(equalTo:centerYAnchor,constant:-10),
            reflected.leadingAnchor.constraint(equalTo:leadingAnchor,constant:6),
            reflected.centerYAnchor.constraint(equalTo:centerYAnchor),
            reflected.widthAnchor.constraint(equalToConstant:320),
            reflected.heightAnchor.constraint(equalToConstant:60)
        ])
    }
    func configure(catalog: Bool) {
        guard catalog != active else { return }
        active = catalog
        barHeight.constant = active ? 72:46
        trailing.constant = active ? -16:-6
        reset()
        needsDisplay = true
    }
    func position(_ text: String, index: UInt32, more: Bool) {
        current = index
        next = more
        counter.isHidden = !active || (!more && index == 0)
        counter.title = text.isEmpty ? "第 \(index+1) 页":text
        counter.setAccessibilityLabel(counter.title+" · 浏览过的页码")
    }
    @objc private func pages() {
        guard active, !counter.isHidden else { return }
        let menu = NSMenu()
        menu.autoenablesItems = false
        func option(_ at: UInt32) {
            let page = menu.addItem(withTitle:"第 \(at+1) 页",action:#selector(jump(_:)),keyEquivalent:"")
            page.target = self
            page.tag = Int(at)
            page.isEnabled = at != current
            page.state = at == current ? .on:.off
        }
        if current > 7 {
            option(0)
            menu.addItem(.separator())
        }
        let first: UInt32 = current > 7 ? current-6:0
        for i in first...current { option(i) }
        if next && current < UInt32.max { option(current+1) }
        menu.popUp(positioning:nil,at:NSPoint(x:0,y:counter.bounds.maxY),in:counter)
    }
    @objc private func jump(_ sender: NSMenuItem) {
        if active, !counter.isHidden, sender.tag >= 0 { onPage(UInt32(sender.tag)) }
    }
    @objc private func openSelected() { if !item.isEmpty { onOpen() } }

    func reset() {
        item = ""
        counter.isHidden = true
        counter.title = ""
        sampling?.cancel()
        source = nil
        reflected.image = nil
        reflected.isHidden = true
        jacket.isHidden = true
        jacket.image = nil
        jacket.bookID = ""
        jacket.toolTip = nil
        jacket.setAccessibilityLabel(nil)
        title.stringValue = ""
        title.toolTip = nil
        title.isHidden = true
        centre.constant = 0
        leading.constant = active ? 24:6
    }
    func select(_ book: Book?, cover: ShelfThumbnail?) {
        guard active else { return }
        let id = book?.id ?? ""
        if item != id {
            item = id
            leading.constant = book == nil ? 24:65
            centre.constant = book == nil ? 0:11
            title.stringValue = book?.title ?? ""
            title.toolTip = book.map { $0.title + "\n" + $0.subtitle }
            title.isHidden = book == nil
            jacket.isHidden = book == nil
            jacket.bookID = id
            jacket.toolTip = book.map { "打开专辑 · " + $0.title }
            jacket.setAccessibilityLabel(jacket.toolTip)
            if book != nil {
                revealCatalog(jacket)
                revealCatalog(title)
            }
        }
        if jacket.image !== cover?.image { jacket.image = cover?.image }
        if source != cover?.bytes {
            source = cover?.bytes
            renderLight()
        }
    }
    func refreshMaterial() {
        if active, source != nil {
            if !Glass.clear || reflected.image == nil || capturedNight != Glass.dark(self) { renderLight() }
        }
        needsDisplay = true
    }
    private func renderLight() {
        sampling?.cancel()
        reflected.isHidden = true
        reflected.image = nil
        guard Glass.clear, active, let bytes = source else { return }
        let dark = Glass.dark(self)
        capturedNight = dark
        sampling = Task { [weak self] in
            let image = await Task.detached(priority:.utility) {
                GlassScene(album:bytes)?.catalogLight(night:dark)
            }.value
            guard let self, !Task.isCancelled, Glass.clear, let image, self.active else { return }
            self.reflected.image = NSImage(cgImage:image,size:NSSize(width:320,height:60))
            self.reflected.isHidden = false
            if Glass.moves {
                let tint = CABasicAnimation(keyPath:"opacity")
                tint.fromValue = 0
                tint.toValue = 1
                tint.duration = 0.21
                self.reflected.layer?.add(tint,forKey:"audnext.catalog.arrival")
            }
        }
    }
    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsDisplay = true
        if active && capturedNight != Glass.dark(self) { renderLight() }
    }
    override func viewDidHide() {
        super.viewDidHide()
        lens.clear()
    }
    override func draw(_ dirtyRect: NSRect) {
        if active {
            lens.draw(self,as:.catalogBar,radius:20,inset:6)
            reflected.isHidden = !Glass.clear || reflected.image == nil
        } else { lens.clear() }
    }

    private final class SelectionCover: NSButton {
        var bookID = "" { didSet { needsDisplay = true } }
        override var isFlipped: Bool { true }
        override func draw(_ dirtyRect: NSRect) {
            NSGraphicsContext.saveGraphicsState()
            defer { NSGraphicsContext.restoreGraphicsState() }
            let shape = NSBezierPath(roundedRect:bounds,xRadius:7,yRadius:7)
            shape.addClip()
            Palette.primary.setFill()
            shape.fill()
            if let image, image.size.width > 0, image.size.height > 0 {
                let ratio = max(bounds.width/image.size.width,bounds.height/image.size.height)
                let w = image.size.width*ratio,h = image.size.height*ratio
                image.draw(in:NSRect(x:bounds.midX-w/2,y:bounds.midY-h/2,width:w,height:h),
                           from:.zero,operation:.sourceOver,fraction:1,respectFlipped:true,hints:nil)
            } else if let binding = GlassScene.bookplate(bookID) {
                Glass.paint(binding,in:bounds)
            } else if let icon = Artwork.icon("book-open") {
                Artwork.draw(icon,rect:bounds.insetBy(dx:9,dy:13),color:.white)
            }
            NSColor.white.withAlphaComponent(0.58).setStroke()
            shape.stroke()
            if isHighlighted {
                NSColor.black.withAlphaComponent(0.14).setFill()
                bounds.fill()
            }
        }
    }
}
