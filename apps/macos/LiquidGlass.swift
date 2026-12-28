import AppKit
import QuartzCore

/// Material settings are local to the computer. Resolve accessibility and
/// colour for the current view, including a dark player over a light library.
@MainActor
enum Glass {
    enum Role: UInt32 {
        case control, rail, player, sheet, login, selection, primary, inverse, album, thumb
        case field, readout, jacket, reading, transport, playKey, keyLight, selectedItem, hoveredItem, sleeve, pearl, tray, preset, highlight
        case albumLight, roomLight, coverKey, previewLine, crossing, soundLight, miniature, accessory
        case settingsRail, settingsCard, category, sample, browseTrack, finderSheet, scopeLens, catalogBar
    }
    static private(set) var flags = aud_material_flags()
    // Only the isolated native screenshot harness supplies a simulated
    // display preference. Regular windows always honor the system setting.
    private static let preview: Bool = {
        let env = ProcessInfo.processInfo.environment
        guard env["AUDNEXT_TEST_TRANSPARENCY"] == "1", env["AUDNEXT_TEST_RENDER"] != nil,
              env["AUDNEXT_SMOKE_PORT"] != nil,
              CommandLine.arguments.contains("--download-smoke") || CommandLine.arguments.contains("--offline-smoke") else { return false }
        print("Synthetic display · system reduce transparency = \(NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency), contrast = \(NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast)")
        return true
    }()
    static var classic: Bool { flags & AUD_MATERIAL_CLASSIC != 0 }
    static var enabled: Bool { !classic && !NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast }
    static var clear: Bool {
        enabled && flags & AUD_MATERIAL_OPAQUE == 0 &&
            (preview || !NSWorkspace.shared.accessibilityDisplayShouldReduceTransparency)
    }
    static var solid: Bool { enabled && !clear }
    static var moves: Bool {
        enabled && flags & AUD_MATERIAL_STILL == 0 && (preview || !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion)
    }
    static func dark(_ view: NSView) -> Bool {
        view.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    }
    static func refresh(force: Bool = false) {
        let previous = flags
        flags = aud_material_flags()
        guard previous != flags || force else { return }
        if !clear { scenes.removeAllObjects() }
        func redraw(_ view: NSView) {
            view.needsDisplay = true
            view.needsLayout = true
            if view is GlassSwitch { view.superview?.invalidateIntrinsicContentSize() }
            if !moves {
                for key in ["audnext.unfold","audnext.settings.page","audnext.settings.arrival","audnext.mini.reveal","audnext.catalog.arrival","audnext.catalog.favorite","audnext.cover.arrival"] {
                    view.layer?.removeAnimation(forKey:key)
                }
            }
            view.subviews.forEach(redraw)
        }
        for window in NSApp.windows {
            if let root = window.contentView, root is GlassSource {
                if !(root is GlassSheet) { titlebar(window) }
                redraw(root)
            }
        }
    }
    // Keep the standard traffic lights and drag region. Only tint the
    // background already present under the system title bar.
    static func titlebar(_ window: NSWindow?) {
        guard let window, let root = window.contentView else { return }
        let signingIn = (root as? LibraryBackground)?.signInOverlay?.isHidden == false
        let focus = (window as? ReaderWindow)?.immersive == true
        let active = enabled && (!signingIn || clear)
        window.titlebarAppearsTransparent = active
        window.titlebarSeparatorStyle = active ? .none : .automatic
        window.titleVisibility = active && (signingIn || focus) ? .hidden : .visible
        if active {
            if signingIn { window.backgroundColor = Palette.color(0x2C5060) }
            else if focus { window.backgroundColor = Palette.color(0x1B354B) }
            else if solid { window.backgroundColor = Palette.canvas }
            else { window.backgroundColor = Palette.color(dark(root) ? 0x122D45 : 0xC7E8F2) }
        } else { window.backgroundColor = .windowBackgroundColor }
    }

    private static let scenes: NSCache<NSNumber, GlassScene> = {
        let cache = NSCache<NSNumber, GlassScene>()
        cache.totalCostLimit = 42 * 1024 * 1024
        return cache
    }()
    static func releaseLoginScene() {
        scenes.removeObject(forKey: NSNumber(value: 2))
    }
    static func scene(_ id: UInt32) -> GlassScene? {
        guard clear else { return nil }
        let key = NSNumber(value: id)
        if let cached = scenes.object(forKey: key) { return cached }
        guard let scene = GlassScene(aud_glass_scene(id, nil, 0, 0, 0)) else { return nil }
        scenes.setObject(scene, forKey: key, cost: scene.cost)
        return scene
    }
    static func paint(_ image: CGImage, in rect: NSRect, fraction: CGFloat = 1) {
        NSImage(cgImage: image, size: rect.size).draw(in: rect, from: .zero, operation: .sourceOver,
            fraction: fraction, respectFlipped: true, hints: [.interpolation: NSImageInterpolation.high.rawValue])
    }
    static func card(_ view: NSView, selected: Bool = false, hot: Bool = false) {
        let path = NSBezierPath(roundedRect: view.bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 16, yRadius: 16)
        let night = dark(view)
        let fill: CGFloat = night ? (hot ? 0.16 : 0.076) : (hot ? 0.87 : 0.58)
        (selected ? Palette.soft.withAlphaComponent(0.91) : .white.withAlphaComponent(fill)).setFill()
        path.fill()
        (selected ? Palette.accent.withAlphaComponent(0.55) : .white.withAlphaComponent(night ? 0.15 : 0.71)).setStroke()
        path.stroke()
    }
    static func wallpaper(_ view: NSView) -> GlassPlane? {
        guard let scene = scene(dark(view) ? 1 : 0) else { return nil }
        return GlassPlane(scene: scene, frame: view.bounds)
    }
}

