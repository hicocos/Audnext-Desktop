import AppKit

func sleepLabel(_ value: AudSleep) -> String {
    switch value.mode {
    case 1:
        let seconds = Int(value.seconds)
        return seconds >= 3600 ? timestamp(Int64(seconds) * 1000)
            : String(format: "%02d:%02d", seconds / 60, seconds % 60)
    case 2: return value.chapters <= 1 ? "本章结束" : "剩 \(value.chapters) 章"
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
    private let fade = NSButton(checkboxWithTitle: "最后 5 秒渐弱", target: nil, action: nil)
    private let note = label("")
    private let plan = NSPopUpButton(frame: .zero, pullsDown: false)
    private lazy var extra = NSButton(title: "延长 5 分钟", target: self, action: #selector(extendTimer))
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
        let text = sleepLabel(s)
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
        let text = sleepLabel(s)
        switch s.mode {
        case 1: note.stringValue = "剩余 \(text)" + (s.finish_chapter == 1 ? " · 到时播完本章" : "")
        case 2: note.stringValue = "\(text) · 在 \(timestamp(s.end_ms)) 暂停"
        case 3: note.stringValue = "定时结束，已暂停"
        default: note.stringValue = "按实际时间倒计时，暂停时也计时。"
        }
        extra.title = s.mode == 2 ? "再听一章" : "延长 5 分钟"
        extra.isEnabled = s.mode == 1 || (s.mode == 2 && s.end_ms < player.status.duration)
        cancel.isEnabled = s.mode == 1 || s.mode == 2
    }

    @objc func open() {
        guard player.active else { return }
        if popup.isShown { dismiss(); return }
        let s = player.sleep
        finish.state = s.finish_chapter == 1 ? .on : .off
        fade.state = s.fade_seconds > 0 ? .on : .off
        updateNote()
        let presets = [15, 30, 60].map { n -> NSButton in
            let b = NSButton(title: "\(n) 分钟", target: self, action: #selector(preset(_:)))
            b.tag = n
            return b
        }
        let start = NSButton(title: "开始定时", target: self, action: #selector(custom))
        let chapters = NSButton(title: "按章定时", target: self, action: #selector(byChapter))
        present(popup, from: self, views: [label("定时关闭", heading: true), note, NSStackView(views: presets),
            NSStackView(views: [minutes, label("分钟"), start]), finish, fade,
            NSStackView(views: [plan, chapters]), NSStackView(views: [extra, cancel])])
    }

    @objc private func changeOptions() {
        let complete = finish.state == .on
        let seconds: UInt32 = fade.state == .on ? 5 : 0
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
    @objc private func byChapter() { submit(2, [1, 2, 3, 5, 10][plan.indexOfSelectedItem]) }
    @objc private func extendTimer() { submit(player.sleep.mode == 2 ? 4 : 3, 300) }
    @objc private func cancelTimer() { submit(0, 0) }

    private func submit(_ mode: Int32, _ value: UInt32) {
        let complete = finish.state == .on
        let seconds: UInt32 = fade.state == .on ? 5 : 0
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
        fade.state = .on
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
