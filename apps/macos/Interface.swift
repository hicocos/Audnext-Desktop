import AppKit

/// Shared tokens for the AppKit surfaces. Resolve colors in the appearance
/// of the specific window (a dark player can sit beside a light library).
@MainActor
enum Palette {
    static func color(_ rgb: Int) -> NSColor {
        NSColor(srgbRed: CGFloat((rgb >> 16) & 255) / 255, green: CGFloat((rgb >> 8) & 255) / 255,
                blue: CGFloat(rgb & 255) / 255, alpha: 1)
    }

    private static func pair(_ day: Int, _ night: Int) -> NSColor {
        let light = color(day), dark = color(night)
        return NSColor(name: nil) { appearance in
            appearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua ? dark : light
        }
    }

    static func printSeed(_ id: String) -> UInt32 {
        id.utf8.reduce(UInt32(2166136261)) { ($0 ^ UInt32($1)) &* 16777619 }
    }
    static func bookplate(_ id: String) -> NSColor {
        let hash = printSeed(id)
        let palette = [0x1b6065, 0x524a7b, 0x30537c, 0x854b41, 0x355e55, 0x744763]
        return color(palette[Int(hash) % palette.count])
    }

    static let canvas = pair(0xEBF3F6, 0x0B151F)
    static let paper = pair(0xFFFFFF, 0x151C22)
    static let rail = pair(0xF4F7F8, 0x10171D)
    static let favoriteInk = pair(0xBF2856,0xFF91AA)
    static let matchPaper = pair(0xFFE49A,0x704B12)
    static let matchInk = pair(0x503004,0xFFF4D5)
    static let chip = pair(0xF0F4F6, 0x23303A)
    static let ink = pair(0x142B38, 0xEFF5F7)
    static let secondary = pair(0x31505F, 0xC0D1D9)
    static let hint = pair(0x486270, 0xAAC1CB)
    static let rule = pair(0xE4EBED, 0x2B3942)
    static let line = pair(0xCFDCDF, 0x3E505B)
    static let accent = pair(0x065B53, 0x69E1C7)
    static let track = pair(0x08786B, 0x5FD9BC)
    static let soft = pair(0xD9F3EC, 0x15453F)
    static let hover = pair(0xE7EFF1, 0x2C3D47)
    static let primary = color(0x08786B)
    static let primaryHover = color(0x065F56)
    static let nightInk = color(0x103C48)
    static let mint = color(0x97EBD7)
    static let danger = pair(0xAD3C45,0xFFA1A6)
}

@MainActor
enum Artwork {
    private static var symbols: [String: NSImage] = [:]
    static func icon(_ key: String, _ size: CGFloat = 17) -> NSImage? {
        let id = key + "-" + String(describing: size)
        if let stored = symbols[id] { return stored }
        guard let path = Bundle.main.url(forResource: key, withExtension: "png", subdirectory: "Controls"),
              let icon = NSImage(contentsOf: path) else { return nil }
        icon.size = NSSize(width: size, height: size)
        icon.isTemplate = true
        symbols[id] = icon
        return icon
    }
    static func image(_ name: String, ext: String = "jpg") -> NSImage? {
        Bundle.main.url(forResource: name, withExtension: ext).flatMap { NSImage(contentsOf: $0) }
    }
    static func draw(_ icon: NSImage, rect: NSRect, color: NSColor, opacity: CGFloat = 1) {
        guard let context = NSGraphicsContext.current?.cgContext else { return }
        context.saveGState()
        context.setAlpha(opacity)
        context.beginTransparencyLayer(auxiliaryInfo: nil)
        icon.draw(in: rect, from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: [.interpolation: NSImageInterpolation.high.rawValue])
        context.setBlendMode(.sourceIn)
        context.setFillColor(color.cgColor)
        context.fill(rect)
        context.endTransparencyLayer()
        context.restoreGState()
    }
}

