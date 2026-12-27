import AppKit

struct ShelfThumbnail {
    let image: NSImage
    let bytes: Data
}

/// Keep the art, its refracting edge and the shadow in the same view. Moving
/// the cover to the album can hide all three without hiding the play button.
final class ShelfCover: NSView {
    static let margin: CGFloat = 7
    private struct Size: Equatable {
        let width, height: UInt32
        let radius, scale: CGFloat
        let dark: Bool
    }
    private var pending: Task<Void, Never>?
    private var size: Size?
    private var edge: CGImage?
    private var thumbnail: ShelfThumbnail?
    private var symbol: NSImage?
    private var tracking: NSTrackingArea?
    private let light = GlassFeedback()
    var corner: CGFloat = 9
    var image: NSImage? { thumbnail?.image }
    var artwork: NSRect { bounds.insetBy(dx: Self.margin, dy: Self.margin) }

    deinit { pending?.cancel() }

    func display(_ item: ShelfThumbnail?, symbol: NSImage? = nil) {
        if image !== item?.image {
            clear()
            light.stop()
        }
        thumbnail = item
        self.symbol = symbol
        needsDisplay = true
    }
    private func clear() {
        pending?.cancel()
        pending = nil
        size = nil
        edge = nil
    }

    override func viewDidHide() {
        super.viewDidHide()
        clear()
        light.stop()
    }
    override func viewDidUnhide() { super.viewDidUnhide(); needsDisplay = true }
    override func viewDidChangeBackingProperties() {
        super.viewDidChangeBackingProperties()
        needsDisplay = true
    }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: .zero, options: [.inVisibleRect,.activeInKeyWindow,.mouseEnteredAndExited,.mouseMoved],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }
    override func mouseEntered(with event: NSEvent) { mouseMoved(with: event) }
    override func mouseMoved(with event: NSEvent) {
        guard thumbnail != nil, Glass.clear else { return }
        light.track(self, event: artwork.contains(convert(event.locationInWindow,from:nil)) ? event : nil)
    }
    override func mouseExited(with event: NSEvent) { light.track(self, event:nil) }

    private func sample(_ bytes: Data) {
        let scale = min(window?.backingScaleFactor ?? 1, 2)
        guard scale > 0, bounds.width < 530, bounds.height < 530 else { return }
        let key = Size(width: UInt32((bounds.width*scale).rounded()), height: UInt32((bounds.height*scale).rounded()),
                       radius: corner, scale: scale, dark: Glass.dark(self))
        guard size != key else { return }
        clear()
        size = key
        let spec = AudGlassLens(width:key.width,height:key.height,scale:Float(scale),
            left:0,top:0,scene_width:0,scene_height:0,radius:Float(corner),inset:Float(Self.margin),
            role:Glass.Role.sleeve.rawValue,dark:key.dark ? 1:0)
        pending = Task { [weak self] in
            // Coalesce reflows and let a recycled item cancel before decode.
            await Task.yield()
            guard !Task.isCancelled else { return }
            let result = await Task.detached(priority:.utility) { GlassScene(album:bytes)?.render(spec) }.value
            guard !Task.isCancelled, let self, size == key else { return }
            pending = nil
            if Glass.clear {
                edge = result
                needsDisplay = true
            } else { clear() }
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        let rect = artwork
        guard rect.width > 1, rect.height > 1 else { return }
        guard let thumbnail, let image, image.size.width > 0, image.size.height > 0 else {
            if let symbol {
                let side = min(29,rect.width)
                Artwork.draw(symbol, rect:NSRect(x:rect.midX-side/2,y:rect.midY-side/2,width:side,height:side),
                             color:Palette.secondary)
            }
            return
        }
        let path = NSBezierPath(roundedRect:rect,xRadius:corner,yRadius:corner)
        let scale = max(rect.width/image.size.width,rect.height/image.size.height)
        let w = image.size.width*scale, h = image.size.height*scale
        NSGraphicsContext.saveGraphicsState()
        path.addClip()
        image.draw(in:NSRect(x:rect.midX-w/2,y:rect.midY-h/2,width:w,height:h), from:.zero,
                   operation:.sourceOver,fraction:1,respectFlipped:true,hints:nil)
        NSGraphicsContext.restoreGraphicsState()
        guard Glass.clear else { clear(); light.stop(); return }
        sample(thumbnail.bytes)
        if let edge { Glass.paint(edge,in:bounds) }
        light.shine(path,radius:corner,dark:true)
    }
}