/// Keep the system scroll hit zone, page jumps and thumb tracking. On a
/// transparent list, an always-visible scrollbar should not add a second
/// opaque column next to the floating sidebar or through the sheet.
private final class GlassScroller: NSScroller {
    override class var isCompatibleWithOverlayScrollers: Bool { true }
    override var isOpaque: Bool { false }
    // Legacy scrollers normally paint a white slot in updateLayer(). Use
    // normal drawing instead, leaving native overlay fade and tracking alone.
    override var wantsUpdateLayer: Bool { false }

    override func draw(_ dirtyRect: NSRect) {
        guard Glass.enabled, scrollerStyle == .legacy else { super.draw(dirtyRect); return }
        drawKnob()
    }

    override func drawKnobSlot(in slotRect: NSRect, highlight flag: Bool) {
        if !Glass.enabled || scrollerStyle != .legacy { super.drawKnobSlot(in: slotRect, highlight: flag) }
    }

    override func drawKnob() {
        guard Glass.enabled, scrollerStyle == .legacy else { super.drawKnob(); return }
        let knob = rect(for: .knob)
        guard isEnabled, knob.height > 0, bounds.width > 0 else { return }
        let held = hitPart == .knob
        let width = min(bounds.width, held ? 7 : 5)
        let shape = NSRect(x: bounds.midX - width / 2, y: knob.minY,
                           width: width, height: knob.height)
        Palette.ink.withAlphaComponent(held ? 0.71 : 0.49).setFill()
        NSBezierPath(roundedRect: shape, xRadius: width / 2, yRadius: width / 2).fill()
    }
}

extension NSScrollView {
    func prepareVerticalList() {
        drawsBackground = false
        hasVerticalScroller = true
        autohidesScrollers = true
        scrollerStyle = NSScroller.preferredScrollerStyle
        verticalScroller = GlassScroller(frame: NSRect(x: 0, y: 0, width: 15, height: 100))
    }
}

/// The immutable Rust scene is retained while a worker is sampling it.
/// No access to AppKit or the reader happens on the rendering queue.
final class GlassScene: @unchecked Sendable {
    /// The provider can outlive the view or cache entry. Both retain this
    /// immutable backing store, which releases the Rust scene exactly once.
    private final class Storage: @unchecked Sendable {
        let raw: OpaquePointer
        init(_ scene: OpaquePointer) { raw = scene }
        deinit { aud_glass_free(raw) }
    }
    private let storage: Storage
    let id = UUID()
    let image: CGImage
    var cost: Int { image.width * image.height * 5 }

    init?(_ scene: OpaquePointer?) {
        guard let scene else { return nil }
        let store = Storage(scene)
        var w: UInt32 = 0, h: UInt32 = 0
        let pixels = aud_glass_pixels(scene, &w, &h)
        guard let image = Self.image(pixels, w, h, owner: store) else { return nil }
        self.image = image
        storage = store
    }
    convenience init?(album data: Data?) {
        guard let data, data.count < 32*1024*1024 else { return nil }
        self.init(data.withUnsafeBytes { bytes in
            aud_glass_scene(5, bytes.bindMemory(to: UInt8.self).baseAddress, UInt32(data.count), 0, 0)
        })
    }

