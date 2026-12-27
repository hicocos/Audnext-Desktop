import AppKit
import QuartzCore

/// Eight short, rounded strokes. Only the transport's regular status
/// snapshots drive them. The compositor interpolates between readings.
final class OutputBars: NSView {
    static let width: CGFloat = 27
    private let bars = (0..<8).map { _ in CALayer() }
    private var history: UInt64?
    private var night = false

    override init(frame: NSRect) {
        super.init(frame:frame)
        isHidden = true
        wantsLayer = true
        layer?.masksToBounds = true
        setAccessibilityElement(false)
        for (i, bar) in bars.enumerated() {
            bar.position = CGPoint(x:1.25 + CGFloat(i)*3.5,y:8.5)
            bar.bounds = CGRect(x:0,y:0,width:2.25,height:2.25)
            bar.cornerRadius = 1.125
            layer?.addSublayer(bar)
        }
    }
    required init?(coder: NSCoder) { return nil }
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
    override func viewDidHide() {
        super.viewDidHide()
        for bar in bars { bar.removeAllAnimations() }
        history = nil
    }

    func present(_ player: PlaybackController, state: Int32) {
        let shown = (1...3).contains(state) && Glass.moves && Glass.clear
        if isHidden == shown {
            isHidden = !shown
            superview?.needsLayout = true
        }
        guard shown else { return }
        let volume = player.volume
        let live = state == 2 && volume.muted == 0 && volume.percent > 0 && volume.disconnected == 0
        let value = live ? player.levels : 0
        let dark = Glass.dark(self)
        guard history != value || dark != night else { return }
        history = value
        night = dark
        let animate = live && window?.occlusionState.contains(.visible) == true && !isHiddenOrHasHiddenAncestor
        let colour = Palette.color(dark ? 0x86E6CC:0x067669)
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        defer { CATransaction.commit() }
        for (i, bar) in bars.enumerated() {
            let level = CGFloat((value >> (8*(7-i))) & 255) / 255
            let height = 2.25 + level * (14.5 - abs(CGFloat(i)-3.5)*1.55)
            let from = bar.presentation()?.bounds.height ?? bar.bounds.height
            bar.backgroundColor = colour.cgColor
            bar.bounds = CGRect(x:0,y:0,width:2.25,height:height)
            if animate && abs(height-from) > 0.15 {
                let bounce = CABasicAnimation(keyPath:"bounds.size.height")
                bounce.fromValue = from
                bounce.toValue = height
                bounce.duration = 0.17
                bounce.timingFunction = CAMediaTimingFunction(name:.easeOut)
                bar.add(bounce,forKey:"audnext.unfold")
            } else { bar.removeAnimation(forKey:"audnext.unfold") }
        }
    }
}