/// A real NSButton keeps keyboard activation, VoiceOver, tooltips and the
/// native target/action path. Only its presentation is customized.
@MainActor
class DeskButton: NSButton {
    enum Kind { case plain, soft, primary, light, glass, link, rail, round, main, inverse, heading, caption, danger, quietOnCard }
    var kind: Kind = .plain { didSet { invalidateIntrinsicContentSize(); needsDisplay = true } }
    var selected = false { didSet { if selected != oldValue { needsDisplay = true } } }
    var glyph: String? { didSet { if glyph != oldValue { invalidateIntrinsicContentSize(); needsDisplay = true } } }
    var portrait: NSImage? { didSet { needsDisplay = true } }
    var iconInk: NSColor? { didSet { if oldValue != iconInk { needsDisplay = true } } }
    var iconSize: CGFloat = 17 { didSet { invalidateIntrinsicContentSize(); needsDisplay = true } }
    var controlHeight: CGFloat = 34 { didSet { invalidateIntrinsicContentSize(); needsDisplay = true } }
    var inset: CGFloat = 13 { didSet { invalidateIntrinsicContentSize(); needsDisplay = true } }
    var gap: CGFloat = 7 { didSet { invalidateIntrinsicContentSize(); needsDisplay = true } }
    var radius: CGFloat = 9 { didSet { needsDisplay = true } }
    var iconOnly = false { didSet { if iconOnly != oldValue { invalidateIntrinsicContentSize(); needsDisplay = true } } }
    var leading = false
    var trailingInset: CGFloat = 0
    var hovering = false { didSet { needsDisplay = true } }
    private var tracking: NSTrackingArea?
    private let feedback = GlassFeedback()
    private let lens = GlassLens()
    private var playback: GlassPlayback?
    weak var transportLight: TransportLight?
    func showPlayback(_ state: Int32) {
        let symbol = state == 1 || state == 2 ? "pause-fill" : "play-fill"
        if glyph != symbol { glyph = symbol }
        if playback == nil { playback = GlassPlayback() }
        playback?.receive(state, in: self)
    }
    var opticalRole: Glass.Role?
    var selectionBehind = false
    private var onSheet = false
    var pressDirection: CGFloat = 0
    private var glassRadius: CGFloat {
        if kind == .round || kind == .main { return bounds.height / 2 }
        if Glass.enabled, bounds.height < 54 { return min(bounds.width, bounds.height) * 0.5 }
        return min(bounds.height / 2, radius)
    }
    init(title: String, target: AnyObject?, action: Selector?, kind: Kind = .plain, glyph: String? = nil,
         height: CGFloat = 34, size: CGFloat = 13) {
        super.init(frame: .zero)
        self.title = title
        self.target = target
        self.action = action
        self.kind = kind
        self.glyph = glyph
        controlHeight = height
        setButtonType(.momentaryChange)
        isBordered = false
        font = .systemFont(ofSize: size, weight: .medium)
        cell?.lineBreakMode = .byTruncatingTail
        focusRingType = .exterior
        if kind == .rail { leading = true; gap = 13; inset = 15; iconSize = 18 }
        if kind == .link { inset = 5 }
        if kind == .main || kind == .round || title.isEmpty { inset = 0 }
    }
    required init?(coder: NSCoder) { return nil }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: .zero, options: [.activeInKeyWindow, .inVisibleRect, .mouseEnteredAndExited, .mouseMoved],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }
    override func mouseEntered(with event: NSEvent) {
        hovering = true
        transportLight?.target(self, event: event)
        if isEnabled { feedback.track(self, event: event) }
    }
    override func mouseMoved(with event: NSEvent) {
        transportLight?.target(self, event: event, down: isHighlighted)
        if isEnabled { feedback.track(self, event: event) }
    }
    override func mouseExited(with event: NSEvent) {
        hovering = false
        transportLight?.exit(self)
        feedback.track(self, event: nil)
    }
    override func mouseDown(with event: NSEvent) {
        transportLight?.target(self, event: event, down: true)
        if isEnabled { feedback.track(self, event: event, down: true) }
        super.mouseDown(with: event)
        // Tracking may have ended off the button, or the action may have
        // opened a sheet, changed the page or disabled this control.
        guard let window, window.isKeyWindow, isEnabled, !isHiddenOrHasHiddenAncestor else {
            hovering = false
            transportLight?.exit(self)
            feedback.stop()
            return
        }
        hovering = visibleRect.contains(convert(window.mouseLocationOutsideOfEventStream, from: nil))
        let release = NSApp.currentEvent
        if hovering { transportLight?.target(self, event: release) }
        else { transportLight?.exit(self) }
        feedback.track(self, event: hovering ? (release?.window === window ? release : event) : nil)
    }
    override func viewDidHide() {
        super.viewDidHide()
        transportLight?.exit(self)
        playback?.suspend()
        feedback.stop()
        lens.clear()
        hovering = false
    }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { playback?.suspend(); feedback.stop(); lens.clear(); hovering = false }
        var parent = superview
        while let view = parent, !(view is GlassSheet) { parent = view.superview }
        onSheet = parent != nil
    }
    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        needsDisplay = true
    }
    override var intrinsicContentSize: NSSize {
        let label = iconOnly || imagePosition == .imageOnly ? "" : title
        let width = ceil((label as NSString).size(withAttributes: [.font: font ?? NSFont.systemFont(ofSize: 13)]).width)
        let symbol = glyph != nil || (image != nil && imagePosition != .noImage)
        return NSSize(width: label.isEmpty ? controlHeight : width + 2 * inset + (symbol ? iconSize + gap : 0) + 2,
                      height: controlHeight)
    }
    private var outline: NSBezierPath {
        let r = glassRadius
        return NSBezierPath(roundedRect: bounds, xRadius: r, yRadius: r)
    }
    func finishPopover() { if isEnabled { feedback.releaseLight(self) } }
    func refractSample(in rect: NSRect) {
        guard Glass.moves && Glass.clear, let image = Glass.scene(Glass.dark(self) ? 8:7) else { return }
        feedback.refract(self,art:rect,source:rect,scene:image,sample:true)
    }
    func drawGlint() {
        feedback.shine(outline, radius: glassRadius, dark: Glass.dark(self))
    }
    override func drawFocusRingMask() { outline.fill() }
    override var focusRingMaskBounds: NSRect { bounds }
    override func draw(_ dirtyRect: NSRect) {
        let pressed = isEnabled && isHighlighted
        let hot = isEnabled && (hovering || pressed)
        var bg: NSColor = hot ? Palette.hover : .clear
        var ink = Palette.ink
        switch kind {
        case .main, .primary:
            bg = hot ? Palette.primaryHover : Palette.primary
            ink = .white
        case .light: bg = hot ? Palette.mint : .white; ink = Palette.nightInk
        case .glass: bg = .white.withAlphaComponent(hot ? 0.25 : 0.13); ink = .white
        case .inverse: bg = .white.withAlphaComponent(hot ? 0.22 : 0); ink = .white
        case .soft: bg = hot ? Palette.hover : Palette.chip
        case .link: ink = Palette.accent
        case .danger: ink = Palette.danger
        case .quietOnCard: bg = hot ? Palette.hover : Palette.paper; ink = Palette.ink
        case .heading: bg = .clear; ink = hot ? Palette.accent : Palette.ink
        case .caption: bg = .clear; ink = hot ? Palette.accent : Palette.secondary
        case .rail: ink = selected ? Palette.accent : Palette.ink
        case .plain, .round: ink = hot ? Palette.accent : Palette.secondary
        }
        if selected { bg = Palette.soft; ink = Palette.accent }
        let alpha: CGFloat = isEnabled ? 1 : 0.42
        NSGraphicsContext.saveGraphicsState()
        defer { NSGraphicsContext.restoreGraphicsState() }
        if Glass.enabled, isEnabled, kind != .caption, kind != .heading {
            feedback.transform(in: bounds, direction: pressDirection)
        }
        let active = selected && !selectionBehind
        let role: Glass.Role? = active ? .selection : kind == .main && playback != nil ? (opticalRole ?? .playKey) :
            (kind == .main || kind == .primary) ? .primary : opticalRole
        let glass = Glass.clear && !(kind == .caption || kind == .heading)
        let dark = Glass.dark(self)
        let visible = isEnabled && glass && (role.map { lens.draw(self, as: $0, radius: glassRadius) } ?? false)
        if !visible {
            if Glass.solid, selectionBehind && selected { bg = .clear }
            if Glass.solid, kind == .glass { bg = Palette.nightInk }
            if glass {
                if selectionBehind && selected { bg = .clear }
                else if kind == .soft || kind == .quietOnCard {
                    if !active { bg = dark ? NSColor.white.withAlphaComponent(hot ? 0.17 : 0.10)
                                          : NSColor.white.withAlphaComponent(hot ? 0.89 : 0.61) }
                } else if transportLight != nil && Glass.moves && !active && bg == Palette.hover {
                    bg = .clear
                } else if hot && !active && bg == Palette.hover {
                    bg = NSColor.white.withAlphaComponent(dark ? 0.10 : 0.51)
                }
            }
            if glass && onSheet && kind == .soft && !selected && isEnabled {
                // Small actions need a readable edge against a bright
                // frosted sheet, without sampling clear artwork through it.
                let path = NSBezierPath(roundedRect:bounds.insetBy(dx:0.6,dy:0.6),xRadius:glassRadius,yRadius:glassRadius)
                let top = NSColor.white.withAlphaComponent(dark ? (hot ? 0.19:0.12):0.91)
                let bottom = dark ? NSColor.white.withAlphaComponent(hot ? 0.12:0.055) :
                    Palette.accent.withAlphaComponent(hot ? 0.095:0.035)
                NSGradient(starting:top,ending:bottom)?.draw(in:path,angle:isFlipped ? 90:-90)
                (dark ? NSColor.white:Palette.accent).withAlphaComponent(hot ? 0.33:0.16).setStroke()
                path.stroke()
            } else {
                bg.withAlphaComponent(bg.alphaComponent * alpha).setFill()
                outline.fill()
            }
            if glass, bg.alphaComponent > 0, kind != .rail || !selectionBehind, !(onSheet && kind == .soft) {
                NSColor.white.withAlphaComponent(dark ? 0.21 : 0.64).setStroke()
                outline.lineWidth = 1.7
                outline.stroke()
            }
        }
        if glass && isEnabled {
            feedback.shine(outline, radius: glassRadius, dark: dark || kind == .main || kind == .primary)
        }
        if pressed { NSColor.black.withAlphaComponent(0.1).setFill(); outline.fill() }
        if NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast && kind != .link {
            ink.withAlphaComponent(0.7).setStroke()
            outline.stroke()
        }
        if let playback {
            if isEnabled, playback.paint(self) { return }
            playback.suspend()
        }
        let label = iconOnly || imagePosition == .imageOnly ? "" : title
        let paragraph = NSMutableParagraphStyle()
        paragraph.lineBreakMode = .byTruncatingTail
        let attributes: [NSAttributedString.Key: Any] = [
            .font: font ?? NSFont.systemFont(ofSize: 13), .paragraphStyle: paragraph,
            .foregroundColor: ink.withAlphaComponent(alpha)
        ]
        let size = (label as NSString).size(withAttributes: attributes)
        let symbol = glyph.flatMap { Artwork.icon($0, iconSize) } ?? (imagePosition == .noImage ? nil : image)
        let occupied = symbol == nil ? 0 : iconSize + (label.isEmpty ? 0 : gap)
        let padding = label.isEmpty ? 0 : inset
        let left = leading ? padding : max(padding, floor((bounds.width - occupied - ceil(size.width)) / 2))
        let baseline = bounds.midY + (pressed ? 1 : 0)
        if let symbol {
            let rect = NSRect(x: left, y: floor(baseline - iconSize / 2), width: iconSize, height: iconSize)
            if let portrait {
                NSGraphicsContext.saveGraphicsState()
                NSBezierPath(ovalIn:rect).addClip()
                portrait.draw(in:rect,from:.zero,operation:.sourceOver,fraction:alpha,respectFlipped:true,hints:nil)
                NSGraphicsContext.restoreGraphicsState()
            } else { Artwork.draw(symbol,rect:rect,color:iconInk ?? ink,opacity:alpha) }
        }
        let start = left + occupied
        if !label.isEmpty {
            (label as NSString).draw(in: NSRect(x: start, y: floor(baseline - size.height / 2),
                                    width: max(0, bounds.width - padding - start - trailingInset), height: ceil(size.height)),
                                    withAttributes: attributes)
        }
    }
}
