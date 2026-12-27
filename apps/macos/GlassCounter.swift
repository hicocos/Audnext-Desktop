import AppKit

/// Only the changed digits travel. Decimal point and unit stay put, even
/// through a carry. VoiceOver always receives one complete current value.
final class GlassCounter: NSView {
    enum Unit { case rate, percent }
    private let unit: Unit
    private let phase = GlassSpring()
    private var previous: [Character] = []
    private var current: [Character] = []
    private var direction: CGFloat = 0
    private var value: UInt32?
    private var lastChange = 0.0

    init(_ unit: Unit) {
        self.unit = unit
        super.init(frame: .zero)
        setAccessibilityElement(true)
        setAccessibilityRole(.staticText)
        setAccessibilityLabel(unit == .rate ? "播放倍速" : "应用音量")
    }
    required init?(coder: NSCoder) { return nil }
    override var isFlipped: Bool { true }
    override var intrinsicContentSize: NSSize {
        unit == .rate ? NSSize(width: 165,height: 39) : NSSize(width: 86,height: 34)
    }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    func display(_ number: UInt32, animate: Bool = true) {
        guard value != number else { return }
        let text = unit == .rate ? String(format: "%u.%02u×",number/100,number%100) :
            String(format: "%3u%%",number)
        setAccessibilityValue(text.trimmingCharacters(in: .whitespaces))
        let now = CACurrentMediaTime()
        // During a continuous fast scrub, catch up to the finger instead
        // of queuing a series of unreadable intermediate values.
        let roll = animate && Glass.moves && window?.isVisible == true && !isHiddenOrHasHiddenAncestor &&
            value != nil && now - lastChange > 0.065
        previous = current
        current = Array(text)
        direction = number > (value ?? 0) ? 1 : -1
        lastChange = now
        value = number
        if roll { phase.set(0, in: self, animate: false) }
        phase.set(1, in: self, animate: roll, curve: AUD_SPRING_PRESS)
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        let font = NSFont.monospacedDigitSystemFont(ofSize: unit == .rate ? 26:21, weight: .semibold)
        let widths: [CGFloat] = unit == .rate ? [18,9,18,18,23] : [15,15,15,23]
        var x = (bounds.width - widths.reduce(0,+))/2
        let t = min(1,max(0,phase.value))
        let distance = direction * bounds.height * 0.72
        func ink(_ c: Character, _ width: CGFloat, _ offset: CGFloat, _ opacity: CGFloat) {
            guard c != " ", opacity > 0 else { return }
            let attrs: [NSAttributedString.Key:Any] = [.font:font,.foregroundColor:Palette.accent.withAlphaComponent(opacity)]
            let string = String(c) as NSString
            let size = string.size(withAttributes:attrs)
            string.draw(at: NSPoint(x:x+(width-size.width)/2, y:bounds.midY-size.height/2+offset),withAttributes:attrs)
        }
        guard current.count == widths.count else { return }
        for (index,c) in current.enumerated() {
            let width = widths[index]
            if t < 1, previous.indices.contains(index), previous[index] != c {
                ink(previous[index],width,-distance*t,1-t)
                ink(c,width,distance*(1-t),t)
            } else { ink(c,width,0,1) }
            x += width
        }
    }
}