    private static func image(_ pixels: OpaquePointer?, _ w: UInt32, _ h: UInt32,
                              owner: Storage? = nil) -> CGImage? {
        guard let pixels, let bytes = aud_image_bytes(pixels) else { return nil }
        let length = Int(aud_image_size(pixels))
        let data: NSData
        if let owner {
            // Immutable NSData retains the source instead of duplicating
            // each large wallpaper. Small rendered patches are owned copies.
            data = NSData(bytesNoCopy: UnsafeMutableRawPointer(mutating: bytes), length: length,
                          deallocator: { _,_ in withExtendedLifetime(owner) {} })
        } else {
            data = NSData(bytes: bytes, length: length)
        }
        guard let provider = CGDataProvider(data: data as CFData),
              let space = CGColorSpace(name: CGColorSpace.sRGB) else { return nil }
        return CGImage(width: Int(w), height: Int(h), bitsPerComponent: 8, bitsPerPixel: 32,
                       bytesPerRow: Int(w) * 4, space: space,
                       bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedFirst.rawValue)
                           .union(.byteOrder32Little),
                       provider: provider, decode: nil, shouldInterpolate: true, intent: .defaultIntent)
    }
    @MainActor private static var badges = [UInt32: CGImage]()
    @MainActor static func badge(_ palette: UInt32) -> CGImage? {
        if let image = badges[palette] { return image }
        guard let raw = aud_glass_badge(palette) else { return nil }
        defer { aud_image_free(raw) }
        let image = Self.image(raw,120,120)
        badges[palette] = image
        return image
    }

    @MainActor private static var marks = [UInt32:CGImage]()
    @MainActor static func soundMark(_ index: UInt32, night: Bool) -> CGImage? {
        let key = index*2 + (night ? 1 : 0)
        if let image = marks[key] { return image }
        guard let raw = aud_glass_sound_mark(index,night ? 1 : 0) else { return nil }
        defer { aud_image_free(raw) }
        let image = Self.image(raw,96,60)
        marks[key] = image
        return image
    }

    static func alarm(_ minutes: Int32) -> CGImage? {
        guard let image = aud_glass_alarm(minutes) else { return nil }
        defer { aud_image_free(image) }
        return Self.image(image,144,144)
    }

    static func readingRim() -> CGImage? {
        guard let image = aud_glass_reading_rim() else { return nil }
        defer { aud_image_free(image) }
        return Self.image(image,384,36)
    }

    static func playIcon(_ state: Int32, from: Float, elapsed: Int32, mix: inout Float) -> CGImage? {
        guard let image = aud_glass_play(state, from, elapsed, &mix) else { return nil }
        defer { aud_image_free(image) }
        return Self.image(image, 96, 96)
    }

    static func toggle(_ phase: Float, _ pressure: Float, _ hover: Float, _ dark: Bool) -> CGImage? {
        guard let image = aud_glass_switch(phase, pressure, hover, dark ? 1:0) else { return nil }
        defer { aud_image_free(image) }
        return Self.image(image,156,96)
    }

    static func trim(_ spec: AudGlassTrim) -> CGImage? {
        guard let image = aud_glass_trim(spec) else { return nil }
        defer { aud_image_free(image) }
        return Self.image(image,spec.width,spec.height)
    }

    static func ruler(_ duration: Int64, at: Int64, origin: Int64, glass: Bool) -> CGImage? {
        guard let image = aud_glass_ruler(duration,at,origin,glass ? 1:0) else { return nil }
        defer { aud_image_free(image) }
        return Self.image(image,512,48)
    }

    static func track(_ spec: AudGlassTrack, marks: [Float], pins: [Float], keep: Range<Float>?, cue: Bool = false) -> CGImage? {
        let raw: OpaquePointer?
        if cue { raw = aud_glass_cue_track(spec) }
        else if keep != nil || !pins.isEmpty {
            raw = marks.withUnsafeBufferPointer { ticks in
                pins.withUnsafeBufferPointer { points in
                    aud_glass_timeline(spec,ticks.baseAddress,UInt32(ticks.count),points.baseAddress,
                                       UInt32(points.count),keep?.lowerBound ?? 0,keep?.upperBound ?? 1)
                }
            }
        } else {
            raw = marks.withUnsafeBufferPointer { buffer in
                aud_glass_track(spec, buffer.baseAddress, UInt32(buffer.count))
            }
        }
        guard let image = raw else { return nil }
        defer { aud_image_free(image) }
        return Self.image(image, spec.width, spec.height)
    }

    func coloured(by cover: GlassScene, style: UInt32) -> GlassScene? {
        GlassScene(aud_glass_album(storage.raw, cover.storage.raw, style))
    }

    func banner(cover: GlassScene?, ratio: Float, dark: Bool) -> GlassScene? {
        GlassScene(aud_glass_banner(storage.raw, cover?.storage.raw, ratio, dark ? 1:0))
    }

    /// Only the reduced, prefiltered pyramid survives the read.
    static func frosted(_ snapshot: CGImage) async -> GlassScene? {
        await Task.detached(priority: .userInitiated) { () -> GlassScene? in
            let scale = min(1, 1440 / CGFloat(max(snapshot.width, snapshot.height)))
            let w = max(1, Int(CGFloat(snapshot.width) * scale))
            let h = max(1, Int(CGFloat(snapshot.height) * scale))
            let fmt = CGBitmapInfo.byteOrder32Little.rawValue | CGImageAlphaInfo.premultipliedFirst.rawValue
            guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 4*w,
                                      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: fmt) else { return nil }
            ctx.interpolationQuality = .high
            ctx.draw(snapshot, in: CGRect(x: 0, y: 0, width: w, height: h))
            guard let bytes = ctx.data?.assumingMemoryBound(to: UInt8.self) else { return nil }
            return GlassScene(aud_glass_scene(6, bytes, UInt32(4*w*h), UInt32(w), UInt32(h)))
        }.value
    }

    func finder(_ spec: AudGlassLens, _ light: AudFinderLight) -> CGImage? {
        guard let pixels = aud_glass_finder(storage.raw, spec, light) else { return nil }
        defer { aud_image_free(pixels) }
        return Self.image(pixels, spec.width, spec.height)
    }

    func catalogLight(night: Bool) -> CGImage? {
        guard let pixels = aud_glass_catalog_reflection(storage.raw,night ? 1:0) else { return nil }
        defer { aud_image_free(pixels) }
        return Self.image(pixels,640,120)
    }

    static func transfer(_ state: Int32, progress: Int32, lift: Float, night: Bool) -> CGImage? {
        guard let raw = aud_glass_transfer(state,progress,lift,night ? 1:0) else { return nil }
        defer { aud_image_free(raw) }
        return Self.image(raw,240,192)
    }

    static func stationery(_ kind: UInt32, lift: Float, night: Bool) -> CGImage? {
        guard let raw = aud_glass_stationery(kind, lift, night ? 1 : 0) else { return nil }
        defer { aud_image_free(raw) }
        return Self.image(raw, 240, 192)
    }

    static func searchArt(_ offset: NSPoint, night: Bool, scan: Float? = nil) -> CGImage? {
        let pixels: OpaquePointer?
        if let scan { pixels = aud_glass_searching(scan,night ? 1:0) }
        else { pixels = aud_glass_catalog(Float(offset.x),Float(offset.y),night ? 1:0) }
        guard let raw = pixels else { return nil }
        defer { aud_image_free(raw) }
        return Self.image(raw,480,288)
    }

    // A bounded set of lettering-free prints. No identifiers, titles or
    // account-specific artwork are retained in the cache.
    @MainActor private static var prints = [UInt32:CGImage]()
    @MainActor static func bookplate(_ id: String) -> CGImage? {
        guard !id.isEmpty, Glass.clear else { return nil }
        let key = Palette.printSeed(id) % 12
        if let image = prints[key] { return image }
        guard let pixels = aud_glass_bookplate(key) else { return nil }
        defer { aud_image_free(pixels) }
        let image = Self.image(pixels,256,312)
        prints[key] = image
        return image
    }

    static func portrait(_ seed: UInt32) -> CGImage? {
        guard let pixels = aud_glass_portrait(seed) else { return nil }
        defer { aud_image_free(pixels) }
        return Self.image(pixels,144,144)
    }

    func render(_ spec: AudGlassLens) -> CGImage? {
        guard let pixels = aud_glass_render(storage.raw, spec) else { return nil }
        defer { aud_image_free(pixels) }
        return Self.image(pixels, spec.width, spec.height)
    }
}

