import AppKit

func sleepLabel(_ value: AudSleep, track: Bool = false) -> String {
    switch value.mode {
    case 1:
        let seconds = Int(value.seconds)
        return seconds >= 3600 ? timestamp(Int64(seconds) * 1000)
            : String(format: "%02d:%02d", seconds / 60, seconds % 60)
    case 2:
        let unit = track ? "集" : "章"
        return value.chapters <= 1 ? "本\(unit)结束" : "剩 \(value.chapters) \(unit)"
    case 3: return "定时结束"
    default: return ""
    }
}

@MainActor
private func label(_ text: String, heading: Bool = false) -> NSTextField {
    let field = NSTextField(wrappingLabelWithString: text)
    field.font = .systemFont(ofSize: heading ? 17 : 13, weight: heading ? .semibold : .regular)
    field.textColor = heading ? Palette.ink : Palette.secondary
    field.preferredMaxLayoutWidth = 290
    return field
}

@MainActor
private func option(_ title: String, _ target: AnyObject?, _ action: Selector?,
                    kind: DeskButton.Kind = .soft, icon: String? = nil) -> DeskButton {
    let button = DeskButton(title: title,target: target,action: action,kind: kind,glyph: icon,height: 31)
    button.inset = 11
    button.iconSize = 15
    button.gap = 6
    return button
}

@MainActor
private func separator() -> NSView {
    let rule = PaintedView(Palette.rule)
    rule.widthAnchor.constraint(equalToConstant: 290).isActive = true
    rule.heightAnchor.constraint(equalToConstant: 1).isActive = true
    return rule
}

@MainActor
private func present(_ popup: NSPopover, from button: NSButton, views: [NSView], spacing: CGFloat = 11) {
    let stack = NSStackView(views: views)
    stack.orientation = .vertical
    stack.alignment = .leading
    stack.spacing = spacing
    stack.edgeInsets = NSEdgeInsets(top: 18, left: 18, bottom: 18, right: 18)
    stack.frame.size = NSSize(width: 328, height: stack.fittingSize.height)
    GlassSheet.show(popup, body:stack, from:button)
}

