import AppKit

/// Match against the unabridged source. NSString and AppKit both address
/// UTF-16 so an emoji or a composed initial cannot shift the highlight.
private func highlights(_ text: String, _ word: String) -> [NSRange] {
    guard !word.isEmpty else { return [] }
    let full = text as NSString
    var start = 0
    var ranges = [NSRange]()
    while start < full.length && ranges.count < 32 {
        let range = full.range(of:word, options:.caseInsensitive,
                               range:NSRange(location:start,length:full.length-start))
        guard range.location != NSNotFound, range.length > 0 else { break }
        ranges.append(range)
        start = NSMaxRange(range)
    }
    return ranges
}

/// The handle stays in the same card. Opening a long note is a local
/// disclosure, so selection and scroll state never round-trip to the service.
@MainActor
private final class NoteDisclosure: DeskButton {
    weak var text: NSTextField?
    private var open = false
    init(_ line: NSTextField) {
        text = line
        super.init(title:"展开全文",target:nil,action:nil,kind:.link,height:21,size:12)
        target = self
        action = #selector(change)
        inset = 0
        setAccessibilityLabel(title)
    }
    required init?(coder: NSCoder) { return nil }

    @objc private func change() {
        guard let text else { return }
        open.toggle()
        text.maximumNumberOfLines = open ? 0 : 3
        text.invalidateIntrinsicContentSize()
        title = open ? "收起" : "展开全文"
        setAccessibilityLabel(title)
        invalidateIntrinsicContentSize()
        NSAccessibility.post(element:text,notification:.layoutChanged)
    }
}

extension PanelBoard {
    func buildReading(_ data: PanelData, _ reading: ReadingSummary, in list: NSStackView, previous: Int64?) {
        list.spacing = 9
        let header = card(7)
        seal.stationery = reading.notes ? 1 : 0
        seal.setAccessibilityElement(false)
        seal.widthAnchor.constraint(equalToConstant:80).isActive = true
        seal.heightAnchor.constraint(equalToConstant:64).isActive = true
        header.addArrangedSubview(seal)

        let actions = NSStackView()
        actions.orientation = .horizontal
        actions.spacing = 6
        for tone in ["main","side"] {
            for c in data.actions where c.tone == tone {
                let button = key([c],c.label,c.icon,tone == "main" ? .primary : .soft)
                actions.addArrangedSubview(button)
            }
        }
        let pages = data.actions.filter { $0.icon?.hasPrefix("chevron-") == true }
        let extras = data.actions.filter {
            !["main","side","utility","tab","activeTab","search","legacy"].contains($0.tone ?? "") &&
            $0.icon?.hasPrefix("chevron-") != true
        }
        if !extras.isEmpty {
            actions.addArrangedSubview(key(extras,"","more-horizontal",.soft,help:"更多操作"))
        }
        let width = 490 - (actions.arrangedSubviews.isEmpty ? 0 : actions.fittingSize.width + 12)
        let headline = label(reading.headline,width,18,bold:true)
        let caption = label(reading.caption,width,13)
        let text = stack([headline,caption])
        text.spacing = 6
        header.addArrangedSubview(text)
        if !actions.arrangedSubviews.isEmpty { header.addArrangedSubview(actions) }
        list.addArrangedSubview(header)
        addToolbar(data.actions,previous:previous,to:list,reading:reading)
        if data.rows.isEmpty {
            let empty = card(26)
            empty.orientation = .vertical
            empty.alignment = .centerX
            empty.spacing = 9
            for (n,value) in [reading.empty,reading.guidance].enumerated() {
                let line = label(value,578,n == 0 ? 17 : 13,bold:n == 0)
                line.alignment = .center
                empty.addArrangedSubview(line)
            }
            if let reset = extras.first(where:{ ["notebook.reset","list.reset","marks.filter"].contains($0.action) }) {
                empty.addArrangedSubview(key([reset],reset.label,reset.icon,.soft))
            }
            list.addArrangedSubview(empty)
        }
        for item in data.rows { readingCard(item,reading,in:list) }
        if !pages.isEmpty {
            let nav = NSStackView(views:[label(reading.location,390,13)])
            for c in pages { nav.addArrangedSubview(key([c],c.label,c.icon,.soft)) }
            list.addArrangedSubview(nav)
        }
    }

