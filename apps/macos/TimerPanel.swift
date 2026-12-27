import AppKit

/// The time is a local projection of the reader's remaining seconds. Only
/// the player's monotonic clock is allowed to pause or extend playback.
@MainActor
final class TimerPlate: NSView, SettingsSurface {
    private let lens = GlassLens()
    private let headline = NSTextField(labelWithString: "")
    private let detail = NSTextField(labelWithString: "")
    private var face: CGImage?
    private var wallMinute = -2
    override var isFlipped: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        headline.font = .monospacedDigitSystemFont(ofSize: 20, weight: .semibold)
        headline.textColor = Palette.ink
        detail.font = .systemFont(ofSize: 12.5)
        detail.textColor = Palette.secondary
        for field in [headline, detail] {
            field.lineBreakMode = .byTruncatingTail
            addSubview(field)
        }
    }
    required init?(coder: NSCoder) { return nil }
    override var intrinsicContentSize: NSSize { NSSize(width: 290, height: 74) }
    override func layout() {
        super.layout()
        headline.frame = NSRect(x: 76,y: 11,width: bounds.width-88,height: 28)
        detail.frame = NSRect(x: 76,y: 42,width: bounds.width-88,height: 21)
    }

    func display(_ timer: AudSleep, track: Bool) {
        let unit = track ? "集" : "章"
        let value = sleepLabel(timer,track: track)
        var minute = -1
        var main = value
        var hint: String
        switch timer.mode {
        case 1:
            let target = Date().addingTimeInterval(TimeInterval(timer.seconds))
            let local = Calendar.current.dateComponents([.hour, .minute], from: target)
            let h = local.hour ?? 0, m = local.minute ?? 0
            minute = h*60 + m
            let clock = String(format: "%02d:%02d", h, m)
            main = "剩余 " + value
            hint = timer.finish_chapter == 1 ? "\(clock) 后播完本\(unit)再停" : "预计 \(clock) 暂停"
        case 2:
            hint = timer.end_ms < 0 ? "按队列顺序播放后暂停" : "在全书 \(timestamp(timer.end_ms)) 暂停"
        case 3:
            hint = "已暂停播放"
        default:
            main = "未开启定时"
            hint = "选择下方的时间或章数"
        }
        if headline.stringValue != main { headline.stringValue = main }
        if detail.stringValue != hint { detail.stringValue = hint; detail.toolTip = hint }
        if wallMinute != minute {
            wallMinute = minute
            face = GlassScene.alarm(Int32(minute))
            needsDisplay = true
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        if !Glass.clear || !lens.draw(self, as: .settingsCard, radius: 18, inset: 1) {
            Palette.rail.setFill()
            NSBezierPath(roundedRect: bounds,xRadius: 16,yRadius: 16).fill()
        }
        if Glass.clear, let face {
            Glass.paint(face,in:NSRect(x:12,y:11,width:52,height:52))
        } else if let icon = Artwork.icon("timer",32) {
            Artwork.draw(icon,rect:NSRect(x:22,y:21,width:32,height:32),color:Palette.accent)
        }
    }
}
