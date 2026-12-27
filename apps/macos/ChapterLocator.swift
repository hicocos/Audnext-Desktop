import AppKit

/// Work entirely on a copy of the chapter range. Text, drag and presets
/// have no playback side effect until the user accepts the destination.
@MainActor
final class ChapterLocator: NSObject, NSTextFieldDelegate {
    private let album: Album
    private var index: Int?
    private let sheet = NSPopover()
    private let body = TopAlignedList(frame:NSRect(x:0,y:0,width:350,height:274))
    private let scope = ShelfChoices(["全书","章内"])
    private let title = NSTextField(labelWithString:"")
    private let previous = DeskButton(title:"预览上一章",target:nil,action:nil,kind:.round,glyph:"chevron-left")
    private let next = DeskButton(title:"预览下一章",target:nil,action:nil,kind:.round,glyph:"chevron-right")
    private let field = NSTextField()
    private let total = NSTextField(labelWithString:"")
    private let hint = NSTextField(labelWithString:"")
    private let slider = MixerSlider()
    private let choices = GlassChoiceGrid()
    private var options: [PresetButton] = []
    private lazy var accept = DeskButton(title:"确认定位",target:self,action:#selector(submit),kind:.primary)
    private var selected: Int64 = 0
    private var commit: ((Int64,Bool) -> Void)?
    private var chapter: Chapter? { index.map { album.chapters[$0] } }
    private var local: Bool { scope.selectedSegment == 1 && index != nil }
    private var offset: Int64 { local ? (chapter?.offset ?? 0):0 }
    private var length: Int64 { local ? (chapter?.end ?? 0)-offset:album.duration }

    init(_ album: Album,index: Int?,at current: Int64,local: Bool) {
        self.album = album
        self.index = index.flatMap { i in
            guard album.chapters.indices.contains(i) else { return nil }
            let c = album.chapters[i]
            return c.offset >= 0 && c.end > c.offset && c.end <= album.duration ? i:nil
        }
        super.init()
        scope.selectedSegment = local && self.index != nil ? 1:0
        scope.isHidden = self.index == nil
        scope.target = self
        scope.action = #selector(changeScope)
        scope.setAccessibilityLabel("定位范围")
        let heading = NSTextField(labelWithString:"跳到指定时间")
        heading.font = .systemFont(ofSize:17,weight:.bold)
        heading.textColor = Palette.ink
        heading.frame = NSRect(x:18,y:20,width:180,height:24)
        scope.frame = NSRect(x:214,y:14,width:118,height:33)
        title.frame = NSRect(x:18,y:55,width:album.chapters.count>1 ? 242:314,height:21)
        for (i,button) in [previous,next].enumerated() {
            button.frame = NSRect(x:267+CGFloat(i)*34,y:49,width:31,height:30)
            button.iconOnly = true
            button.iconSize = 15
            button.target = self
            button.tag = i == 0 ? -1:1
            button.action = #selector(adjacent(_:))
            button.toolTip = button.title+"，确认后定位"
            button.setAccessibilityLabel(button.title)
        }
        title.font = .systemFont(ofSize:14,weight:.medium)
        title.textColor = Palette.ink
        title.lineBreakMode = .byTruncatingTail
        field.bezelStyle = .roundedBezel
        field.controlSize = .large
        field.frame = NSRect(x:18,y:83,width:168,height:32)
        field.placeholderString = "时:分:秒"
        field.font = .monospacedDigitSystemFont(ofSize:17,weight:.medium)
        field.toolTip = "输入秒数、分:秒或时:分:秒，可精确到毫秒"
        field.delegate = self
        total.frame = NSRect(x:193,y:90,width:139,height:20)
        total.font = .monospacedDigitSystemFont(ofSize:13,weight:.regular)
        total.textColor = Palette.secondary
        total.lineBreakMode = .byTruncatingTail
        slider.frame = NSRect(x:16,y:121,width:318,height:25)
        slider.graduations = 4
        slider.minValue = 0
        slider.isContinuous = true
        slider.target = self
        slider.action = #selector(scrub)
        let row = NSStackView()
        row.spacing = 8
        choices.frame = NSRect(x:18,y:153,width:314,height:30)
        choices.orientation = .vertical
        for (i,name) in ["起点","25%","50%","75%"].enumerated() {
            let option = PresetButton(title:name,target:self,action:#selector(preset(_:)),kind:.soft,height:30)
            option.widthAnchor.constraint(equalToConstant:72.5).isActive = true
            option.tag = i
            option.selectionBehind = true
            row.addArrangedSubview(option)
            options.append(option)
        }
        choices.addArrangedSubview(row)
        hint.frame = NSRect(x:18,y:194,width:314,height:20)
        hint.font = .systemFont(ofSize:12)
        hint.lineBreakMode = .byTruncatingTail
        let cancel = DeskButton(title:"取消",target:self,action:#selector(closeSheet),kind:.plain)
        cancel.frame = NSRect(x:159,y:222,width:66,height:34)
        cancel.keyEquivalent = "\u{1b}"
        accept.frame = NSRect(x:231,y:222,width:101,height:34)
        accept.keyEquivalent = "\r"
        for v:NSView in [heading,scope,title,previous,next,field,total,slider,choices,hint,cancel,accept] { body.addSubview(v) }
        selected = min(max(0,current),max(0,album.duration-1))
        changeScope()
    }

    func open(from button: NSButton, commit: @escaping (Int64,Bool) -> Void) {
        self.commit = commit
        GlassSheet.show(sheet,body:body,from:button)
        field.window?.makeFirstResponder(field)
        field.selectText(nil)
    }

    private func clock(_ value: Int64) -> String {
        let time = preciseTime(value)
        return value < 3_600_000 ? String(time.dropFirst(3)):time
    }

    @objc private func changeScope() {
        guard length>0 else { return }
        slider.maxValue = Double(max(1,length-1))
        slider.isEnabled = length>1
        slider.setAccessibilityLabel(local ? "章内收听位置":"全书收听位置")
        field.setAccessibilityLabel(local ? "章内时间":"全书时间")
        total.stringValue = " / "+clock(length)
        let at = selected-offset
        show(at>=0 && at<length ? at:0)
    }
    @objc private func adjacent(_ sender:NSButton) {
        guard let index else { return }
        let to = index+sender.tag
        guard album.chapters.indices.contains(to) else { return }
        let destination = album.chapters[to]
        guard destination.offset >= 0, destination.offset < destination.end, destination.end <= album.duration else { return }
        self.index = to
        selected = destination.offset
        changeScope()
        Glass.reveal(title,from:CGFloat(sender.tag)*12)
    }
    @objc private func scrub() { show(Int64(slider.doubleValue.rounded())) }
    @objc private func preset(_ sender: NSButton) { show(length*Int64(sender.tag)/4) }

    private func show(_ time: Int64, typing: Bool = false) {
        let valid = time >= 0 && time < length
        accept.isEnabled = valid
        hint.textColor = valid ? Palette.secondary:Palette.danger
        if valid {
            selected = offset+time
            if !typing { field.stringValue = clock(time) }
            if !slider.trackingPointer { slider.doubleValue = Double(time) }
            slider.setAccessibilityValue(clock(time))
            // A book-wide scrub can cross any number of chapters. Follow
            // the preview so a subsequent scope change preserves its time.
            if !local {
                index = album.chapterIndex(at:selected).flatMap { i in
                    let c = album.chapters[i]
                    return c.offset >= 0 && selected < c.end && c.end <= album.duration ? i:nil
                }
                scope.isHidden = index == nil
            }
            previous.isHidden = index == nil || album.chapters.count<2
            next.isHidden = previous.isHidden
            previous.isEnabled = (index ?? 0) > 0
            next.isEnabled = (index ?? album.chapters.count)+1 < album.chapters.count
            if let number = index {
                title.stringValue = "第 \(number+1) 章  ·  "+album.chapters[number].name
            } else { title.stringValue = album.title }
            title.toolTip = title.stringValue
            if let chapter {
                let position = local ? "全书位置  "+preciseTime(selected) : "章内位置  "+clock(selected-chapter.offset)
                hint.stringValue = position+"  ·  距章末  "+clock(chapter.end-selected)
            } else { hint.stringValue = "可输入秒数、分:秒或时:分:秒，精确到毫秒" }
        } else {
            hint.stringValue = "请输入 0 至 "+clock(length)+" 之间的时间，不含终点。"
        }
        hint.toolTip = hint.stringValue
        let choice = valid ? options.first { length*Int64($0.tag)/4 == time }:nil
        for option in options { option.selected = option === choice }
        choices.select(choice)
    }
    func controlTextDidChange(_ notification: Notification) {
        if !field.isComposing { show(aud_parse_timestamp(field.stringValue),typing:true) }
    }
    func control(_ control:NSControl,textView:NSTextView,doCommandBy action:Selector) -> Bool {
        if action == #selector(NSResponder.cancelOperation(_:)) { closeSheet(); return true }
        if action == #selector(NSResponder.insertNewline(_:)) && !textView.hasMarkedText() { submit(); return true }
        return false
    }
    @objc private func submit() {
        guard sheet.isShown, !field.isComposing else { return }
        show(aud_parse_timestamp(field.stringValue),typing:true)
        guard accept.isEnabled else { field.selectText(nil); return }
        let result = commit
        closeSheet()
        result?(selected,local)
    }
    func checkRoomPreview() async {
        guard local, offset == 8_000, selected == 10_700, slider.doubleValue == 2_700 else { exit(138) }
        await withCheckedContinuation { done in
            snapshot(sheet.contentViewController?.view.window,"focuslocator") { done.resume() }
        }
        dismiss()
    }

    func checkPreview() async {
        guard local, offset == 8_000, length == 8_000 else { exit(138) }
        show(length)
        guard !accept.isEnabled else { exit(138) }
        preset(options[2])
        guard selected == 12_000, accept.isEnabled else { exit(138) }
        scope.selectedSegment = 0
        changeScope()
        guard selected == 12_000 else { exit(138) }
        show(2_125)
        scope.selectedSegment = 1
        changeScope()
        guard index == 0, selected == 2_125, slider.doubleValue == 2_125, !previous.isEnabled else { exit(142) }
        adjacent(next)
        guard index == 1, selected == 8_000, !next.isEnabled else { exit(142) }
        preset(options[2])
        await withCheckedContinuation { done in
            snapshot(sheet.contentViewController?.view.window,"chapterlocator") { done.resume() }
        }
        guard selected == 12_000, slider.doubleValue == 4_000 else { exit(138) }
        dismiss()
    }

    @objc private func closeSheet() { dismiss() }
    func dismiss() {
        commit = nil
        if sheet.isShown { sheet.performClose(nil) }
    }
}