struct GlassPlane {
    let scene: GlassScene
    let frame: NSRect
    @MainActor func draw() { Glass.paint(scene.image, in: frame) }
}

@MainActor
protocol GlassSource: NSView {
    var glassPlane: GlassPlane? { get }
}

/// Each exposed surface retains just its most recent bitmap. A live resize can
/// supersede queued work. An outgoing scene never paints into a new account.
@MainActor
final class GlassLens {
    private struct Key: Equatable {
        let scene: UUID
        let rect: NSRect
        let extent: NSSize
        let role: Glass.Role
        let radius, inset, scale: CGFloat
        let dark: Bool
    }
    private var requested: Key?
    private var finished: Key?
    private var previous: CGImage?
    private var pending: Task<Void, Never>?
    deinit { pending?.cancel() }

    func clear() {
        pending?.cancel()
        pending = nil
        previous = nil
        requested = nil
        finished = nil
    }

    /// Convert both the view and the source to top-left screen coordinates.
    /// NSStackView, NSClipView and custom controls can have opposite axes.
    @discardableResult
    func draw(_ view: NSView, rect: NSRect? = nil, as role: Glass.Role, radius: CGFloat,
              inset: CGFloat = 0, source: GlassPlane? = nil) -> Bool {
        let frame = rect ?? view.bounds
        guard Glass.clear else {
            clear()
            guard Glass.enabled else { return false }
            let color: NSColor
            switch role {
            case .selection, .selectedItem, .category, .scopeLens: color = Palette.soft
            case .reading: color = Palette.color(0x143D45)
            case .previewLine: color = Palette.color(0x233852)
            case .primary, .playKey, .coverKey: color = Palette.primary
            case .inverse: color = Palette.nightInk
            case .control, .field, .browseTrack: color = Palette.rail
            case .album, .player, .rail, .miniature, .finderSheet, .catalogBar: color = Palette.paper
            case .thumb, .sheet, .sample, .login, .readout, .jacket, .transport, .keyLight, .hoveredItem, .sleeve, .pearl, .tray, .preset, .highlight, .albumLight, .roomLight, .crossing, .soundLight, .accessory, .settingsCard, .settingsRail: return false
            }
            let edge = inset + 0.5
            guard frame.width > 2*edge, frame.height > 2*edge else { return false }
            let path = NSBezierPath(roundedRect: frame.insetBy(dx: edge, dy: edge), xRadius: radius, yRadius: radius)
            color.setFill()
            path.fill()
            if role != .primary && role != .inverse {
                Palette.line.setStroke()
                path.stroke()
            }
            return true
        }
        var plane = source
        var owner = view
        while plane == nil {
            if let value = (owner as? GlassSource)?.glassPlane {
                plane = value
            } else if let parent = owner.superview {
                owner = parent
            } else { break }
        }
        // A control on an already frosted sheet tints the sheet itself.
        // Sampling the original page again would expose sharp cover fragments.
        if owner is GlassSheet && view !== owner &&
            ![Glass.Role.primary, .playKey, .preset, .settingsRail, .settingsCard, .category].contains(role) { return false }
        guard let plane, !plane.frame.isEmpty, frame.width > 2, frame.height > 2 else { return false }
        var local = owner.convert(frame, from: view)
        local.origin.x -= plane.frame.minX
        local.origin.y = owner.isFlipped ? local.minY - plane.frame.minY : plane.frame.maxY - local.maxY
        let area = frame.width * frame.height
        // The time readout moves with the cursor. Render its background at
        // screen-point resolution, keeping all overlaid text at native DPI.
        let pixelScale: CGFloat = role == .readout ? 1 : min(view.window?.backingScaleFactor ?? 1, 2, sqrt(630_000 / area))
        guard pixelScale >= 0.25, frame.width * pixelScale <= 8192, frame.height * pixelScale <= 8192 else { return false }
        let key = Key(scene: plane.scene.id, rect: local, extent: plane.frame.size, role: role,
                      radius: radius, inset: inset, scale: pixelScale, dark: Glass.dark(view))
        if requested != key {
            pending?.cancel()
            requested = key
            let spec = AudGlassLens(width: UInt32((frame.width * pixelScale).rounded()),
                                    height: UInt32((frame.height * pixelScale).rounded()),
                                    scale: Float(pixelScale), left: Float(local.minX), top: Float(local.minY),
                                    scene_width: Float(plane.frame.width), scene_height: Float(plane.frame.height),
                                    radius: Float(radius), inset: Float(inset), role: role.rawValue,
                                    dark: key.dark ? 1 : 0)
            if spec.width * spec.height < 39_000 {
                previous = plane.scene.render(spec)
                finished = key
            } else {
                if finished?.scene != key.scene || finished?.dark != key.dark || finished?.role != key.role {
                    // A first frame in the new colour scheme is cheaper than
                    // flashing a solid card until the full resolution is ready.
                    let draft = min(pixelScale, max(0.25, sqrt(28_000 / area)))
                    if area * draft * draft < 65_000 {
                        var initial = spec
                        initial.scale = Float(draft)
                        initial.width = UInt32((frame.width * draft).rounded())
                        initial.height = UInt32((frame.height * draft).rounded())
                        previous = plane.scene.render(initial)
                        finished = key
                    }
                }
                pending = Task { [weak self, weak view] in
                    // Wait for geometry to settle before rasterizing a large panel.
                    try? await Task.sleep(nanoseconds: 24_000_000)
                    guard !Task.isCancelled else { return }
                    let image = await Task.detached(priority: .userInitiated) { plane.scene.render(spec) }.value
                    guard let self, !Task.isCancelled, self.requested == key else { return }
                    if let image {
                        self.previous = image
                        self.finished = key
                        view?.needsDisplay = true
                    }
                    self.pending = nil
                }
            }
        }
        guard let previous, finished?.scene == key.scene, finished?.dark == key.dark, finished?.role == key.role else {
            return false
        }
        Glass.paint(previous, in: frame)
        return true
    }
}

