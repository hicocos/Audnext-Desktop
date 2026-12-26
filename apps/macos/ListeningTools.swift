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
    field.textColor = heading ? .labelColor : .secondaryLabelColor
    field.preferredMaxLayoutWidth = 290
    return field
}

@MainActor
private func present(_ popup: NSPopover, from button: NSButton, views: [NSView]) {
    let content = NSViewController()
    let stack = NSStackView(views: views)
    stack.orientation = .vertical
    stack.alignment = .leading
    stack.spacing = 13
    stack.edgeInsets = NSEdgeInsets(top: 18, left: 18, bottom: 18, right: 18)
    stack.frame.size = NSSize(width: 328, height: stack.fittingSize.height)
    content.view = stack
    popup.behavior = .transient
    popup.contentViewController = content
    popup.contentSize = stack.frame.size
    popup.show(relativeTo: button.bounds, of: button, preferredEdge: .minY)
}

@MainActor
final class SleepButton: NSButton {
    private let player: PlaybackController
    private let popup = NSPopover()
    private let compact: Bool
    private let minutes = NSTextField(string: "30")
    private let finish = NSButton(checkboxWithTitle: "到时播完本章再停", target: nil, action: nil)
    private let fade = NSPopUpButton(frame: .zero, pullsDown: false)
    private let amount = NSTextField(string: "4")
    private let note = label("")
    private let plan = NSPopUpButton(frame: .zero, pullsDown: false)
    private lazy var extra = NSButton(title: "延长 5 分钟", target: self, action: #selector(extendTimer))
    private lazy var night = NSButton(checkboxWithTitle: "夜间播放器", target: self, action: #selector(switchNight))
    private lazy var ten = NSButton(title: "+10 分", target: self, action: #selector(extendTen))
    private lazy var fifteen = NSButton(title: "+15 分", target: self, action: #selector(extendFifteen))
    private lazy var cancel = NSButton(title: "取消定时", target: self, action: #selector(cancelTimer))

    init(_ controller: PlaybackController, iconOnly: Bool) {
        player = controller
        compact = iconOnly
        super.init(frame: .zero)
        bezelStyle = .rounded
        target = self
        action = #selector(open)
        image = NSImage(systemSymbolName: "timer", accessibilityDescription: "定时关闭")
        imagePosition = iconOnly ? .imageOnly : .imageLeading
        plan.addItems(withTitles: ["本章结束", "听完 2 章", "听完 3 章", "听完 5 章", "听完 10 章"])
        for seconds in [0,5,10,30,60,120] {
            fade.addItem(withTitle: seconds == 0 ? "关闭" : "\(seconds) 秒")
            fade.lastItem?.tag = seconds
        }
        amount.widthAnchor.constraint(equalToConstant: 62).isActive = true
        amount.setAccessibilityLabel("自定义章节数")
        fade.setAccessibilityLabel("定时结束渐弱时长")
        for toggle in [finish, fade] {
            toggle.target = self
            toggle.action = #selector(changeOptions)
        }
        plan.setAccessibilityLabel("按章定时")
        minutes.setAccessibilityLabel("自定义分钟数")
        minutes.widthAnchor.constraint(equalToConstant: 62).isActive = true
        refresh()
    }
    required init?(coder: NSCoder) { return nil }

    func dismiss() { popup.close() }

    func refresh() {
        let s = player.sleep
        let text = sleepLabel(s, track: player.queue.track != 0)
        title = compact ? "" : (text.isEmpty ? "定时关闭" : text)
        toolTip = text.isEmpty ? "定时关闭" : "定时关闭 · \(text)"
        setAccessibilityLabel(toolTip ?? "定时关闭")
        contentTintColor = s.mode == 1 || s.mode == 2 ? .controlAccentColor : nil
        if popup.isShown {
            if !player.active { dismiss(); return }
            updateNote()
        }
    }

    private func updateNote() {
        let s = player.sleep
        let text = sleepLabel(s, track: player.queue.track != 0)
        switch s.mode {
        case 1: note.stringValue = "剩余 \(text)" + (s.finish_chapter == 1 ? " · 到时播完本章" : "")
        case 2 where s.end_ms < 0: note.stringValue = "\(text) · 按队列顺序播放后暂停"
        case 2: note.stringValue = "\(text) · 在 \(timestamp(s.end_ms)) 暂停"
        case 3: note.stringValue = "定时结束，已暂停"
        default: note.stringValue = "按实际时间倒计时，暂停时也计时。"
        }
        if player.segment.current != 0 { note.stringValue += " 设置按章定时将结束复听。" }
        extra.title = s.mode == 2 ? (player.queue.track != 0 ? "再听一集" : "再听一章") : "+5 分"
        ten.isHidden = s.mode != 1
        fifteen.isHidden = s.mode != 1
        extra.isEnabled = s.mode == 1 || (s.mode == 2 && (player.queue.track != 0 ? player.queue.can_extend == 1 : s.end_ms < player.status.duration))
        cancel.isEnabled = s.mode == 1 || s.mode == 2
    }

    @objc func open() {
        guard player.active else { return }
        if popup.isShown { dismiss(); return }
        let s = player.sleep
        let options = player.timerOptions
        minutes.stringValue = String(options.minutes)
        amount.stringValue = String(options.chapters)
        night.state = options.night == 1 ? .on : .off
        let unit = player.queue.track != 0 ? "集" : "章"
        for (i,n) in [1,2,3,5,10].enumerated() {
            plan.item(at: i)?.title = i == 0 ? "本\(unit)结束" : "听完 \(n) \(unit)"
        }
        finish.title = "到时播完本\(unit)再停"
        finish.state = s.finish_chapter == 1 ? .on : .off
        fade.selectItem(withTag: Int(s.fade_seconds))
        updateNote()
        let presets = [15, 30, 60].map { n -> NSButton in
            let b = NSButton(title: "\(n) 分钟", target: self, action: #selector(preset(_:)))
            b.tag = n
            return b
        }
        let start = NSButton(title: "开始定时", target: self, action: #selector(custom))
        let chapters = NSButton(title: "按\(unit)定时", target: self, action: #selector(byChapter))
        let customCount = NSButton(title: "自定义\(unit)数", target: self, action: #selector(countChapters))
        let heading = NSStackView(views: [label("定时关闭", heading: true), night])
        heading.spacing = 36
        let extensions = NSStackView(views: [extra, ten, fifteen, cancel])
        extensions.spacing = 4
        present(popup, from: self, views: [heading, note, NSStackView(views: presets),
            NSStackView(views: [minutes, label("分钟"), start]), finish,
            NSStackView(views: [label("结束时渐弱"),fade]),
            NSStackView(views: [plan, chapters]), NSStackView(views: [amount,label(unit),customCount]),
            extensions])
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
                note.stringValue = "无法保存夜间播放器设置"
            }
        }
    }
    @objc private func extendTen() { submit(3,600) }
    @objc private func extendFifteen() { submit(3,900) }
    @objc private func changeOptions() {
        let complete = finish.state == .on
        let seconds = UInt32(fade.selectedItem?.tag ?? 0)
        Task {
            do {
                try await player.schedule(5, finish: complete, fade: seconds)
                refresh()
            } catch { note.stringValue = (error as? ShelfError)?.message ?? "无法更新定时选项" }
        }
    }
    @objc private func preset(_ sender: NSButton) { submit(1, UInt32(sender.tag) * 60) }
    @objc private func custom() {
        guard let value = UInt32(minutes.stringValue), (1...360).contains(value) else {
            minutes.selectText(nil)
            minutes.toolTip = "请输入 1–360 分钟的整数"
            NSSound.beep()
            return
        }
        submit(1, value * 60)
    }
    @objc private func countChapters() {
        guard let count = UInt32(amount.stringValue), (1...999).contains(count) else {
            amount.selectText(nil)
            amount.toolTip = "请输入 1–999 的整数"
            NSSound.beep()
            return
        }
        submit(2,count)
    }
    @objc private func byChapter() { submit(2, [1, 2, 3, 5, 10][plan.indexOfSelectedItem]) }
    @objc private func extendTimer() { submit(player.sleep.mode == 2 ? 4 : 3, 300) }
    @objc private func cancelTimer() { submit(0, 0) }

    private func submit(_ mode: Int32, _ value: UInt32) {
        let complete = finish.state == .on
        let seconds = UInt32(fade.selectedItem?.tag ?? 0)
        Task {
            do {
                try await player.schedule(mode, value: value, finish: complete, fade: seconds)
                refresh()
                dismiss()
            } catch { dismiss(); NSSound.beep() }
        }
    }

    func checkTimer() async {
        guard isEnabled, player.active else { exit(80) }
        popup.animates = false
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
final class SkipButton: NSButton {
    private let shelf: Shelf
    private let offline: Bool
    private let token: UUID
    private var monitor: Task<Void, Never>?
    private var rule: AudSkip
    private let popup = NSPopover()
    private let intro = NSTextField()
    private let outro = NSTextField()
    private let note = label("")
    private lazy var save = NSButton(title: "保存", target: self, action: #selector(commit))

    init(_ shelf: Shelf, album: Album, offline: Bool) {
        self.shelf = shelf
        token = album.token
        rule = album.rule
        self.offline = offline
        super.init(frame: .zero)
        target = self
        action = #selector(open)
        bezelStyle = .rounded
        image = NSImage(systemSymbolName: "forward.end", accessibilityDescription: nil)
        imagePosition = .imageLeading
        isHidden = rule.state < 0
        for (field, name) in [(intro, "片头秒数"), (outro, "片尾秒数")] {
            field.widthAnchor.constraint(equalToConstant: 90).isActive = true
            field.setAccessibilityLabel(name)
        }
        note.widthAnchor.constraint(equalToConstant: 290).isActive = true
        note.heightAnchor.constraint(greaterThanOrEqualToConstant: 36).isActive = true
        update()
        monitorPending()
    }
    required init?(coder: NSCoder) { return nil }

    private func monitorPending() {
        monitor?.cancel()
        guard rule.state == 1, !offline else { return }
        monitor = Task { [weak self, shelf, token] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 1_000_000_000)
                guard !Task.isCancelled, let value = await shelf.currentRule(token),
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

    private func update() {
        intro.stringValue = String(rule.intro)
        outro.stringValue = String(rule.outro)
        title = rule.intro + rule.outro == 0 ? "片头片尾" : "片头 \(rule.intro)s · 片尾 \(rule.outro)s"
        note.textColor = .secondaryLabelColor
        switch rule.state {
        case 1: note.stringValue = "已保存到本机，联网后自动同步。"; title += " · 待同步"
        case 2:
            note.stringValue = "其他设备已修改，已载入站点设置。请核对后重新保存。"
            note.textColor = .systemOrange
            title = "片头片尾 · 待确认"
        case 3: note.stringValue = "站点暂不支持同步，此设置仅在本机生效。"; title += " · 本机"
        default: note.stringValue = offline ? "离线修改会在登录原账号后同步。" : "仅作用于此专辑，随账号同步。"
        }
        toolTip = note.stringValue
    }

    func dismiss() { popup.close() }

    @objc func open() {
        if popup.isShown { dismiss(); return }
        update()
        let clear = NSButton(title: "全部清零", target: self, action: #selector(resetRule))
        save.bezelColor = .controlAccentColor
        present(popup, from: self, views: [label("跳过片头片尾", heading: true), note,
            NSStackView(views: [label("每章片头"), intro, label("秒")]),
            NSStackView(views: [label("每章片尾"), outro, label("秒")]),
            label("每项可设 0–180 秒，0 为关闭。过短的章节会完整播放。"),
            NSStackView(views: [clear, save])])
    }

    @objc private func resetRule() { intro.stringValue = "0"; outro.stringValue = "0" }
    @objc private func commit() {
        guard let a = UInt32(intro.stringValue), let b = UInt32(outro.stringValue), a <= 180, b <= 180 else {
            note.textColor = .systemOrange
            note.stringValue = "请输入 0 至 180 的整数秒"
            return
        }
        save.isEnabled = false
        Task {
            defer { save.isEnabled = true }
            do {
                rule = try await shelf.setRule(token, revision: rule.revision, intro: a, outro: b)
                update()
                monitorPending()
                if rule.state != 2 { dismiss() }
            } catch { note.stringValue = (error as? ShelfError)?.message ?? "设置保存失败" }
        }
    }

    func checkRule() async {
        guard isEnabled, !isHidden else { exit(82) }
        popup.animates = false
        open()
        intro.stringValue = "1"
        outro.stringValue = "1"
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
final class VolumeButton: NSButton {
    private let player: PlaybackController
    private let popup = NSPopover()
    private let slider = NSSlider()
    private let current = label("")
    private lazy var mute = NSButton(title: "静音", target: self, action: #selector(toggleMute))
    private lazy var device = NSButton(title: "音频输出…", target: self, action: #selector(output))

    init(_ player: PlaybackController) {
        self.player = player
        super.init(frame: .zero)
        bezelStyle = .rounded
        target = self
        action = #selector(open)
        imagePosition = .imageOnly
        slider.widthAnchor.constraint(equalToConstant: 285).isActive = true
        slider.minValue = 0
        slider.maxValue = 100
        slider.isContinuous = false
        slider.target = self
        slider.action = #selector(change)
        slider.setAccessibilityLabel("应用音量")
        refresh()
    }
    required init?(coder: NSCoder) { return nil }
    func refresh() {
        let value = player.volume
        let muted = value.muted == 1 || value.percent == 0
        let symbol = value.disconnected == 1 ? "exclamationmark.triangle" : muted ? "speaker.slash.fill" :
            (value.percent > 60 ? "speaker.wave.3.fill" : "speaker.wave.1.fill")
        image = NSImage(systemSymbolName: symbol, accessibilityDescription: "音量和输出设备")
        toolTip = value.disconnected == 1 ? "音频设备已断开" : "应用音量 · \(value.percent)%"
        setAccessibilityLabel(toolTip ?? "音量和输出设备")
        current.stringValue = value.disconnected == 1 ? "输出设备已断开，已暂停" :
            "音量 \(value.percent)%" + (muted ? "  ·  已静音" : "")
        mute.title = muted ? "取消静音" : "静音"
    }
    @objc func open() {
        if popup.isShown { dismiss(); return }
        refresh()
        slider.integerValue = Int(player.volume.percent)
        present(popup, from: self, views: [label("音量与设备", heading: true), current,
            slider, NSStackView(views: [mute, device]), label("只调节 Audnext，不改变系统音量。")])
    }
    func dismiss() { popup.close() }
    func preview() async {
        popup.animates = false
        open()
        await withCheckedContinuation { done in
            snapshot(popup.contentViewController?.view.window, "volume") { done.resume() }
        }
        dismiss()
    }
    @objc private func output() { dismiss(); player.tools("output") }
    @objc private func change() { apply(UInt32(slider.integerValue), false) }
    @objc private func toggleMute() {
        let v = player.volume
        apply(v.percent == 0 ? 50 : v.percent, v.muted == 0 && v.percent > 0)
    }
    private func apply(_ percent: UInt32, _ muted: Bool) {
        Task {
            do {
                try await player.setVolume(percent, muted: muted)
                slider.integerValue = Int(player.volume.percent)
                refresh()
            } catch { current.stringValue = (error as? ShelfError)?.message ?? "无法调节音量" }
        }
    }
}

@MainActor
final class RepeatButton: NSButton {
    private let player: PlaybackController
    private let popup = NSPopover()
    private let a = NSTextField()
    private let b = NSTextField()
    private let times = NSPopUpButton(frame: .zero, pullsDown: false)
    private let note = label("")
    private lazy var end = NSButton(title: "结束复听", target: self, action: #selector(cancelRepeat))
    private let presets: [UInt32] = [2,3,5,10,0]

    init(_ controller: PlaybackController) {
        player = controller
        super.init(frame: .zero)
        bezelStyle = .rounded
        target = self
        action = #selector(open)
        image = NSImage(systemSymbolName: "repeat", accessibilityDescription: "片段复听")
        imagePosition = .imageOnly
        times.addItems(withTitles: ["2 遍","3 遍","5 遍","10 遍","循环"])
        for (field, name) in [(a, "起点 A"),(b, "终点 B")] {
            field.widthAnchor.constraint(equalToConstant: 124).isActive = true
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
        contentTintColor = s.current == 0 ? nil : .controlAccentColor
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
        let start = NSButton(title: "开始复听", target: self, action: #selector(begin))
        start.bezelColor = .controlAccentColor
        present(popup, from: self, views: [
            label("片段复听", heading: true),
            NSStackView(views: [NSButton(title: "本章", target: self, action: #selector(wholeChapter)),
                                NSButton(title: "刚才 30 秒", target: self, action: #selector(lastThirty))]),
            NSStackView(views: [label("起点 A"), a, NSButton(title: "用当前", target: self, action: #selector(hereA))]),
            NSStackView(views: [label("终点 B"), b, NSButton(title: "用当前", target: self, action: #selector(hereB))]),
            NSStackView(views: [label("播放次数"), times]), note, NSStackView(views: [start, end])])
    }
    func preview() async {
        popup.animates = false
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
final class RateButton: NSButton {
    private let player: PlaybackController
    private let transport: Bool
    private let popup = NSPopover()
    private let slider = NSSlider()
    private let current = label("")
    private let note = label("")
    private var shortcuts: [NSButton] = []
    private let slower = NSButton(title: "−", target: nil, action: nil)
    private let faster = NSButton(title: "+", target: nil, action: nil)
    private let separate = NSButton(checkboxWithTitle: "本书单独记忆倍速", target: nil, action: nil)
    private var editing = AudRate()
    private var pending: Task<Void,Never>?
    var changed: () -> Void = {}
    private var rate: AudRate { transport ? player.transportRate : player.selectionRate }
    private static func name(_ n: UInt32) -> String { String(format: "%g×", Double(n) / 100) }

    init(_ player: PlaybackController, transport: Bool) {
        self.player = player
        self.transport = transport
        super.init(frame: .zero)
        bezelStyle = .rounded
        title = "1×"
        target = self
        action = #selector(open)
        setAccessibilityLabel("播放倍速")
        slider.minValue = 50
        slider.maxValue = 300
        slider.altIncrementValue = 5
        slider.isContinuous = true
        slider.target = self
        slider.action = #selector(slide)
        slider.setAccessibilityLabel("倍速百分比")
        slider.widthAnchor.constraint(equalToConstant: 290).isActive = true
        current.alignment = .center
        current.textColor = .labelColor
        current.font = .monospacedDigitSystemFont(ofSize: 26, weight: .semibold)
        current.widthAnchor.constraint(equalToConstant: 165).isActive = true
        note.widthAnchor.constraint(equalToConstant: 290).isActive = true
        for (button,n) in [(slower,-5), (faster,5)] {
            button.controlSize = .large
            button.widthAnchor.constraint(equalToConstant: 54).isActive = true
            button.target = self
            button.action = #selector(step(_:))
            button.tag = n
            button.setAccessibilityLabel(n == 5 ? "加速 0.05 倍" : "减速 0.05 倍")
        }
        separate.target = self
        separate.action = #selector(scope)
        for n: UInt32 in [75,100,125,150,200,300] {
            let b = NSButton(title: Self.name(n), target: self, action: #selector(selectPreset(_:)))
            b.tag = Int(n)
            b.widthAnchor.constraint(equalToConstant: 91).isActive = true
            shortcuts.append(b)
        }
    }
    required init?(coder: NSCoder) { return nil }

    private func showDraft(_ value: UInt32) {
        current.stringValue = Self.name(value)
        slider.integerValue = Int(value)
        slower.isEnabled = value > 50
        faster.isEnabled = value < 300
        for b in shortcuts { b.bezelColor = b.tag == Int(value) ? .controlAccentColor : nil }
    }

    func refresh() {
        let value = rate
        isEnabled = value.token != 0
        if editing.token != value.token {
            pending?.cancel()
            pending = nil
            if popup.isShown { dismiss() }
        }
        if value.percent == editing.percent && value.token == editing.token &&
            value.independent == editing.independent && value.standard == editing.standard { return }
        if pending != nil { return }
        editing = value
        title = Self.name(value.percent > 0 ? value.percent : 100)
        contentTintColor = value.independent != 0 ? .controlAccentColor : nil
        toolTip = (value.independent != 0 ? "本书独立倍速 " : "默认倍速 ") + title
        setAccessibilityValue(toolTip ?? title)
        separate.state = value.independent != 0 ? .on : .off
        note.stringValue = value.independent != 0 ?
            "仅调整本书。关闭后恢复默认倍速 " + Self.name(value.standard) :
            "调整后会更新此账号的默认倍速。已单独设置的书不受影响。"
        showDraft(value.percent)
    }

    @objc private func open() {
        if popup.isShown { dismiss(); return }
        refresh()
        guard editing.token != 0 else { return }
        let row = NSStackView(views:[slower,current,faster])
        let first = NSStackView(views: Array(shortcuts.prefix(3)))
        let last = NSStackView(views: Array(shortcuts.suffix(3)))
        present(popup, from: self, views: [label("播放倍速",heading:true), row, slider, first,last,separate,note])
    }
    func dismiss() { popup.close() }
    func preview() async {
        popup.animates = false
        open()
        await withCheckedContinuation { done in
            snapshot(popup.contentViewController?.view.window, "rate") { done.resume() }
        }
        dismiss()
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

    private func apply(_ value: UInt32, mode: Int32? = nil, delay: Bool = false) {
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
            } catch {
                guard let self, !Task.isCancelled else { return }
                pending = nil
                editing.percent = 0
                refresh()
                note.stringValue = (error as? ShelfError)?.message ?? "未能保存倍速，请重试"
                if (error as? ShelfError)?.signedOut == true { player.likeError(error) }
            }
        }
    }
}
