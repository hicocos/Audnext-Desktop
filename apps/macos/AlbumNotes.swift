import AppKit
import QuartzCore

/// Keep the native text view and its selection alive across tab changes.
/// The book is already plain text from the authenticated album response.
@MainActor
final class AlbumNotes: NSView {
    private let glass = GlassLens()
    private let scroll = NSScrollView()
    private let body = NSTextView(frame: .zero)
    override var isFlipped: Bool { true }

    override init(frame: NSRect) {
        super.init(frame: frame)
        isHidden = true
        scroll.prepareVerticalList()
        scroll.hasHorizontalScroller = false
        body.isEditable = false
        body.isSelectable = true
        body.drawsBackground = false
        body.isHorizontallyResizable = false
        body.isVerticallyResizable = true
        body.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude)
        body.autoresizingMask = [.width]
        body.textContainer?.widthTracksTextView = true
        body.textContainer?.lineFragmentPadding = 0
        body.setAccessibilityLabel("专辑简介")
        scroll.documentView = body
        addSubview(scroll)
    }
    required init?(coder: NSCoder) { return nil }

    func display(_ album: Album) {
        let text = NSMutableAttributedString(string:"")
        func append(_ value: String, font: NSFont, ink: NSColor, space: CGFloat, leading: CGFloat) {
            guard !value.isEmpty else { return }
            let paragraph = NSMutableParagraphStyle()
            paragraph.lineSpacing = leading
            paragraph.paragraphSpacing = space
            text.append(NSAttributedString(string: value,attributes:[
                .font:font,.foregroundColor:ink,.paragraphStyle:paragraph
            ]))
        }
        append(album.title+"\n",font:.systemFont(ofSize:min(30,ReadingStyle.text(24)),weight:.bold),
               ink:Palette.ink,space:10,leading:4)
        if !album.credits.isEmpty {
            append(album.credits+"\n",font:.systemFont(ofSize:ReadingStyle.text(14),weight:.medium),
                   ink:Palette.secondary,space:7,leading:4)
        }
        var info: [String] = []
        if !album.chapters.isEmpty { info.append("共 \(album.chapters.count) 章") }
        if album.duration > 0 { info.append("全长 "+timestamp(album.duration)) }
        if !info.isEmpty {
            append(info.joined(separator:"  ·  ")+"\n",font:.systemFont(ofSize:ReadingStyle.text(13),weight:.medium),
                   ink:Palette.accent,space:22,leading:3)
        }
        append(album.summary.isEmpty ? "暂无简介" : album.summary,
               font:.systemFont(ofSize:ReadingStyle.text(16)), ink:Palette.ink,space:10,leading:7)
        body.textStorage?.setAttributedString(text)
        needsLayout = true
    }

    override func layout() {
        super.layout()
        let pad: CGFloat = bounds.width < 440 ? 16:24
        guard bounds.width > 2*pad, bounds.height > 2*pad else { return }
        scroll.frame = bounds.insetBy(dx:pad,dy:pad)
        let size = scroll.contentSize
        body.minSize = NSSize(width:0,height:size.height)
        body.setFrameSize(NSSize(width:size.width,height:max(size.height,body.frame.height)))
        body.sizeToFit()
        needsDisplay = true
    }

    override func draw(_ dirtyRect: NSRect) {
        if !glass.draw(self,as:.album,radius:22) {
            Palette.rail.setFill()
            NSBezierPath(roundedRect:bounds,xRadius:17,yRadius:17).fill()
        }
    }

    override func viewDidHide() {
        super.viewDidHide()
        glass.clear()
    }
}

extension Glass {
    /// Animate only presentation. Text selection, keyboard focus and hit
    /// testing always belong to the incoming native content.
    static func reveal(_ view: NSView, from offset: CGFloat) {
        guard moves, view.window?.isVisible == true, !view.isHiddenOrHasHiddenAncestor else { return }
        view.wantsLayer = true
        guard let layer = view.layer else { return }
        let shift = CABasicAnimation(keyPath:"transform.translation.x")
        shift.fromValue = offset
        shift.toValue = 0
        shift.duration = 0.28
        shift.timingFunction = CAMediaTimingFunction(controlPoints:0.20,0.82,0.24,1)
        let fade = CABasicAnimation(keyPath:"opacity")
        fade.fromValue = 0.34
        fade.toValue = 1
        fade.duration = 0.19
        let group = CAAnimationGroup()
        group.duration = shift.duration
        group.animations = [shift,fade]
        layer.add(group,forKey:"audnext.unfold")
    }
}