@MainActor
final class SleepButton: DeskButton {
    weak var foldedAnchor: NSButton?
    private let player: PlaybackController
    private let popup = NSPopover()
    private let compact: Bool
    var showsCountdown = false
    private let minutes = NSTextField(string: "30")
    private let finish = GlassSwitch(frame: .zero)
    private let fade = NSPopUpButton(frame: .zero, pullsDown: false)
    private let amount = NSTextField(string: "4")
    private let note = label("")
    private let plate = TimerPlate(frame: .zero)
    private weak var actions: NSStackView?
    private weak var modeBar: GlassChoiceGrid?
    private weak var timeForm: NSStackView?
    private weak var countForm: NSStackView?
    private var tabs: [PresetButton] = []
    private var errorNote: String?
    private lazy var extra = option("延长 5 分钟",self,#selector(extendTimer))
    private let night = GlassSwitch(frame: .zero)
    private lazy var ten = option("+10 分",self,#selector(extendTen))
    private lazy var fifteen = option("+15 分",self,#selector(extendFifteen))
    private lazy var cancel = option("取消定时",self,#selector(cancelTimer),kind: .danger)

    init(_ controller: PlaybackController, iconOnly: Bool) {
        player = controller
        compact = iconOnly
        super.init(title: iconOnly ? "" : "定时关闭", target: nil, action: nil, kind: iconOnly ? .round : .plain, glyph: "timer")
        inset = iconOnly ? 0 : 9
        iconSize = iconOnly ? 19 : 16
        target = self
        action = #selector(open)
        for seconds in [0,5,10,30,60,120] {
            fade.addItem(withTitle: seconds == 0 ? "关闭" : "\(seconds) 秒")
            fade.lastItem?.tag = seconds
        }
        amount.widthAnchor.constraint(equalToConstant: 62).isActive = true
        amount.setAccessibilityLabel("自定义章节数")
        fade.setAccessibilityLabel("定时结束渐弱时长")
        finish.target = self
        finish.action = #selector(changeOptions)
        fade.target = self
        fade.action = #selector(changeOptions)
        night.target = self
        night.action = #selector(switchNight)
        night.setAccessibilityLabel("夜间播放器")
        night.toolTip = "只让专辑、字幕和迷你播放器使用深色"
        minutes.setAccessibilityLabel("自定义分钟数")
        for field in [amount,minutes] {
            field.controlSize = .large
            field.alignment = .center
            field.bezelStyle = .roundedBezel
        }
        for b in [extra,ten,fifteen,cancel] { b.inset = 8 }
        minutes.widthAnchor.constraint(equalToConstant: 62).isActive = true
        refresh()
    }
    required init?(coder: NSCoder) { return nil }

    func dismiss() { popup.close() }

    func refresh() {
        let s = player.sleep
        let text = sleepLabel(s, track: player.queue.track != 0)
        let caption = text.isEmpty ? (showsCountdown ? "定时" : "定时关闭") : text
        let visible = compact && !showsCountdown ? "" : caption
        if title != visible { title = visible }
        toolTip = text.isEmpty ? "定时关闭" : "定时关闭 · \(text)"
        setAccessibilityLabel(toolTip ?? "定时关闭")
        selected = s.mode == 1 || s.mode == 2
        if popup.isShown {
            if !player.active { dismiss(); return }
            updateNote()
        }
    }

    private func updateNote() {
        let s = player.sleep
        let track = player.queue.track != 0
        plate.display(s,track: track)
        let more = s.mode == 2 ? (track ? "再听一集" : "再听一章") : "+5 分"
        if extra.title != more { extra.title = more }
        ten.isHidden = s.mode != 1
        fifteen.isHidden = s.mode != 1
        extra.isEnabled = s.mode == 1 || (s.mode == 2 && (track ? player.queue.can_extend == 1 : s.end_ms < player.status.duration))
        cancel.isEnabled = s.mode == 1 || s.mode == 2
        actions?.isHidden = !cancel.isEnabled
        let hint = player.segment.current != 0 ? "按\(track ? "集" : "章")定时会结束片段复听" : "暂停时也会计时，最多 6 小时"
        let text = errorNote ?? hint
        if note.stringValue != text { note.stringValue = text }
        note.textColor = errorNote == nil ? Palette.secondary : Palette.danger
    }

    @objc private func selectMode(_ key: NSButton) {
        switchMode(chapters: key.tag == 1, animated: true)
    }

    private func switchMode(chapters: Bool, animated: Bool) {
        guard tabs.count == 2 else { return }
        for (i, button) in tabs.enumerated() {
            button.selected = (i == 1) == chapters
            button.setAccessibilityValue(button.selected ? 1 : 0)
        }
        modeBar?.select(tabs[chapters ? 1 : 0], animate: animated)
        timeForm?.isHidden = chapters
        countForm?.isHidden = !chapters
        if animated, let column = chapters ? countForm : timeForm {
            errorNote = nil
            updateNote()
            SettingsMotion.reveal(column.arrangedSubviews,direction: chapters ? 1 : -1)
        }
    }

    @objc func open() {
        guard player.active else { return }
        if popup.isShown { dismiss(); return }
        let s = player.sleep
        errorNote = nil
        let options = player.timerOptions
        minutes.stringValue = String(options.minutes)
        amount.stringValue = String(options.chapters)
        night.state = options.night == 1 ? .on : .off
        let unit = player.queue.track != 0 ? "集" : "章"
        let finishText = "到时播完本\(unit)再停"
        finish.setAccessibilityLabel(finishText)
        amount.setAccessibilityLabel("自定义\(unit)数")
        finish.state = s.finish_chapter == 1 ? .on : .off
        fade.selectItem(withTag: Int(s.fade_seconds))
        let presets = [15, 30, 60, 0].map { n -> NSButton in
            let b = option(n > 0 ? "\(n) 分":"本\(unit)结束",self,#selector(preset(_:)))
            b.tag = n
            b.inset = 5
            b.widthAnchor.constraint(equalToConstant: n > 0 ? 62:80).isActive = true
            return b
        }
        let counts = [1,2,3,5,10].map { n -> DeskButton in
            let b = option(n > 1 ? "\(n) \(unit)" : "本\(unit)",self,#selector(byChapter(_:)))
            b.inset = 4
            b.tag = n
            b.setAccessibilityLabel("听完 \(n) \(unit)后暂停，含当前\(unit)")
            b.widthAnchor.constraint(equalToConstant: 54).isActive = true
            return b
        }
        let modes = GlassChoiceGrid()
        modes.well = true
        modes.edgeInsets = NSEdgeInsets(top: 3,left: 3,bottom: 3,right: 3)
        tabs = ["按时间","按\(unit)数"].enumerated().map { i,title in
            let key = PresetButton(title: title,target: self,action: #selector(selectMode(_:)),kind: .plain,height: 32)
            key.tag = i
            key.selectionBehind = true
            key.setAccessibilityRole(.radioButton)
            key.widthAnchor.constraint(equalToConstant:142).isActive = true
            return key
        }
        let pair = NSStackView(views:tabs)
        pair.spacing = 0
        modes.addArrangedSubview(pair)
        modeBar = modes

        func row(_ views: [NSView], gap: CGFloat = 8) -> NSStackView {
            let strip = NSStackView(views:views)
            strip.spacing = gap
            strip.alignment = .centerY
            strip.widthAnchor.constraint(equalToConstant:290).isActive = true
            return strip
        }
        func form(_ views: [NSView]) -> NSStackView {
            let pane = NSStackView(views:views)
            pane.orientation = .vertical
            pane.spacing = 10
            pane.alignment = .leading
            return pane
        }
        let heading = row([label("定时关闭", heading: true), NSView(), label("夜间播放器"), night.surface])
        let start = option("开始定时",self,#selector(custom),kind: .primary,icon:"timer")
        let startCount = option("开始定时",self,#selector(countChapters),kind: .primary,icon:"timer")
        let caption = label(finishText)
        caption.textColor = Palette.ink
        let timed = form([
            row(presets),
            row([label("自定义"), minutes, label("分钟"), NSView(),start]),
            row([caption, NSView(), finish.surface]),
        ])
        let countHint = label("从当前\(unit)开始计算，听完后自动暂停")
        let counted = form([
            row(counts, gap: 5),
            row([label("自定义"),amount,label(unit),NSView(),startCount]),
            row([countHint,NSView()]),
        ])
        timeForm = timed
        countForm = counted
        let box = NSView()
        box.widthAnchor.constraint(equalToConstant:290).isActive = true
        box.heightAnchor.constraint(equalToConstant:max(timed.fittingSize.height,counted.fittingSize.height)).isActive = true
        for page in [timed,counted] {
            box.addSubview(page)
            page.translatesAutoresizingMaskIntoConstraints = false
            page.leadingAnchor.constraint(equalTo:box.leadingAnchor).isActive = true
            page.topAnchor.constraint(equalTo:box.topAnchor).isActive = true
        }
        let extensions = row([extra,ten,fifteen,NSView(),cancel],gap:4)
        actions = extensions
        note.font = .systemFont(ofSize:12)
        let fadeRow = row([label("结束时渐弱"),NSView(),fade])
        switchMode(chapters: s.mode == 2, animated: false)
        updateNote()
        present(popup, from: foldedAnchor ?? self, views: [heading,plate,extensions,modes,box,separator(),fadeRow,note])
        popup.contentViewController?.view.window?.makeFirstResponder(tabs[s.mode == 2 ? 1 : 0])
    }

    @objc private func switchNight() {
        let enabled = night.state == .on
        night.isEnabled = false
        Task {
            defer { night.isEnabled = true }
            do { try await player.setNight(enabled) }
            catch is CancellationError { return }
            catch {
                if (error as? ShelfError)?.signedOut == true {
                    dismiss()
                    player.likeError(error)
                    return
                }
                night.state = player.timerOptions.night == 1 ? .on : .off
                errorNote = "无法保存夜间播放器设置"
                updateNote()
            }
        }
    }
    @objc private func extendTen() { submit(3,600) }
    @objc private func extendFifteen() { submit(3,900) }
    @objc private func changeOptions() {
        errorNote = nil
        let complete = finish.state == .on
        let seconds = UInt32(fade.selectedItem?.tag ?? 0)
        Task {
            do {
                try await player.schedule(5, finish: complete, fade: seconds)
                refresh()
            } catch { errorNote = (error as? ShelfError)?.message ?? "无法更新定时选项"; updateNote() }
        }
    }
    @objc private func preset(_ sender: NSButton) {
        if sender.tag == 0 { submit(2,1) }
        else { submit(1, UInt32(sender.tag) * 60) }
    }
    @objc private func custom() {
        guard let value = UInt32(minutes.stringValue), (1...360).contains(value) else {
            minutes.selectText(nil)
            errorNote = "请输入 1–360 分钟的整数"
            updateNote()
            return
        }
        submit(1, value * 60)
    }
    @objc private func countChapters() {
        guard let count = UInt32(amount.stringValue), (1...999).contains(count) else {
            amount.selectText(nil)
            errorNote = "请输入 1–999 的整数章节数"
            updateNote()
            return
        }
        submit(2,count)
    }
    @objc private func byChapter(_ sender: NSButton) { submit(2, UInt32(sender.tag)) }
    @objc private func extendTimer() { submit(player.sleep.mode == 2 ? 4 : 3, 300) }
    @objc private func cancelTimer() { submit(0, 0) }

    private func submit(_ mode: Int32, _ value: UInt32) {
        errorNote = nil
        let complete = finish.state == .on
        let seconds = UInt32(fade.selectedItem?.tag ?? 0)
        Task {
            do {
                try await player.schedule(mode, value: value, finish: complete, fade: seconds)
                refresh()
                dismiss()
            } catch {
                if (error as? ShelfError)?.signedOut == true { dismiss(); player.likeError(error); return }
                errorNote = (error as? ShelfError)?.message ?? "定时设置失败，请重试"
                updateNote()
            }
        }
    }

    func previewMini() async {
        open()
        guard popup.isShown, compact, player.active, finish.state == .on, player.sleep.mode == 1 else { exit(132) }
        switchMode(chapters: true, animated: true)
        guard tabs[1].selected, timeForm?.isHidden == true, player.sleep.mode == 1 else { exit(161) }
        await withCheckedContinuation { done in
            snapshot(popup.contentViewController?.view.window, "minicount") { done.resume() }
        }
        switchMode(chapters: false, animated: true)
        await withCheckedContinuation { done in
            snapshot(popup.contentViewController?.view.window, "minitimer") { done.resume() }
        }
        dismiss()
    }

    func checkTimer() async {
        guard isEnabled, player.active else { exit(80) }
        open()
        finish.state = .on
        fade.selectItem(withTag: 5)
        custom()
        for _ in 0..<100 where popup.isShown { try? await Task.sleep(nanoseconds: 20_000_000) }
        let t = player.sleep
        guard t.mode == 1, (1790...1800).contains(t.seconds), t.fade_seconds == 5, t.finish_chapter == 1 else { exit(81) }
        open()
        await withCheckedContinuation { done in
            snapshot(popup.contentViewController?.view.window, "timer") { done.resume() }
        }
        dismiss()
    }
}

@MainActor
final class SkipButton: DeskButton, NSTextFieldDelegate {
    var sample: () -> SkipSample? = { nil }
    private let first: SkipSample?
    private var example: SkipSample?
    private let rangeView = SkipPreview(frame: .zero)
    private let guidance = label("")
    private let tracks = [MixerSlider(),MixerSlider()]
    private var down: [DeskButton] = []
    private var up: [DeskButton] = []
    private let choices = [SkipChoices("片头"), SkipChoices("片尾")]
    private lazy var clear = option("全部清零", self, #selector(resetRule), kind: .plain)
    private lazy var revert = option("还原", self, #selector(restoreRule), kind: .plain, icon: "rotate-cw")
    private lazy var setIntro = option("", self, #selector(useIntro))
    private lazy var setOutro = option("", self, #selector(useOutro))
    private let shelf: Shelf
    private let offline: Bool
    private let ruleTarget: SkipTarget
    private let albumTitle: String
    private var fullLabel = "片头片尾"
    var compactLabel = false { didSet { if compactLabel != oldValue { updateTitle() } } }
    var saved: (AudSkip) -> Void = { _ in }
    private var monitor: Task<Void, Never>?
    private var rule: AudSkip
    private let popup = NSPopover()
    private let intro = NSTextField()
    private let outro = NSTextField()
    private let note = label("")
    private lazy var save = option("保存设置",self,#selector(commit),kind: .primary)

    init(_ shelf: Shelf, album: Album, offline: Bool, playing: (UInt64, AudSkip)? = nil) {
        self.shelf = shelf
        ruleTarget = playing.map { .playing($0.0) } ?? .selected(album.token)
        albumTitle = playing == nil ? "" : album.title
        first = album.chapters.first.map { SkipSample(duration:$0.end-$0.offset,elapsed:nil,unit:"首章") }
        rule = playing?.1 ?? album.rule
        self.offline = offline
        super.init(title: "片头片尾", target: nil, action: nil, glyph: "skip-forward", height: 34)
        inset = 9
        target = self
        action = #selector(open)
        isHidden = rule.state < 0
        rangeView.change = { [weak self] first, seconds in
            guard let self, save.isEnabled else { return }
            let field = first ? intro:outro
            if field.stringValue != String(seconds) {
                field.stringValue = String(seconds)
                showGuidance()
            }
        }
        revert.toolTip = "恢复上次保存的片头和片尾"
        for (i,choice) in choices.enumerated() {
            choice.change = { [weak self] value in
                guard let self, self.save.isEnabled else { return }
                let field = i == 0 ? self.intro : self.outro
                field.stringValue = String(value)
                self.showGuidance()
            }
        }
        for (field, name) in [(intro, "片头秒数"), (outro, "片尾秒数")] {
            field.widthAnchor.constraint(equalToConstant: 49).isActive = true
            field.delegate = self
            field.bezelStyle = .roundedBezel
            field.alignment = .center
            field.controlSize = .large
            field.setAccessibilityLabel(name)
        }
        for (i,bar) in tracks.enumerated() {
            let name = i == 0 ? "片头" : "片尾"
            bar.minValue = 0
            bar.maxValue = 180
            bar.graduations = 36
            bar.isContinuous = true
            bar.target = self
            bar.action = #selector(moveSkip(_:))
            bar.tag = i
            bar.widthAnchor.constraint(equalToConstant: 290).isActive = true
            bar.setAccessibilityLabel("调节" + name + "秒数")
            let less = option("−",self,#selector(stepSkip(_:)))
            let more = option("+",self,#selector(stepSkip(_:)))
            for b in [less,more] {
                b.tag = i
                b.inset = 0
                b.widthAnchor.constraint(equalToConstant: 31).isActive = true
                b.setAccessibilityLabel(name + (b === less ? "减一秒" : "加一秒"))
                b.font = .systemFont(ofSize: 18)
            }
            down.append(less)
            up.append(more)
        }
        note.widthAnchor.constraint(equalToConstant: 290).isActive = true
        note.heightAnchor.constraint(greaterThanOrEqualToConstant: 24).isActive = true
        update()
        guidance.widthAnchor.constraint(equalToConstant: 290).isActive = true
        guidance.heightAnchor.constraint(greaterThanOrEqualToConstant: 35).isActive = true
        monitorPending()
    }
    required init?(coder: NSCoder) { return nil }

    private func monitorPending() {
        monitor?.cancel()
        guard rule.state == 1, !offline else { return }
        monitor = Task { [weak self, shelf, ruleTarget] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 1_000_000_000)
                guard !Task.isCancelled, let value = await shelf.currentRule(ruleTarget),
                      !Task.isCancelled, let self else { return }
                if popup.isShown || !save.isEnabled || value.state == 1 { continue }
                rule = value
                update()
                return
            }
        }
    }

    func reset() {
        monitor?.cancel()
        dismiss()
    }

    func reflect(_ value: AudSkip) {
        guard !popup.isShown, save.isEnabled else { return }
        rule = value
        update()
        monitorPending()
    }

    private func updateTitle() {
        let active = rule.intro != 0 || rule.outro != 0
        title = compactLabel ? "片头片尾" : fullLabel
        selected = compactLabel && (active || rule.state == 2)
        setAccessibilityLabel("跳过片头片尾")
        let state = rule.state == 1 ? " · 待同步" : rule.state == 3 ? " · 本机" : ""
        let label = fullLabel + state
        toolTip = title == label ? nil : label
        setAccessibilityValue(label + "  ·  " + note.stringValue)
    }

    private func update() {
        intro.stringValue = String(rule.intro)
        outro.stringValue = String(rule.outro)
        fullLabel = rule.intro + rule.outro == 0 ? "片头片尾" : "片头 \(rule.intro)s · 片尾 \(rule.outro)s"
        note.textColor = Palette.secondary
        switch rule.state {
        case 1: note.stringValue = "已保存到本机，联网后自动同步。"
        case 2:
            note.stringValue = "其他设备已修改，已载入站点设置。请核对后重新保存。"
            note.textColor = .systemOrange
            fullLabel = "片头片尾 · 待确认"
        case 3: note.stringValue = "站点暂不支持同步，此设置仅在本机生效。"
        default: note.stringValue = offline ? "离线修改会在登录原账号后同步。" : "仅作用于此专辑，随账号同步。"
        }
        updateTitle()
        superview?.needsLayout = true
    }

    func dismiss() { popup.close() }

    @objc func open() { presentFrom(self) }

    func presentFrom(_ source: NSButton) {
        if popup.isShown { dismiss(); return }
        update()
        example = sample() ?? first
        let a = (example?.elapsed ?? 0)/1000
        let b: Int64
        if let example, let anchor = example.elapsed { b = (example.duration-anchor+999)/1000 }
        else { b = 0 }
        for (button,value,format) in [(setIntro,a,"用当前进度设片头 ·"),(setOutro,b,"用剩余时间设片尾 ·")] {
            button.tag = Int(value)
            let tip = "\(format) \(value) 秒"
            button.title = (button === setIntro ? "取进度 " : "取剩余 ") + String(value) + " 秒"
            button.setAccessibilityLabel(tip)
            button.isHidden = !(1...180).contains(value)
            button.font = .systemFont(ofSize:12,weight:.medium)
            button.inset = 6
        }
        showGuidance()
        let top = NSStackView(views:[label("跳过片头片尾",heading:true),NSView(),revert])
        top.widthAnchor.constraint(equalToConstant:290).isActive = true
        var views: [NSView] = [top]
        if !albumTitle.isEmpty {
            let context = NSTextField(labelWithString: "正在播放 · " + albumTitle)
            context.lineBreakMode = .byTruncatingTail
            context.widthAnchor.constraint(equalToConstant: 290).isActive = true
            context.toolTip = context.intrinsicContentSize.width > 290 ? albumTitle : nil
            context.textColor = Palette.accent
            views.append(context)
        }
        views.append(note)
        if example != nil { views.append(rangeView) }
        for i in tracks.indices {
            let field = i == 0 ? intro : outro
            let pick = i == 0 ? setIntro : setOutro
            let scope = example?.unit == "本集" ? "每集" : "每章"
            let heading = label(scope + (i == 0 ? "片头":"片尾"))
            heading.font = .systemFont(ofSize: 15,weight: .semibold)
            heading.textColor = Palette.ink
            let head = NSStackView()
            head.spacing = 4
            head.alignment = .centerY
            head.addArrangedSubview(heading)
            if !pick.isHidden { head.addArrangedSubview(pick) }
            for view in [NSView(),down[i],field,label("秒"),up[i]] { head.addArrangedSubview(view) }
            head.widthAnchor.constraint(equalToConstant: 290).isActive = true
            let block = NSStackView(views:[head,tracks[i],choices[i].tray])
            block.orientation = .vertical
            block.alignment = .leading
            block.spacing = 4
            views.append(block)
        }
        let actions = NSStackView(views:[clear,NSView(),save])
        actions.widthAnchor.constraint(equalToConstant:290).isActive = true
        views.append(contentsOf: [guidance,actions])
        present(popup, from: source, views: views, spacing:9)
    }
    @objc private func moveSkip(_ bar: NSSlider) {
        let field = bar.tag == 0 ? intro : outro
        field.stringValue = String(Int(bar.doubleValue.rounded()))
        showGuidance()
    }
    @objc private func stepSkip(_ sender: NSButton) {
        let i = sender.tag
        let n = tracks[i].integerValue + (sender === up[i] ? 1 : -1)
        tracks[i].integerValue = min(180,max(0,n))
        moveSkip(tracks[i])
    }
    private func showGuidance() {
        let a = Int64(intro.stringValue), b = Int64(outro.stringValue)
        let editing = save.isEnabled
        revert.isEnabled = editing && (a != Int64(rule.intro) || b != Int64(rule.outro))
        clear.isEnabled = editing && (a != 0 || b != 0)
        for (i,field) in [intro,outro].enumerated() {
            let value = Int(field.stringValue)
            choices[i].reflect(value,enabled:editing,animate:popup.isShown)
            field.isEnabled = editing
            tracks[i].isEnabled = editing
            (i == 0 ? setIntro:setOutro).isEnabled = editing
            down[i].isEnabled = editing && (value ?? 0) > 0
            up[i].isEnabled = editing && (value ?? 180) < 180
            guard let n = value, (0...180).contains(n) else { continue }
            tracks[i].integerValue = n
        }
        guard let a, let b, (0...180).contains(a), (0...180).contains(b) else {
            if let example { rangeView.show(example,window:nil) }
            guidance.textColor = Palette.danger
            guidance.stringValue = "请输入 0 至 180 的整数秒。"
            return
        }
        guidance.textColor = Palette.secondary
        guidance.stringValue = "每项可设 0–180 秒，0 为关闭。过短的章节会完整播放。"
        guard let example else { return }
        let span = aud_skip_window(example.duration,UInt32(a),UInt32(b))
        rangeView.show(example,window:span.state < 0 ? nil:span)
        if span.state == 2 {
            guidance.textColor = Palette.danger
            guidance.stringValue = "片头片尾合计不短于" + example.unit + "，将完整播放。"
        } else if span.state == 1 {
            guidance.stringValue = example.unit + "播放 " + SkipSample.clock(span.start) + " – " +
                SkipSample.clock(span.end) + "。0 秒表示关闭。"
        }
    }
    func controlTextDidChange(_ notification: Notification) { showGuidance() }
    @objc private func useIntro() { intro.stringValue = String(setIntro.tag); showGuidance() }
    @objc private func useOutro() { outro.stringValue = String(setOutro.tag); showGuidance() }
    @objc private func restoreRule() {
        intro.stringValue = String(rule.intro)
        outro.stringValue = String(rule.outro)
        showGuidance()
    }
    @objc private func resetRule() { intro.stringValue = "0"; outro.stringValue = "0"; showGuidance() }
    @objc private func commit() {
        guard let a = UInt32(intro.stringValue), let b = UInt32(outro.stringValue), a <= 180, b <= 180 else {
            note.textColor = .systemOrange
            note.stringValue = "请输入 0 至 180 的整数秒"
            return
        }
        save.isEnabled = false
        showGuidance()
        Task {
            defer { save.isEnabled = true; showGuidance() }
            do {
                rule = try await shelf.setRule(ruleTarget, revision: rule.revision, intro: a, outro: b)
                update()
                saved(rule)
                monitorPending()
                if rule.state != 2 { dismiss() }
            } catch { note.stringValue = (error as? ShelfError)?.message ?? "设置保存失败" }
        }
    }

    func previewPlayingRule() async {
        guard popup.isShown, rule.intro == 1, rule.outro == 1, example?.elapsed != nil else { exit(124) }
        choices[0].preview(15)
        choices[1].preview(0)
        guard revert.isEnabled, intro.intValue == 15, outro.intValue == 0, rule.intro == 1 else { exit(177) }
        restoreRule()
        guard !revert.isEnabled, intro.intValue == 1, outro.intValue == 1 else { exit(178) }
        choices[0].preview(5)
        choices[1].preview(0)
        await withCheckedContinuation { done in
            snapshot(popup.contentViewController?.view.window, "miniskip") { done.resume() }
        }
        dismiss()
    }

    func checkRule() async {
        guard isEnabled, !isHidden else { exit(82) }
        open()
        intro.stringValue = "180"
        showGuidance()
        guard guidance.stringValue.contains("完整播放"), example?.elapsed != nil else { exit(126) }
        intro.stringValue = "1"
        outro.stringValue = "1"
        showGuidance()
        if example?.duration == 8_000, CommandLine.arguments.contains("--offline-smoke") {
            rangeView.previewGrip()
            guard intro.stringValue == "2", outro.stringValue == "1" else { exit(134) }
            intro.stringValue = "1"
            showGuidance()
        }
        await withCheckedContinuation { done in
            snapshot(popup.contentViewController?.view.window, "skip") { done.resume() }
        }
        commit()
        for _ in 0..<300 where !save.isEnabled { try? await Task.sleep(nanoseconds: 20_000_000) }
        guard rule.state == (offline ? 1 : 0), rule.intro == 1, rule.outro == 1,
              !popup.isShown else { exit(83) }
    }
}


func repeatLabel(_ s: AudRepeat) -> String {
    if s.current == 0 { return "" }
    return s.count == 0 ? "循环 · 第 \(s.current) 遍" : "复听 \(s.current)/\(s.count)"
}
func preciseTime(_ at: Int64) -> String {
    let clock = timestamp(at)
    return at % 1000 == 0 ? clock : clock + String(format: ".%03lld", at % 1000)
}

@MainActor
final class VolumeButton: DeskButton {
    weak var foldedAnchor: NSButton?
    private let player: PlaybackController
    private let popup = NSPopover()
    private let slider = MixerSlider()
    private let current = label("")
    private let percent = GlassCounter(.percent)
    private var adjustment: Task<Void,Never>?
    private var previewEnd: Task<Void,Never>?
    private var previewValue: UInt32?
    private var previewSession: UUID?
    private var wheelDelta: CGFloat = 0
    private lazy var mute = option("静音",self,#selector(toggleMute),icon: "volume")
    private lazy var device = option("音频输出…",self,#selector(output),icon: "headphones")

    init(_ player: PlaybackController) {
        self.player = player
        super.init(title: "", target: nil, action: nil, kind: .round, glyph: "volume")
        iconSize = 19
        target = self
        action = #selector(open)
        imagePosition = .imageOnly
        slider.widthAnchor.constraint(equalToConstant: 285).isActive = true
        slider.minValue = 0
        slider.maxValue = 100
        slider.isContinuous = true
        slider.target = self
        slider.action = #selector(change)
        slider.setAccessibilityLabel("应用音量")
        refresh()
    }
    required init?(coder: NSCoder) { return nil }
    func refresh() {
        if previewSession != nil && previewSession != player.session { clearPreview() }
        let value = player.volume
        let muted = value.muted == 1 || value.percent == 0
        let symbol = value.disconnected == 1 ? "exclamationmark.triangle" : muted ? "speaker.slash.fill" :
            (value.percent > 60 ? "speaker.wave.3.fill" : "speaker.wave.1.fill")
        glyph = muted || value.disconnected == 1 || previewEnd != nil ? nil : "volume"
        image = glyph == nil && previewEnd == nil ? NSImage(systemSymbolName: symbol, accessibilityDescription: "音量和输出设备") : nil
        iconInk = value.disconnected == 1 ? .systemOrange : nil
        toolTip = value.disconnected == 1 ? "音频设备已断开" : "应用音量 · \(value.percent)%\(muted ? " · 已静音" : "") · 滚轮调节，右键静音"
        setAccessibilityLabel(toolTip ?? "音量和输出设备")
        let volume = previewValue ?? value.percent
        let silent = previewValue == nil ? muted:volume == 0
        (foldedAnchor as? MiniToolButton)?.indicate(previewEnd == nil ? nil : previewValue,
                                                   current:volume, silent:silent)
        percent.display(volume, animate: popup.isShown)
        current.stringValue = value.disconnected == 1 ? "输出设备已断开，已暂停" :
            (silent ? "已静音":"仅调节 Audnext，不改变系统音量。")
        mute.title = (muted && previewValue == nil) || previewValue == 0 ? "取消静音" : "静音"
    }
    @objc func open() {
        if popup.isShown { dismiss(); return }
        refresh()
        slider.integerValue = Int(previewValue ?? player.volume.percent)
        let heading = NSStackView(views: [label("音量与设备", heading: true),NSView(),percent])
        heading.alignment = .centerY
        heading.widthAnchor.constraint(equalToConstant: 290).isActive = true
        present(popup, from: foldedAnchor ?? self, views: [heading,slider,NSStackView(views: [mute,device]),current])
    }
    func dismiss() { popup.close() }
    func preview() async {
        open()
        await withCheckedContinuation { done in
            snapshot(popup.contentViewController?.view.window, "volume") { done.resume() }
        }
        dismiss()
    }
    @objc private func output() { dismiss(); player.tools("output") }
    override var intrinsicContentSize: NSSize { NSSize(width: controlHeight, height: controlHeight) }
    override func rightMouseDown(with event: NSEvent) {
        if isEnabled { toggleMute() }
    }
    override func scrollWheel(with event: NSEvent) {
        guard isEnabled, event.momentumPhase.isEmpty else { return }
        if previewSession != player.session || event.phase == .began {
            wheelDelta = 0
            previewSession = player.session
        }
        wheelDelta += event.scrollingDeltaY / (event.hasPreciseScrollingDeltas ? 16 : 1)
        let steps = Int(wheelDelta)
        guard steps != 0 else { return }
        wheelDelta -= CGFloat(steps)
        let v = player.volume
        let base = Int(previewValue ?? (v.muted == 1 ? 0 : v.percent))
        let value = UInt32(max(0, min(100, base + steps * 5)))
        if Int(value) == base && v.muted == 1 { return }
        slider.integerValue = Int(value)
        previewValue = value
        title = "\(value)%"
        font = .monospacedDigitSystemFont(ofSize: 11, weight: .medium)
        imagePosition = .noImage
        previewEnd?.cancel()
        previewEnd = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 950_000_000)
            guard !Task.isCancelled, let self else { return }
            clearPreview()
            refresh()
        }
        refresh()
        if Int(value) != base { apply(value, false, delayed: true) }
    }
    private func clearPreview() {
        previewEnd?.cancel()
        previewEnd = nil
        previewSession = nil
        previewValue = nil
        wheelDelta = 0
        imagePosition = .imageOnly
        title = ""
    }
    @objc private func change() {
        clearPreview()
        let value = UInt32(slider.integerValue)
        previewSession = player.session
        previewValue = value
        refresh()
        apply(value, false, delayed: slider.trackingPointer)
    }
    @objc private func toggleMute() {
        let v = player.volume
        let percent = previewValue ?? v.percent
        let muted = (previewValue != nil || v.muted == 0) && percent > 0
        clearPreview()
        apply(percent == 0 ? 50 : percent, muted)
    }
    private func apply(_ percent: UInt32, _ muted: Bool, delayed: Bool = false) {
        adjustment?.cancel()
        let request = player.session
        adjustment = Task { [weak self] in
            if delayed { try? await Task.sleep(nanoseconds: 120_000_000) }
            guard !Task.isCancelled, let self, player.session == request else { return }
            do {
                try await player.setVolume(percent, muted: muted)
                guard !Task.isCancelled, request == player.session else { return }
                if previewEnd == nil { clearPreview() }
                slider.integerValue = Int(player.volume.percent)
                refresh()
            } catch is CancellationError { return }
            catch {
                guard !Task.isCancelled, request == player.session else { return }
                clearPreview()
                refresh()
                current.stringValue = (error as? ShelfError)?.message ?? "无法调节音量"
                if (error as? ShelfError)?.signedOut == true { player.likeError(error) }
            }
        }
    }
}

@MainActor
final class RepeatButton: DeskButton {
    private let player: PlaybackController
    private let popup = NSPopover()
    private let a = NSTextField()
    private let b = NSTextField()
    private let times = NSPopUpButton(frame: .zero, pullsDown: false)
    private let note = label("")
    private lazy var end = option("结束复听",self,#selector(cancelRepeat),kind: .danger)
    private let presets: [UInt32] = [2,3,5,10,0]

    init(_ controller: PlaybackController) {
        player = controller
        super.init(title: "", target: nil, action: nil, kind: .round, glyph: "repeat")
        iconSize = 18
        target = self
        action = #selector(open)
        times.addItems(withTitles: ["2 遍","3 遍","5 遍","10 遍","循环"])
        for (field, name) in [(a, "起点 A"),(b, "终点 B")] {
            field.widthAnchor.constraint(equalToConstant: 124).isActive = true
            field.controlSize = .large
            field.bezelStyle = .roundedBezel
            field.font = .monospacedDigitSystemFont(ofSize: 13, weight: .regular)
            field.setAccessibilityLabel(name)
        }
        note.widthAnchor.constraint(equalToConstant: 285).isActive = true
        note.heightAnchor.constraint(greaterThanOrEqualToConstant: 36).isActive = true
        refresh()
    }
    required init?(coder: NSCoder) { return nil }
    func dismiss() { popup.close() }
    func refresh() {
        let s = player.segment
        end.isEnabled = s.current > 0
        selected = s.current != 0
        toolTip = end.isEnabled ? repeatLabel(s) + "  ·  " + preciseTime(s.start) + " – " + preciseTime(s.end) : "片段复听"
        if !isEnabled { dismiss() }
    }
    @objc private func open() {
        if popup.isShown { dismiss(); return }
        let s = player.segment
        guard player.active, s.upper > s.lower else { return }
        if s.current == 0 { wholeChapter() }
        else { a.stringValue = preciseTime(s.start); b.stringValue = preciseTime(s.end) }
        times.selectItem(at: s.current == 0 ? 0 : (presets.firstIndex(of: s.count) ?? 0))
        note.textColor = .secondaryLabelColor
        note.stringValue = player.sleep.mode == 2 ? "开始复听将取消按章定时。" :
            "输入秒数或时:分:秒，至少 2 秒。最后一遍从终点继续播放。"
        let start = option("开始复听",self,#selector(begin),kind: .primary,icon: "repeat")
        present(popup, from: self, views: [
            label("片段复听", heading: true),
            NSStackView(views: [option("本章",self,#selector(wholeChapter)),
                                option("刚才 30 秒",self,#selector(lastThirty))]),
            NSStackView(views: [label("起点 A"), a, option("用当前",self,#selector(hereA))]),
            NSStackView(views: [label("终点 B"), b, option("用当前",self,#selector(hereB))]),
            NSStackView(views: [label("播放次数"), times]), note, separator(), NSStackView(views: [start, end])])
    }
    func preview() async {
        open()
        await withCheckedContinuation { done in
            snapshot(popup.contentViewController?.view.window, "repeat") { done.resume() }
        }
        dismiss()
    }
    @objc private func hereA() { a.stringValue = preciseTime(player.status.position) }
    @objc private func hereB() { b.stringValue = preciseTime(player.status.position) }
    @objc private func wholeChapter() {
        a.stringValue = preciseTime(player.segment.chapter_start)
        b.stringValue = preciseTime(player.segment.chapter_end)
    }
    @objc private func lastThirty() {
        let right = min(player.segment.upper, max(player.status.position, player.segment.lower + 2000))
        a.stringValue = preciseTime(max(player.segment.lower,right - 30_000))
        b.stringValue = preciseTime(right)
    }
    @objc private func begin() {
        let left = aud_parse_timestamp(a.stringValue)
        let right = aud_parse_timestamp(b.stringValue)
        guard left >= 0, right > left else {
            note.textColor = .systemRed
            note.stringValue = "请输入有效的起点和终点"
            return
        }
        submit(left, right, presets[times.indexOfSelectedItem])
    }
    @objc private func cancelRepeat() { submit(-1,-1,0) }
    private func submit(_ left: Int64, _ right: Int64, _ count: UInt32) {
        Task {
            do { try await player.repeatAudio(left,right,count); refresh(); dismiss() }
            catch { note.textColor = .systemRed; note.stringValue = (error as? ShelfError)?.message ?? "无法复听" }
        }
    }
}

@MainActor
final class RateButton: DeskButton {
    weak var foldedAnchor: NSButton?
    private let player: PlaybackController
    private let transport: Bool
    private let popup = NSPopover()
    private let receipt = RateReadout(frame: .zero)
    private let slider = MixerSlider()
    private let current = GlassCounter(.rate)
    private let note = label("")
    private var shortcuts: [DeskButton] = []
    private var wheelTicks: CGFloat = 0
    private let slower = option("−",nil,nil)
    private let faster = option("+",nil,nil)
    private let separate = GlassSwitch(frame: .zero)
    private weak var presetGrid: GlassChoiceGrid?
    var bookTitle = ""
    var bookDuration: Int64 = 0
    private let estimate = NSTextField(labelWithString:"")
    private var basis: Int64 = 0
    private var scopeName = ""
    private var editing = AudRate()
    private var pending: Task<Void,Never>?
    var changed: () -> Void = {}
    private var rate: AudRate { transport ? player.transportRate : player.selectionRate }
    private static func name(_ n: UInt32) -> String { String(format: "%g×", Double(n) / 100) }

    init(_ player: PlaybackController, transport: Bool) {
        self.player = player
        self.transport = transport
        super.init(title: "1×", target: nil, action: nil, kind: .soft, height: 30, size: 13)
        inset = 6
        radius = 14
        target = self
        action = #selector(open)
        setAccessibilityLabel("播放倍速")
        slider.minValue = 50
        slider.maxValue = 300
        slider.graduations = 50
        slider.altIncrementValue = 5
        slider.isContinuous = true
        slider.target = self
        slider.action = #selector(slide)
        slider.setAccessibilityLabel("倍速百分比")
        slider.widthAnchor.constraint(equalToConstant: 290).isActive = true
        current.widthAnchor.constraint(equalToConstant: 165).isActive = true
        note.widthAnchor.constraint(equalToConstant: 290).isActive = true
        for (button,n) in [(slower,-5), (faster,5)] {
            button.font = .systemFont(ofSize: 19, weight: .medium)
            button.widthAnchor.constraint(equalToConstant: 54).isActive = true
            button.target = self
            button.action = #selector(step(_:))
            button.tag = n
            button.setAccessibilityLabel(n == 5 ? "加速 0.05 倍" : "减速 0.05 倍")
        }
        separate.setAccessibilityLabel("本书单独记忆倍速")
        separate.target = self
        separate.action = #selector(scope)
        for n: UInt32 in [75,100,110,120,125,130,140,150,175,200,250,300] {
            let b = PresetButton(title:Self.name(n),target:self,action:#selector(selectPreset(_:)),kind:.soft,height:31)
            b.tag = Int(n)
            b.selectionBehind = true
            b.setAccessibilityRole(.radioButton)
            b.inset = 5
            b.widthAnchor.constraint(equalToConstant: 67).isActive = true
            shortcuts.append(b)
        }
    }
    required init?(coder: NSCoder) { return nil }

    private func showEstimate(_ value: UInt32) {
        guard value >= 50, basis > 0, basis < Int64.max/3 else { estimate.stringValue = ""; return }
        let duration = Int64((Double(basis) * 100 / Double(value) / 1000).rounded(.up)) * 1000
        let caption = scopeName + SkipSample.clock(duration)
        estimate.stringValue = caption
        estimate.setAccessibilityLabel(caption)
    }
    private func showDraft(_ value: UInt32) {
        showEstimate(value)
        current.display(value, animate: popup.isShown)
        slider.integerValue = Int(value)
        slower.isEnabled = value > 50
        faster.isEnabled = value < 300
        for b in shortcuts {
            b.selected = b.tag == Int(value)
            b.setAccessibilityValue(b.selected ? 1 : 0)
        }
        presetGrid?.select(shortcuts.first(where: { $0.selected }))
    }

    func refresh() {
        let value = rate
        isEnabled = value.token != 0
        if editing.token != value.token {
            receipt.dismiss()
            wheelTicks = 0
            pending?.cancel()
            pending = nil
            if popup.isShown { dismiss() }
        }
        if value.percent == editing.percent && value.token == editing.token &&
            value.independent == editing.independent && value.standard == editing.standard { return }
        if pending != nil { return }
        editing = value
        title = Self.name(value.percent > 0 ? value.percent : 100)
        selected = value.token != 0 && (value.percent != 100 || value.independent != 0)
        toolTip = (value.independent != 0 ? "本书独立倍速 " : "默认倍速 ") + title + " · 滚轮微调"
        setAccessibilityValue(toolTip ?? title)
        separate.state = value.independent != 0 ? .on : .off
        note.stringValue = value.independent != 0 ?
            "仅调整本书。关闭后恢复默认倍速 " + Self.name(value.standard) :
            "调整后会更新此账号的默认倍速。已单独设置的书不受影响。"
        showDraft(value.percent)
    }

    @objc func open() {
        receipt.dismiss()
        if popup.isShown { dismiss(); return }
        refresh()
        guard editing.token != 0 else { return }
        let row = NSStackView(views:[slower,current,faster])
        // Freeze the reference position while comparing speeds. Editing a
        // different book must not use the transport's duration or position.
        let playing = player.active && (transport || editing.token == player.transportRate.token)
        basis = playing ? max(0,player.transportEnd-player.transportPosition):bookDuration
        scopeName = playing ? (player.queue.track != 0 ? "本集约余 " : "约剩 ") : "全书约 "
        estimate.font = .monospacedDigitSystemFont(ofSize:13,weight:.semibold)
        estimate.textColor = Palette.accent
        estimate.toolTip = "按打开时的位置和所选倍速估算，未扣除片头片尾和静音。"
        showEstimate(UInt32(slider.integerValue))
        let titleRow = NSStackView(views:[label("播放倍速",heading:true),NSView(),estimate])
        titleRow.alignment = .centerY
        titleRow.widthAnchor.constraint(equalToConstant:290).isActive = true
        var views: [NSView] = [titleRow]
        if player.active, player.selectionRate.token != 0, player.selectionRate.token != player.transportRate.token {
            let title = transport ? "正在播放 · " + (player.album?.title ?? "") : "当前专辑 · " + bookTitle
            let context = NSTextField(labelWithString: title)
            context.lineBreakMode = .byTruncatingTail
            context.textColor = Palette.accent
            context.toolTip = context.intrinsicContentSize.width > 290 ? title : nil
            context.widthAnchor.constraint(equalToConstant: 290).isActive = true
            views.append(context)
        }
        let hint = label("本书单独记忆倍速")
        hint.textColor = Palette.ink
        let toggle = NSStackView(views: [hint,NSView(),separate.surface])
        toggle.alignment = .centerY
        toggle.widthAnchor.constraint(equalToConstant: 290).isActive = true
        let grid = GlassChoiceGrid()
        grid.orientation = .vertical
        grid.spacing = 8
        for i in stride(from: 0, to: shortcuts.count, by: 4) {
            let options = NSStackView(views: Array(shortcuts.dropFirst(i).prefix(4)))
            options.spacing = 8
            grid.addArrangedSubview(options)
        }
        presetGrid = grid
        grid.select(shortcuts.first(where: { $0.selected }),animate: false)
        views.append(contentsOf: [row,slider,toggle,grid,separator(),note])
        present(popup, from: foldedAnchor ?? self, views: views)
    }
    func dismiss() { receipt.dismiss(); popup.close() }
    override func viewDidHide() {
        super.viewDidHide()
        receipt.dismiss()
    }
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil { receipt.dismiss() }
    }
    func previewNudge() async {
        let start = rate.percent
        guard let window, start == 150 else { exit(133) }
        nudge(5)
        nudge(5)
        nudge(-5)
        await pending?.value
        guard rate.percent == 155, receipt.superview != nil else { exit(133) }
        await withCheckedContinuation { done in snapshot(window,"speedstep") { done.resume() } }
        nudge(-5)
        await pending?.value
        guard rate.percent == start else { exit(133) }
        receipt.dismiss()
    }
    func preview() async {
        open()
        // Exercise two consecutive choices without changing audio settings.
        showDraft(100)
        try? await Task.sleep(nanoseconds: 65_000_000)
        showDraft(editing.percent)
        await withCheckedContinuation { done in
            snapshot(popup.contentViewController?.view.window, "rate") { done.resume() }
        }
        dismiss()
    }
    override func scrollWheel(with event: NSEvent) {
        guard isEnabled, event.momentumPhase.isEmpty, rate.token != 0 else { return }
        if event.phase == .began { wheelTicks = 0 }
        wheelTicks += event.scrollingDeltaY / (event.hasPreciseScrollingDeltas ? 18 : 1)
        let steps = Int(wheelTicks)
        guard steps != 0 else { return }
        wheelTicks -= CGFloat(steps)
        nudge(steps*5)
    }
    func nudge(_ delta: Int) {
        refresh()
        guard isEnabled, rate.token != 0, !transport || player.active else { return }
        let next = UInt32(min(300,max(50,slider.integerValue + delta)))
        if Int(next) == slider.integerValue {
            if pending == nil, !popup.isShown { receipt.show(rate,on:foldedAnchor ?? self) }
            return
        }
        title = Self.name(next)
        apply(next, delay: true, confirm: true)
    }
    @objc private func scope() {
        apply(UInt32(slider.integerValue), mode: separate.state == .on ? 1 : 2)
    }
    @objc private func slide() {
        let value = UInt32((slider.doubleValue / 5).rounded()) * 5
        apply(value, delay: true)
    }
    @objc private func step(_ sender: NSButton) {
        apply(UInt32(min(300,max(50,slider.integerValue + sender.tag))))
    }
    @objc private func selectPreset(_ sender: NSButton) { apply(UInt32(sender.tag)) }

    private func apply(_ value: UInt32, mode: Int32? = nil, delay: Bool = false, confirm: Bool = false) {
        let token = editing.token
        let action = mode ?? (separate.state == .on ? 1 : (editing.independent == 1 ? 2 : 0))
        showDraft(value)
        pending?.cancel()
        pending = Task { [weak self, player, transport] in
            do {
                if delay { try await Task.sleep(nanoseconds: 115_000_000) }
                try Task.checkCancellation()
                try await player.applyRate(value, mode: action, transport: transport, token: token)
                guard let self, !Task.isCancelled else { return }
                pending = nil
                editing.percent = 0
                refresh()
                changed()
                if confirm, !popup.isShown, rate.token == token {
                    receipt.show(rate,on:foldedAnchor ?? self)
                    NSAccessibility.post(element:self,notification:.valueChanged)
                }
            } catch {
                guard let self, !Task.isCancelled else { return }
                pending = nil
                editing.percent = 0
                refresh()
                note.stringValue = (error as? ShelfError)?.message ?? "未能保存倍速，请重试"
                if (error as? ShelfError)?.signedOut == true { player.likeError(error) }
                else if confirm, !popup.isShown, rate.token == token { receipt.show(rate,on:foldedAnchor ?? self,failed:true) }
            }
        }
    }
}