/// A spring has a finite lifetime. Moving the mouse changes only the local
/// reflection and transform, never the expensive blur or the layout.
@MainActor
final class GlassFeedback {
    private var position = NSPoint.zero
    private var target = NSPoint.zero
    private var intensity: CGFloat = 0
    private var destination: CGFloat = 0
    private var velocity: CGFloat = 0
    private var compression: CGFloat = 0
    private var pressure: CGFloat = 0
    private var speed: CGFloat = 0
    private var animation: Timer?
    private var lastTick = 0.0
    private var patch: CGImage?
    private var patchKey: [Float] = []
    private var patchSource: UUID?

    func track(_ view: NSView, event: NSEvent?, down: Bool = false) {
        guard Glass.moves, view.window != nil else { stop(); return }
        if let event {
            target = view.convert(event.locationInWindow, from: nil)
            if intensity < 0.02 { position = target }
        }
        destination = event == nil ? 0 : 1
        // A release can arrive before the first display tick. Keep a small
        // initial velocity so that even the shortest click gets a response.
        if down && pressure == 0 { speed = max(12,speed) }
        pressure = down ? 1 : 0
        guard animation == nil else { return }
        lastTick = CACurrentMediaTime()
        let timer = Timer(timeInterval: 1.0 / 60, repeats: true) { [weak self, weak view] timer in
            MainActor.assumeIsolated {
                guard let self, let view, view.window?.isVisible == true, !view.isHiddenOrHasHiddenAncestor,
                      Glass.moves else {
                    self?.stop()
                    timer.invalidate()
                    return
                }
                self.step()
                view.needsDisplay = true
            }
        }
        RunLoop.main.add(timer, forMode: .common)
        animation = timer
    }

    private func step() {
        let now = CACurrentMediaTime()
        let dt = max(0,now-lastTick)
        lastTick = now
        func spring(_ x: inout CGFloat, _ v: inout CGFloat, to end: CGFloat, curve: UInt32) {
            let next = aud_glass_step(AudGlassSpring(value: Double(x),velocity: Double(v)),Double(end),dt,curve)
            x = CGFloat(next.value)
            v = CGFloat(next.velocity)
        }
        spring(&intensity, &velocity, to: destination, curve: AUD_SPRING_LIGHT)
        spring(&compression, &speed, to: pressure, curve: pressure > 0 ? AUD_SPRING_PRESS : AUD_SPRING_CONTROL)
        let reach = CGFloat(1-exp(-33*dt))
        position.x += (target.x - position.x) * reach
        position.y += (target.y - position.y) * reach
        if intensity == destination && velocity == 0 && compression == pressure && speed == 0 &&
            hypot(position.x-target.x, position.y-target.y) < 0.15 {
            animation?.invalidate()
            animation = nil
            intensity = destination
            compression = pressure
            velocity = 0
            speed = 0
            position = target
        }
    }

    func stop() {
        patch = nil
        patchKey.removeAll()
        patchSource = nil
        animation?.invalidate()
        animation = nil
        intensity = 0
        compression = 0
        pressure = 0
        velocity = 0
        speed = 0
    }

    func releaseLight(_ view: NSView) {
        guard Glass.clear, Glass.moves, view.window?.isVisible == true, !view.isHiddenOrHasHiddenAncestor else { return }
        position = NSPoint(x:view.bounds.midX,y:view.bounds.midY)
        target = position
        intensity = 0.86
        speed = 9
        track(view,event:nil)
    }

    func transform(in rect: NSRect, direction: CGFloat = 0) {
        guard Glass.moves, rect.width > 0, rect.height > 0,
              let g = NSGraphicsContext.current?.cgContext else { return }
        let emphasis = (intensity * 0.85 - compression * 2.5)
        g.translateBy(x: rect.midX + direction*2.4*compression, y: rect.midY)
        g.scaleBy(x: 1 + emphasis / max(46, rect.width), y: 1 + emphasis / max(48, rect.height))
        g.translateBy(x: -rect.midX, y: -rect.midY)
    }