    private func readingCard(_ item: PanelEntry, _ reading: ReadingSummary, in list: NSStackView) {
        guard let paper = item.paper else { return }
        let row = card(reading.kind == "pick" ? 8 : 11)
        row.highlighted = item.flags == 1
        let fragment = ["notebook","select","marks"].contains(reading.kind)
        let index = !fragment && !paper.number.isEmpty
        var width: CGFloat = 582
        if index {
            let digits = CGFloat(max(2,paper.number.count)) * 9 + 4
            let number = label(paper.number,digits,13,bold:true)
            number.font = .monospacedDigitSystemFont(ofSize:13,weight:.semibold)
            number.alignment = .center
            number.textColor = item.flags == 1 ? Palette.accent : Palette.hint
            row.addArrangedSubview(number)
            width -= digits + row.spacing
        }
        if reading.kind != "pick" {
            let image = NSImageView()
            image.imageScaling = .scaleProportionallyUpOrDown
            image.setAccessibilityElement(false)
            image.widthAnchor.constraint(equalToConstant:48).isActive = true
            image.heightAnchor.constraint(equalToConstant:60).isActive = true
            image.wantsLayer = true
            image.layer?.cornerRadius = 7
            image.layer?.masksToBounds = true
            if let bytes = item.cover, let cover = NSImage(data:bytes) {
                image.image = cover
            } else if let print = GlassScene.bookplate(item.key) {
                image.image = NSImage(cgImage:print,size:NSSize(width:48,height:60))
            } else {
                image.image = Artwork.icon(reading.notes ? "bookmark" : "playlist",25)
                image.contentTintColor = Palette.accent
            }
            if paper.cover.hasPrefix("reading/") { artwork.append((paper.cover,image)) }
            row.addArrangedSubview(image)
            width -= 48 + row.spacing
        }

        let actions = NSStackView()
        actions.spacing = 5
        actions.orientation = .horizontal
        for tone in ["primary","side","quick"] {
            for c in item.actions where c.tone == tone {
                let timed = c.action == "notebook.play" || c.action == "exact"
                let title = tone == "quick" ? "" : timed ? paper.number : c.label
                let kind: DeskButton.Kind = tone == "primary" ? .primary : tone == "quick" ? .quietOnCard : .soft
                let name = "\(c.label) · \(item.title)" + (timed ? " · " + paper.number : "")
                let button = key([c],title,c.icon,kind,help:name)
                if firstResult == nil { firstResult = button }
                actions.addArrangedSubview(button)
            }
        }
        let extra = item.actions.filter { !["primary","side","quick"].contains($0.tone ?? "") }
        if !extra.isEmpty {
            let more = key(extra,"","more-horizontal",.quietOnCard,help:"管理「\(item.title)」")
            if firstResult == nil { firstResult = more }
            actions.addArrangedSubview(more)
        }
        if !actions.arrangedSubviews.isEmpty { width -= actions.fittingSize.width + row.spacing }
        let badgeWidth = paper.badge.isEmpty ? 0 : min(119,CGFloat(paper.badge.count) * 13 + 6)
        let heading = label(item.title,width - (badgeWidth == 0 ? 0 : badgeWidth + 9),15,bold:true)
        heading.displayMatches(item.title,ranges:highlights(item.title,reading.query))
        let line = NSStackView(views:[heading])
        line.spacing = 9
        if badgeWidth > 0 {
            let badge = label(paper.badge,badgeWidth,12,bold:true)
            badge.textColor = paper.warning ? Palette.danger : Palette.accent
            badge.alignment = .right
            line.addArrangedSubview(badge)
        }
        let body = stack([line])
        var info = item.info
        if fragment && item.actions.contains(where:{ $0.action == "notebook.play" }) &&
           info.hasPrefix(paper.number + "  ·  ") {
            info = String(info.dropFirst(paper.number.count + 5))
        } else if fragment && reading.kind == "marks" && !item.actions.contains(where:{ $0.action == "exact" }) {
            info = paper.number + "  ·  " + info
        }
        let meta = label(info,width,12)
        meta.displayMatches(info,ranges:highlights(info,reading.query))
        if fragment && !item.detail.isEmpty {
            let note = NSTextField(wrappingLabelWithString:item.detail)
            note.maximumNumberOfLines = 3
            note.font = .systemFont(ofSize:14)
            note.textColor = Palette.ink
            note.preferredMaxLayoutWidth = width
            note.widthAnchor.constraint(equalToConstant:width).isActive = true
            let rich = NSMutableAttributedString(string:item.detail,attributes:[
                .font: NSFont.systemFont(ofSize:14), .foregroundColor: Palette.ink])
            if !NSWorkspace.shared.accessibilityDisplayShouldIncreaseContrast {
                for range in highlights(item.detail,reading.query) {
                    rich.addAttributes([.backgroundColor:Palette.matchPaper,.foregroundColor:Palette.matchInk],range:range)
                }
            }
            note.attributedStringValue = rich
            note.setContentCompressionResistancePriority(.required,for:.vertical)
            body.addArrangedSubview(note)
            if rich.boundingRect(with:NSSize(width:width-5,height:100000),
                                 options:[.usesLineFragmentOrigin,.usesFontLeading]).height > 49 {
                body.addArrangedSubview(NoteDisclosure(note))
            }
        }
        body.addArrangedSubview(meta)
        if !fragment && !item.detail.isEmpty {
            let excerpt = label(item.detail,width,13)
            excerpt.displayMatches(item.detail,ranges:highlights(item.detail,reading.query))
            body.addArrangedSubview(excerpt)
        }
        if reading.kind == "marks" && paper.progress >= 0 {
            let bar = DownloadMeter()
            bar.widthAnchor.constraint(equalToConstant:width).isActive = true
            bar.heightAnchor.constraint(equalToConstant:3).isActive = true
            bar.fraction = CGFloat(paper.progress) / 10000
            bar.setAccessibilityElement(false)
            body.addArrangedSubview(bar)
        }
        row.addArrangedSubview(body)
        if !actions.arrangedSubviews.isEmpty { row.addArrangedSubview(actions) }
        list.addArrangedSubview(row)
    }
}
