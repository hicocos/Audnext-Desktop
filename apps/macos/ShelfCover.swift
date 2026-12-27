import AppKit
import QuartzCore

struct ShelfThumbnail {
    let image: NSImage
    let bytes: Data
    let large: Bool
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
    private(set) var scene: GlassScene?
    weak var badge: ShelfBadge?
    weak var play: ShelfPlayButton?
    weak var secondary: ShelfMenuButton?
    weak var saveKey: ShelfMenuButton?
    private var thumbnail: ShelfThumbnail?
    private var symbol: NSImage?
    private var fallback = ""
    private var tracking: NSTrackingArea?
    private let light = GlassFeedback()
    var corner: CGFloat = 9
    var image: NSImage? { thumbnail?.image }
    var artwork: NSRect { bounds.insetBy(dx: Self.margin, dy: Self.margin) }

    func setOverlayAlpha(_ value: CGFloat) {
        play?.alphaValue = value
        badge?.alphaValue = value
        secondary?.alphaValue = value
        saveKey?.alphaValue = value
    }

    deinit { pending?.cancel() }

    func display(_ item: ShelfThumbnail?, symbol: NSImage? = nil, fallback: String = "", animate: Bool = false) {
        if image !== item?.image {
            clear()
            light.stop()
            layer?.removeAnimation(forKey:"audnext.cover.arrival")
            if animate, Glass.moves, item != nil {
                let fade = CABasicAnimation(keyPath:"opacity")
                fade.fromValue = 0.52
                fade.toValue = 1
                fade.duration = 0.19
                fade.timingFunction = CAMediaTimingFunction(name:.easeOut)
                layer?.add(fade,forKey:"audnext.cover.arrival")
            }
        }
        self.fallback = fallback
        thumbnail = item
        self.symbol = symbol
        needsDisplay = true
    }
    private func clear() {
        guard pending != nil || size != nil || scene != nil else { return }
        pending?.cancel()
        pending = nil
        size = nil
        edge = nil
        scene = nil
        badge?.needsDisplay = true
        play?.needsDisplay = true
        secondary?.needsDisplay = true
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

    func plane(in view: NSView) -> GlassPlane? {
        guard let scene, let image, image.size.width > 0, image.size.height > 0 else { return nil }
        let rect = artwork
        let scale = max(rect.width/image.size.width,rect.height/image.size.height)
        let w = image.size.width*scale, h = image.size.height*scale
        let extent = NSRect(x:rect.midX-w/2,y:rect.midY-h/2,width:w,height:h)
        return GlassPlane(scene:scene,frame:convert(extent,to:view))
    }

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
            let result = await Task.detached(priority:.utility) {
                let scene = GlassScene(album:bytes)
                return (scene,scene?.render(spec))
            }.value
            guard !Task.isCancelled, let self, size == key else { return }
            pending = nil
            if Glass.clear {
                scene = result.0
                edge = result.1
                badge?.needsDisplay = true
                play?.needsDisplay = true
                secondary?.needsDisplay = true
                saveKey?.needsDisplay = true
                needsDisplay = true
            } else { clear() }
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        let rect = artwork
        guard rect.width > 1, rect.height > 1 else { return }
        guard let thumbnail, let image, image.size.width > 0, image.size.height > 0 else {
            if let printed = GlassScene.bookplate(fallback) {
                NSGraphicsContext.saveGraphicsState()
                defer { NSGraphicsContext.restoreGraphicsState() }
                NSBezierPath(roundedRect:rect,xRadius:corner,yRadius:corner).addClip()
                Glass.paint(printed,in:rect)
                if let icon = Artwork.icon("book-open") {
                    Artwork.draw(icon,rect:NSRect(x:rect.midX-9,y:rect.midY-9,width:18,height:18),color:.white)
                }
            } else if let symbol {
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
        let visible = NSRect(x:rect.midX-w/2,y:rect.midY-h/2,width:w,height:h)
        image.draw(in:visible,from:.zero,operation:.sourceOver,fraction:1,respectFlipped:true,hints:nil)
        if let scene { light.refract(self,art:rect,source:visible,scene:scene) }
        NSGraphicsContext.restoreGraphicsState()
        guard Glass.clear else { clear(); light.stop(); return }
        sample(thumbnail.bytes)
        if let edge { Glass.paint(edge,in:bounds) }
        light.shine(path,radius:corner,dark:true)
    }
}

/// This is presentation of the existing transport clock. It never changes
/// a book's saved position, nor the target a server will choose on resume.
struct ShelfMark {
    let fraction: CGFloat?
    let chapter: String
    let state: String
    let elapsed: String

    init(_ album: Album, _ status: AudStatus) {
        let duration = album.duration > 0 ? album.duration : status.duration
        let position = max(0, status.position)
        fraction = duration > 0 ? min(1,CGFloat(position) / CGFloat(duration)) : nil
        state = status.state == 3 ? "已暂停" : status.state == 1 ? "缓冲中" : "正在听"
        chapter = album.chapterIndex(at:position).map { album.chapters[$0].name } ?? ""
        elapsed = timestamp(position)
    }

    private var percent: String? {
        guard let fraction else { return nil }
        return fraction < 0.01 ? "刚开始" : "\(Int(100*fraction))%"
    }
    var line: String {
        (percent ?? elapsed) + " · " + (chapter.isEmpty ? state : chapter)
    }
    var summary: String {
        let heading = chapter.isEmpty ? state : chapter
        let progress = percent.map { $0 == "刚开始" ? "刚开始  ·  " : "已听 \($0)  ·  " } ?? ""
        return progress + elapsed + "  ·  " + heading
    }
}

extension PlaybackController {
    var shelfMark: ShelfMark? {
        guard active, let album else { return nil }
        return ShelfMark(album,status)
    }
}

/// Samples the cover directly, behind the white type. Appearance is
/// independent of the hover hit zone so leaving mid-animation is reversible.
final class ShelfBadge: NSView {
    var permitsPlaceholder = false
    weak var cover: ShelfCover?
    private var label = ""
    private var active = false
    private let lens = GlassLens()
    private let amount = GlassSpring()
    private var shown = false

    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    func update(_ text: String, active: Bool, animated: Bool = true) {
        let next = !text.isEmpty
        if next {
            if label != text || self.active != active { needsDisplay = true }
            label = text
            self.active = active
        }
        guard shown != next || !animated else { return }
        shown = next
        amount.set(next ? 1:0,in:self,animate:animated && !isHiddenOrHasHiddenAncestor,
                   curve:next ? AUD_SPRING_CONTROL:AUD_SPRING_LEAVE)
        needsDisplay = true
    }
    override func viewDidHide() {
        super.viewDidHide()
        lens.clear()
        amount.set(shown ? 1:0,in:self,animate:false)
    }
    override func draw(_ dirtyRect: NSRect) {
        let t = min(1,max(0,amount.value))
        guard t > 0.01, permitsPlaceholder || cover?.image != nil, let ctx = NSGraphicsContext.current?.cgContext else { return }
        ctx.saveGState()
        defer { ctx.restoreGState() }
        ctx.setAlpha(t)
        ctx.translateBy(x:bounds.midX,y:bounds.midY + (isFlipped ? -1:1)*3*(1-t))
        ctx.scaleBy(x:0.90+0.1*t,y:0.78+0.22*t)
        ctx.translateBy(x:-bounds.midX,y:-bounds.midY)
        ctx.beginTransparencyLayer(auxiliaryInfo:nil)
        defer { ctx.endTransparencyLayer() }
        if !Glass.clear || cover?.image == nil || !lens.draw(self,as:.readout,radius:12,source:cover?.plane(in:self)) {
            Palette.color(0x102E3B).setFill()
            NSBezierPath(roundedRect:bounds,xRadius:12,yRadius:12).fill()
        }
        let icon = active ? Artwork.icon("audio-lines",13) : nil
        let style: [NSAttributedString.Key:Any] = [
            .foregroundColor:NSColor.white, .font:NSFont.monospacedDigitSystemFont(ofSize:11.5,weight:.semibold)]
        let text = label as NSString
        let size = text.size(withAttributes:style)
        let shift: CGFloat = icon == nil ? 0:16
        let x = round(bounds.midX - (size.width+shift)/2)
        if let icon {
            Artwork.draw(icon,rect:NSRect(x:x,y:round(bounds.midY-6.5),width:13,height:13),color:Palette.mint)
        }
        text.draw(at:NSPoint(x:x+shift,y:round(bounds.midY-size.height/2)),withAttributes:style)
    }
}

/// A single action is direct. Only books with a choice of additional
/// actions need a menu. List rows keep their ordinary trailing menu.
final class ShelfMenuButton: DeskButton, GlassSource {
    weak var cover: ShelfCover?
    var glassPlane: GlassPlane? { cover?.plane(in:self) }
    override func draw(_ dirtyRect: NSRect) {
        if cover != nil && !Glass.clear {
            Palette.nightInk.setFill()
            NSBezierPath(ovalIn:bounds).fill()
        }
        super.draw(dirtyRect)
    }
}