    // Paint inside the cover's existing clip. The local surface changes
    // radius as it opens instead of cross-fading two displaced pictures.
    func refract(_ view: NSView, art: NSRect, source: NSRect, scene: GlassScene, sample: Bool = false) {
        guard Glass.clear, Glass.moves, intensity > 0.012, !source.isEmpty, art.width>28 else {
            patch = nil
            return
        }
        let size = sample ? min(64,art.height - 4) : min(168,max(42,(art.width*0.90).rounded()))
        guard size > 10 else { return }
        var center = position
        if sample {
            center.x = min(art.maxX-size/2,max(art.minX+size/2,position.x))
            center.y = art.midY
        }
        let density = min(view.window?.backingScaleFactor ?? 1,2,210/size)
        let px = UInt32((size*density).rounded())
        let frame = NSRect(x:(center.x-size/2).rounded(),y:(center.y-size/2).rounded(),width:size,height:size)
        let x = Float(frame.minX-source.minX)
        let y = Float(view.isFlipped ? frame.minY-source.minY:source.maxY-frame.maxY)
        let radius = Float(max(1,(size*0.5*min(1,intensity)).rounded()))
        let inset = sample ? max(3,Float(size/2)-radius + Float(compression)*3) : 0
        // A cover highlight is a clear reflection. Moving the pointer does
        // not require a new texture or a second copy of the cover.
        let key: [Float] = sample
            ? [x,y,Float(source.width),Float(source.height),Float(px),radius,inset]
            : [Float(px),radius,Float(size)]
        if patch == nil || key != patchKey || patchSource != scene.id {
            let spec = AudGlassLens(width:px,height:px,scale:Float(CGFloat(px)/size),
                left:x,top:y,scene_width:Float(source.width),scene_height:Float(source.height),radius:radius,
                inset:inset,role:sample ? Glass.Role.sample.rawValue:Glass.Role.highlight.rawValue,
                dark:sample && Glass.dark(view) ? 1:0)
            patch = scene.render(spec)
            patchKey = key
            patchSource = scene.id
        }
        if let patch { Glass.paint(patch,in:frame,fraction:sample ? min(1,intensity*2.0) : 1) }
    }

    func shine(_ path: NSBezierPath, radius: CGFloat, dark: Bool) {
        guard intensity > 0.001, Glass.clear, Glass.moves,
              let g = NSGraphicsContext.current?.cgContext else { return }
        let reach = min(185, max(40, path.bounds.width * 0.61))
        let alpha: CGFloat = (dark ? 0.12 : 0.32) * min(1, intensity)
        g.saveGState()
        path.addClip()
        func glint(_ point: CGPoint, amount: CGFloat, extent: CGFloat) {
            let values: [CGFloat] = [1,1,1,amount,1,1,1,0]
            if let glow = CGGradient(colorSpace: CGColorSpaceCreateDeviceRGB(), colorComponents: values,
                                     locations: [0,1], count: 2) {
                g.drawRadialGradient(glow, startCenter: point, startRadius: 0, endCenter: point,
                                     endRadius: extent, options: [])
            }
        }
        glint(position, amount: alpha, extent: reach)
        g.beginPath()
        g.addPath(CGPath(roundedRect: path.bounds, cornerWidth: radius, cornerHeight: radius, transform: nil))
        g.setLineWidth(3)
        g.replacePathWithStrokedPath()
        g.clip()
        glint(position, amount: min(1, intensity) * 0.93, extent: min(reach,1.45*path.bounds.height))
        g.restoreGState()
    }
}

/// A sheet freezes just the app content beneath it at presentation. Never
/// sample the display, another window, the login form or the sheet itself.
final class GlassSheet: NSView, GlassSource {
    private let lens = GlassLens()
    private var backdrop: GlassScene?
    private weak var parentView: NSView?
    private weak var opener: DeskButton?
    private var login = false
    private var floating = false
    private var capture: Task<Void, Never>?
    private var tracking: NSTrackingArea?
    private let feedback = GlassFeedback()

    var glassPlane: GlassPlane? {
        guard Glass.clear else { return nil }
        if login, let scene = Glass.scene(2) {
            return GlassPlane(scene: scene, frame: bounds)
        }
        guard let parentView, let host = parentView.window, let window, let backdrop else {
            return Glass.wallpaper(self)
        }
        let rect = host.convertToScreen(parentView.convert(parentView.bounds, to: nil))
        let frame = convert(window.convertFromScreen(rect), from: nil)
        return GlassPlane(scene: backdrop, frame: frame)
    }

    func open(over parent: NSWindow) {
        reset()
        guard let root = parent.contentView else { return }
        parentView = root
        func hasLogin(_ view: NSView) -> Bool {
            if view.isHidden { return false }
            return (view as? LibraryBackground)?.login == true || view is NSSecureTextField ||
                view.subviews.contains(where: hasLogin)
        }
        login = hasLogin(root)
        guard Glass.clear, !login else { return }
        let rect = root.bounds
        let resolution = parent.backingScaleFactor
        guard !rect.isEmpty, rect.width * rect.height * resolution * resolution < 16_777_216,
              let rep = root.bitmapImageRepForCachingDisplay(in: rect) else { return }
        root.cacheDisplay(in: rect, to: rep)
        guard let snapshot = rep.cgImage else { return }
        capture = Task { @MainActor [weak self] in
            let scene = await GlassScene.frosted(snapshot)
            guard !Task.isCancelled, Glass.clear else { return }
            self?.backdrop = scene
            self?.needsDisplay = true
            guard let self else { return }
            // Components under this sheet sample only the blurred level.
            // Redraw once after capture, never on every playback update.
            var pending = self.subviews
            while let view = pending.popLast() {
                if view is GlassChoiceGrid || view is SettingsSurface { view.needsDisplay = true }
                pending.append(contentsOf: view.subviews)
            }
        }
    }
    func reset() {
        layer?.removeAnimation(forKey: "audnext.unfold")
        feedback.stop()
        capture?.cancel()
        capture = nil
        parentView = nil
        backdrop = nil
        lens.clear()
        needsDisplay = true
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if let window { window.acceptsMouseMovedEvents = true }
        else {
            opener?.finishPopover()
            opener = nil
            reset()
        }
    }

