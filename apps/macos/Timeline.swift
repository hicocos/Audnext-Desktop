import AppKit

/// Keep the system slider's keyboard and accessibility actions. Preview
/// pointer movement in the clock, commit a drag only once on release.
@MainActor
final class Timeline: NSSlider {
    private var tracking: NSTrackingArea?
    private(set) var dragging = false
    private(set) var hover: Double?
    var preview: (Int64?) -> Void = { _ in }
    var onSeek: (Int64) -> Void = { _ in }
    var mediaKey = ""
    var emphasized: Bool { dragging || hover != nil || window?.firstResponder === self }

    override init(frame: NSRect) {
        super.init(frame: frame)
        cell = TrackCell()
        isContinuous = true
        minValue = 0
        maxValue = 1
        target = self
        action = #selector(changed)
        setAccessibilityLabel("收听位置")
        setContentHuggingPriority(.init(10), for: .horizontal)
    }
    required init?(coder: NSCoder) { return nil }
    override var intrinsicContentSize: NSSize { NSSize(width: 100, height: 22) }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect: .zero, options: [.inVisibleRect, .activeInKeyWindow, .mouseEnteredAndExited, .mouseMoved],
                                  owner: self, userInfo: nil)
        addTrackingArea(area)
        tracking = area
    }
    override func mouseEntered(with event: NSEvent) { mouseMoved(with: event) }
    override func mouseMoved(with event: NSEvent) {
        guard isEnabled, !dragging, maxValue > minValue else { return }
        let x = convert(event.locationInWindow, from: nil).x
        let padding = CGFloat(knobThickness) / 2
        let fraction = min(1, max(0, (x-padding) / max(1, bounds.width-2*padding)))
        hover = minValue + Double(fraction) * (maxValue-minValue)
        preview(hover.map { Int64($0) })
        needsDisplay = true
    }
    override func mouseExited(with event: NSEvent) { clearPreview() }
    func clearPreview() {
        hover = nil
        if !dragging { preview(nil) }
        needsDisplay = true
    }
    override func mouseDown(with event: NSEvent) {
        guard isEnabled else { return }
        let key = mediaKey
        dragging = true
        super.mouseDown(with: event)
        dragging = false
        let destination = Int64(doubleValue)
        clearPreview()
        if isEnabled && mediaKey == key { onSeek(destination) }
    }
    @objc private func changed() {
        if dragging { preview(Int64(doubleValue)) }
        else { onSeek(Int64(doubleValue)) }
    }
    func update(value: Int64, duration: Int64, key: String) {
        if mediaKey != key {
            mediaKey = key
            if hover != nil { clearPreview() }
        }
        guard !dragging else { return }
        let limit = Double(max(1, duration))
        if maxValue != limit { maxValue = limit }
        if doubleValue != Double(value) { doubleValue = Double(value) }
    }
}

/// Use the same track geometry and keyboard behavior in audio tool popovers.
final class MixerSlider: NSSlider {
    override init(frame: NSRect) {
        super.init(frame: frame)
        cell = TrackCell()
    }
    required init?(coder: NSCoder) { return nil }
    override var intrinsicContentSize: NSSize { NSSize(width: 100, height: 23) }
}

private final class TrackCell: NSSliderCell {
    override func drawBar(inside rect: NSRect, flipped: Bool) {
        guard let slider = controlView as? NSSlider else { return }
        let inset = CGFloat(knobThickness) / 2
        let height: CGFloat = (slider as? Timeline)?.emphasized != false ? 5 : 3
        let track = NSRect(x: inset, y: slider.bounds.midY-height/2,
                           width: max(1, slider.bounds.width-2*inset), height: height)
        let path = NSBezierPath(roundedRect: track, xRadius: height/2, yRadius: height/2)
        Palette.line.setFill()
        path.fill()
        NSGraphicsContext.saveGraphicsState()
        path.addClip()
        var fill = track
        if let hover = (slider as? Timeline)?.hover {
            fill.size.width *= CGFloat((hover-minValue) / max(1,maxValue-minValue))
            Palette.accent.withAlphaComponent(0.24).setFill()
            fill.fill()
        }
        fill.size.width = max(0, knobRect(flipped: flipped).midX-track.minX)
        Palette.accent.withAlphaComponent(isEnabled ? 1 : 0.4).setFill()
        fill.fill()
        NSGraphicsContext.restoreGraphicsState()
    }
    override func drawKnob(_ rect: NSRect) {
        guard let slider = controlView as? NSSlider else { return }
        let radius: CGFloat = (slider as? Timeline)?.emphasized != false ? 6.5 : 4.5
        let dot = NSRect(x: rect.midX-radius, y: slider.bounds.midY-radius, width: 2*radius, height: 2*radius)
        Palette.accent.withAlphaComponent(isEnabled ? 1 : 0.4).setFill()
        NSBezierPath(ovalIn: dot).fill()
    }
}
