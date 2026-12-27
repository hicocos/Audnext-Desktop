import AppKit

/// The AppKit switch remains the responder and accessibility element. Its
/// opaque track fits inside the larger optical track. The overlay accepts no
/// events, so dragging, keyboard toggles and VoiceOver use the same action.
final class GlassSwitch: NSSwitch {
    private let face = SwitchFace(frame: .zero)
    private var tracking: NSTrackingArea?
    // AppKit can place its private knob above subviews of NSSwitch.
    // A sibling covers the entire native drawing, including that knob.
    var surface: NSView {
        if let holder = superview as? SwitchHolder { return holder }
        return SwitchHolder(control: self,face: face)
    }
    override var state: NSControl.StateValue {
        didSet { if oldValue != state { face.update(self) } }
    }
    override var isEnabled: Bool {
        didSet { face.update(self,animate: false) }
    }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        face.update(self,animate: false)
    }
    override func viewDidHide() {
        super.viewDidHide()
        face.reset()
    }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: .zero, options: [.activeInKeyWindow,.inVisibleRect,.mouseEnteredAndExited],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }
    override func mouseEntered(with event: NSEvent) {
        super.mouseEntered(with: event)
        if Glass.clear && isEnabled { face.hover.set(1, in: face, curve: AUD_SPRING_LIGHT) }
    }
    override func mouseExited(with event: NSEvent) {
        super.mouseExited(with: event)
        face.hover.set(0, in: face, curve: AUD_SPRING_LIGHT)
    }
    override func mouseDown(with event: NSEvent) {
        guard Glass.clear, isEnabled else { super.mouseDown(with: event); return }
        face.begin(self, event: event)
        defer { face.end(self) }
        super.mouseDown(with: event)
    }
    override func drawFocusRingMask() {
        guard Glass.clear else { super.drawFocusRingMask(); return }
        let ring = convert(face.bounds,from: face).insetBy(dx: 1, dy: 2)
        NSBezierPath(roundedRect: ring,xRadius: 14,yRadius: 14).fill()
    }
}

private final class SwitchHolder: NSView {
    let control: GlassSwitch
    let face: SwitchFace

    init(control: GlassSwitch, face: SwitchFace) {
        self.control = control
        self.face = face
        super.init(frame: .zero)
        face.control = control
        face.setAccessibilityElement(false)
        addSubview(control)
        addSubview(face, positioned: .above, relativeTo: control)
    }
    required init?(coder: NSCoder) { return nil }
    override var intrinsicContentSize: NSSize {
        Glass.clear ? NSSize(width: 52,height: 32) : control.intrinsicContentSize
    }
    override func layout() {
        super.layout()
        control.frame = bounds
        face.frame = NSRect(x: bounds.midX-26,y: bounds.midY-16,width: 52,height: 32)
        face.needsDisplay = true
    }
}

private final class SwitchFace: NSView {
    weak var control: NSSwitch?
    private let position = GlassSpring()
    private let pressure = GlassSpring()
    let hover = GlassSpring()
    private var follow: Timer?
    private var previous: CGImage?
    private var last: [Float] = []
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    func update(_ control: NSSwitch, animate: Bool = true) {
        let moving = animate && Glass.clear && window?.isVisible == true && !isHiddenOrHasHiddenAncestor
        position.set(control.state == .on ? 1:0, in: self, animate: moving)
        needsDisplay = true
    }
    func reset() {
        follow?.invalidate()
        follow = nil
        hover.set(0, in: self, animate: false)
        pressure.set(0, in: self, animate: false)
        previous = nil
        last = []
    }
    func begin(_ control: NSSwitch, event: NSEvent) {
        let start = event.locationInWindow.x
        let from: CGFloat = control.state == .on ? 1 : 0
        pressure.set(1, in: self, curve: AUD_SPRING_PRESS)
        needsDisplay = true
        var dragged = false
        let timer = Timer(timeInterval: 1.0/60,repeats: true) { [weak self, weak control] timer in
            MainActor.assumeIsolated {
                guard let self, let control, let window = control.window, Glass.clear else {
                    timer.invalidate()
                    return
                }
                let dx = window.mouseLocationOutsideOfEventStream.x - start
                if abs(dx) > 2 { dragged = true }
                if dragged {
                    let axis: CGFloat = control.userInterfaceLayoutDirection == .rightToLeft ? -1 : 1
                    let value = min(1,max(0,from + axis*dx/21.5))
                    if self.position.value != value {
                        self.position.set(value, in: self, animate: false)
                        self.needsDisplay = true
                    }
                }
            }
        }
        follow = timer
        RunLoop.main.add(timer, forMode: .common)
    }
    func end(_ control: NSSwitch) {
        follow?.invalidate()
        follow = nil
        pressure.set(0, in: self)
        update(control)
    }
    override func draw(_ dirtyRect: NSRect) {
        guard Glass.clear, let control, control.isEnabled else { return }
        let phase = Float(position.value), press = Float(pressure.value), hot = Float(hover.value)
        let dark = Glass.dark(self)
        let key: [Float] = [phase,press,hot,dark ? 1 : 0]
        if previous == nil || last != key {
            previous = GlassScene.toggle(phase,press,hot,dark)
            last = key
        }
        guard let previous else { return }
        NSGraphicsContext.saveGraphicsState()
        defer { NSGraphicsContext.restoreGraphicsState() }
        if userInterfaceLayoutDirection == .rightToLeft {
            NSGraphicsContext.current?.cgContext.translateBy(x: bounds.width, y: 0)
            NSGraphicsContext.current?.cgContext.scaleBy(x: -1, y: 1)
        }
        Glass.paint(previous,in: bounds)
    }
}