    static func show(_ popup: NSPopover, body: NSView, from button: NSButton) {
        guard let window = button.window, !button.isHiddenOrHasHiddenAncestor else { return }
        let controller = NSViewController()
        // A dark listening room may be hosted by a light library window.
        popup.appearance = button.effectiveAppearance
        let height = max(190,(window.screen?.visibleFrame.height ?? 800) - 88)
        let surface: NSView
        if body.frame.height > height {
            let scroll = NSScrollView(frame: NSRect(x:0,y:0,width:body.frame.width,height:height))
            scroll.drawsBackground = false
            scroll.hasVerticalScroller = true
            scroll.autohidesScrollers = true
            scroll.documentView = body
            scroll.contentView.scroll(to:NSPoint(x:0,y:body.isFlipped ? 0:body.frame.height-scroll.contentSize.height))
            surface = scroll
        } else { surface = body }
        if Glass.clear {
            let sheet = GlassSheet(frame: NSRect(origin:.zero,size:surface.frame.size))
            sheet.floating = true
            sheet.appearance = button.effectiveAppearance
            sheet.addSubview(surface)
            surface.frame = sheet.bounds
            surface.autoresizingMask = [.width,.height]
            sheet.open(over:window)
            sheet.opener = button as? DeskButton
            controller.view = sheet
        } else { controller.view = surface }
        let anchor = window.convertToScreen(button.convert(button.bounds,to:nil))
        popup.animates = false
        popup.behavior = .transient
        popup.contentViewController = controller
        popup.contentSize = surface.frame.size
        popup.show(relativeTo:button.bounds,of:button,preferredEdge:.minY)
        guard Glass.moves, let child = controller.view.window else { return }
        let rect = controller.view.convert(child.convertFromScreen(anchor),from:nil)
        unfold(controller.view, from:NSPoint(x:rect.midX,y:rect.midY))
    }

    // Use the placement chosen by NSPopover, including when the OS flips
    // the arrow at a display edge. Only the presentation layer moves.
    private static func unfold(_ view: NSView, from point: NSPoint) {
        view.wantsLayer = true
        guard let layer = view.layer, !layer.bounds.isEmpty else { return }
        let w = layer.bounds.width, h = layer.bounds.height
        let dx = min(w,max(0,point.x)) - layer.anchorPoint.x*w
        let dy = min(h,max(0,point.y)) - layer.anchorPoint.y*h
        let duration = 0.28
        let movement = CAKeyframeAnimation(keyPath:"transform")
        movement.values = (0...18).map { frame -> NSValue in
            let state = aud_glass_step(AudGlassSpring(value:0,velocity:0),1,duration*Double(frame)/18,AUD_SPRING_CONTROL)
            let delta = frame == 18 ? 0:CGFloat(1-state.value)
            var transform = CATransform3DMakeScale(1-0.075*delta,1-0.105*delta,1)
            transform.m41 = dx*0.075*delta
            transform.m42 = dy*0.105*delta
            return NSValue(caTransform3D:transform)
        }
        movement.duration = duration
        let fade = CABasicAnimation(keyPath:"opacity")
        fade.fromValue = 0.60
        fade.toValue = 1
        fade.duration = 0.11
        let arrival = CAAnimationGroup()
        arrival.animations = [movement,fade]
        arrival.duration = duration
        layer.add(arrival,forKey:"audnext.unfold")
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: .zero, options: [.activeInKeyWindow,.inVisibleRect,.mouseMoved,.mouseEnteredAndExited],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }
    override func mouseMoved(with event: NSEvent) { feedback.track(self, event: event) }
    override func mouseExited(with event: NSEvent) { feedback.track(self, event: nil) }

    override func draw(_ dirtyRect: NSRect) {
        Palette.paper.setFill()
        bounds.fill()
        if !Glass.clear { resetIfNeeded(); return }
        if lens.draw(self, as: floating ? .tray:.sheet, radius: 21) {
            feedback.shine(NSBezierPath(roundedRect: bounds, xRadius: 21, yRadius: 21), radius: 21, dark: Glass.dark(self))
        }
    }

    private func resetIfNeeded() {
        if backdrop != nil || capture != nil { reset() }
    }
}

/// Interruptible scalar spring for a sliding selection or a held thumb.
/// A timer is installed only between input and settling.
@MainActor
final class GlassSpring {
    private(set) var velocity: CGFloat = 0
    private var curve: UInt32 = AUD_SPRING_CONTROL
    private var tick: Timer?
    private var lastTick = 0.0
    private var destination: CGFloat = 0
    private(set) var value: CGFloat = 0
    var settled: (() -> Void)?
    // Changing the origin of a moving layer must preserve its velocity.
    func rebase(by delta: CGFloat) {
        value += delta
        destination += delta
    }
    func set(_ target: CGFloat, in view: NSView, animate: Bool = true, curve: UInt32 = AUD_SPRING_CONTROL) {
        destination = target
        self.curve = curve
        if !animate || !Glass.moves || view.window == nil {
            finish()
            return
        }
        guard tick == nil, value != target else { return }
        lastTick = CACurrentMediaTime()
        let timer = Timer(timeInterval: 1.0/60, repeats: true) { [weak self, weak view] timer in
            MainActor.assumeIsolated {
                guard let self, let view else { timer.invalidate(); return }
                let now = CACurrentMediaTime()
                let state = AudGlassSpring(value: Double(self.value),velocity: Double(self.velocity))
                let next = aud_glass_step(state,Double(self.destination),now-self.lastTick,self.curve)
                self.lastTick = now
                self.value = CGFloat(next.value)
                self.velocity = CGFloat(next.velocity)
                if !Glass.moves || view.isHiddenOrHasHiddenAncestor || view.window == nil ||
                    (self.velocity == 0 && self.value == self.destination) {
                    self.finish()
                }
                view.needsDisplay = true
            }
        }
        tick = timer
        RunLoop.main.add(timer, forMode: .common)
    }

    private func finish() {
        tick?.invalidate()
        tick = nil
        value = destination
        velocity = 0
        settled?()
    }
}

/// A single highlight moves behind a group of real buttons. Measure in the
/// actual stack so AppKit can flip rows, scroll and resize without drift.
final class GlassChoiceGrid: NSStackView {
    private let plate = GlassLens()
    override func viewDidHide() {
        super.viewDidHide()
        plate.clear()
        underlay.clear()
    }
    private weak var origin: DeskButton?
    private weak var target: DeskButton?
    private var interrupted: NSRect?
    private var presented: NSRect?
    private let fraction = GlassSpring()
    var radius: CGFloat = 16
    var well = false
    var rail = false
    private let underlay = GlassLens()

    func step(from button: DeskButton, key: UInt16) -> Bool {
        let rows = arrangedSubviews.compactMap { $0 as? NSStackView }
        let choices = rows.map { $0.arrangedSubviews.compactMap { $0 as? DeskButton } }
        guard let row = choices.firstIndex(where: { $0.contains(button) }),
              let column = choices[row].firstIndex(of:button) else { return false }
        var x = column, y = row
        switch key {
        case 123: x -= 1
        case 124: x += 1
        case 125: y += 1
        case 126: y -= 1
        case 115: x = 0; y = 0
        case 119: y = choices.count-1; x = choices[y].count-1
        default: return false
        }
        guard choices.indices.contains(y), choices[y].indices.contains(x) else { return true }
        let next = choices[y][x]
        guard next !== button, next.isEnabled else { return true }
        window?.makeFirstResponder(next)
        next.scrollToVisible(next.bounds)
        _ = next.sendAction(next.action,to:next.target)
        return true
    }

    func select(_ button: DeskButton?, from previous: DeskButton? = nil, animate: Bool = true) {
        guard target !== button || previous != nil || !animate else { return }
        interrupted = animate && previous == nil && fraction.value != 1 ? presented : nil
        origin = previous ?? target
        target = button
        let move = animate && origin != nil && origin !== button && button != nil
        fraction.set(move ? 0 : 1, in: self, animate: false)
        if move { fraction.set(1, in: self) }
        else { presented = nil }
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        if rail && Glass.clear {
            underlay.draw(self, as: .settingsRail, radius: 24, inset: 3)
        }
        if well {
            let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 19, yRadius: 19)
            if Glass.clear {
                let dark = Glass.dark(self)
                let shadow = Palette.nightInk.withAlphaComponent(dark ? 0.38 : 0.10)
                let light = NSColor.white.withAlphaComponent(dark ? 0.055 : 0.42)
                NSGradient(starting: shadow, ending: light)?.draw(in: path, angle: isFlipped ? 90 : -90)
                NSColor.white.withAlphaComponent(dark ? 0.18 : 0.81).setStroke()
            } else {
                Palette.paper.setFill()
                path.fill()
                Palette.line.setStroke()
            }
            path.stroke()
        }
        guard Glass.enabled, let target, !target.bounds.isEmpty else { return }
        var rect = convert(target.bounds, from: target)
        if let origin, Glass.moves, fraction.value != 1, !origin.bounds.isEmpty {
            let start = interrupted ?? convert(origin.bounds, from: origin)
            let dx = rect.minX-start.minX, dy = rect.minY-start.minY
            let t = fraction.value
            rect.origin.x -= dx*(1-t)
            rect.origin.y -= dy*(1-t)
            rect.size.width += (start.width-rect.width)*(1-t)
            rect.size.height += (start.height-rect.height)*(1-t)
            presented = rect
            rect = rect.insetBy(dx: -min(5,abs(dx*fraction.velocity)*0.004),
                                dy: -min(3,abs(dy*fraction.velocity)*0.004))
        } else { presented = rect }
        if Glass.clear, plate.draw(self,rect:rect,as:rail ? .category:.preset,radius:radius) { return }
        let path = NSBezierPath(roundedRect: rect.insetBy(dx: 0.6, dy: 0.6), xRadius: radius, yRadius: radius)
        Palette.soft.setFill()
        path.fill()
        if Glass.clear {
            let wash = Palette.mint.withAlphaComponent(Glass.dark(self) ? 0.10 : 0.34)
            NSGradient(starting: wash, ending: wash.withAlphaComponent(0))?.draw(in: path, angle: 90)
        }
        Palette.accent.withAlphaComponent(Glass.dark(self) ? 0.6 : 0.47).setStroke()
        path.stroke()
    }
}
