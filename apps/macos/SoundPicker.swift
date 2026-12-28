import AppKit

/// One account-wide sound setting, reachable from any transport. Reuse
/// the reader's sound commands without pushing onto the library history.
@MainActor
final class SoundPicker: NSObject, NSPopoverDelegate {
    private unowned let player: PlaybackController
    private weak var anchor: NSButton?
    private let popup = NSPopover()
    private let grid = GlassChoiceGrid()
    private let heading = NSTextField(labelWithString: "")
    private let descriptionLine = NSTextField(labelWithString: "")
    private let fast = GlassSwitch(frame: .zero)
    private lazy var original = DeskButton(title: "恢复原声", target: self, action: #selector(resetSound), kind: .soft, height: 30)
    private var choices: [PanelCommand] = []
    private var buttons: [DeskButton] = []
    private var confirmed: (Int, Bool)?
    private var current = -1
    private var restore = ""
    private var comparison = SoundComparison()
    private var revision: UInt64 = 0
    private var pending: Task<Void,Never>?
    private lazy var stack = makeStack()

    init(_ player: PlaybackController) {
        self.player = player
        super.init()
        popup.delegate = self
        popup.behavior = .transient
        fast.target = self
        fast.action = #selector(setFast)
        fast.setAccessibilityLabel("快节奏")
        fast.setAccessibilityHelp("缩短较长的静音，可与音效一起使用")
        heading.font = .systemFont(ofSize: 17,weight: .semibold)
        heading.textColor = Palette.ink
        heading.lineBreakMode = .byTruncatingTail
        descriptionLine.font = .systemFont(ofSize: 13)
        descriptionLine.lineBreakMode = .byTruncatingTail
        grid.orientation = .vertical
        grid.spacing = 8
        grid.alignment = .leading
    }

    func open(from button: NSButton) {
        if popup.isShown { dismiss(); return }
        anchor = button
        confirmed = nil
        comparison = SoundComparison()
        request("sound")
    }
    func dismiss() {
        revision &+= 1
        anchor = nil
        popup.close()
    }
    func popoverDidClose(_ notification: Notification) {
        revision &+= 1
        anchor = nil
    }

    private func request(_ operation: String, key: String = "", arg: Int64 = 0) {
        // A quick preset change followed by "fast" must save both. Serialize
        // writes even when the user has already dismissed the popover.
        revision &+= 1
        let ticket = revision
        let previous = pending
        let session = player.session
        pending = Task { [weak self, weak player] in
            await previous?.value
            guard let self, let player, player.session == session else { return }
            do {
                if operation == "sound", ticket != revision { return }
                let data = try await player.shelf.panel(operation, key: key, arg: arg)
                let tools = await player.shelf.listeningTools()
                guard player.session == session else { return }
                player.listening = tools
                let values = data.rows.compactMap { $0.actions.first }
                guard data.flags == 69, values.count == data.rows.count,
                      let index = values.firstIndex(where: { $0.tone == "selected" }),
                      let reset = data.actions.first(where: { $0.action == "sound.select" }),
                      let toggle = data.actions.first(where: { $0.action == "sound.fast" })
                else { throw ShelfError(message: "暂时无法读取音效") }
                confirmed = (index, toggle.arg == 0)
                guard ticket == revision, let anchor, anchor.window?.isVisible == true,
                      !anchor.isHiddenOrHasHiddenAncestor else { return }
                if operation == "sound" {
                    restore = reset.key
                    build(values, from: anchor)
                }
                reflect(index, fast: toggle.arg == 0, animate: operation != "sound")
            } catch {
                guard player.session == session else { return }
                if (error as? ShelfError)?.signedOut == true { dismiss(); player.likeError(error); return }
                guard ticket == revision else { return }
                guard let confirmed, popup.isShown else { player.likeError(error); return }
                reflect(confirmed.0, fast: confirmed.1)
                descriptionLine.stringValue = (error as? ShelfError)?.message ?? "音效未保存，请重试"
                descriptionLine.textColor = Palette.danger
                descriptionLine.toolTip = nil
            }
        }
    }

    private func build(_ values: [PanelCommand], from button: NSButton) {
        choices = values
        if buttons.isEmpty {
            for (index,item) in values.enumerated() {
                let option = SoundKey(item,index:index,target:self,action:#selector(selectPreset(_:)),detailed:false)
                option.tag = index
                option.selectionBehind = true
                option.widthAnchor.constraint(equalToConstant: 149).isActive = true
                option.setAccessibilityRole(.radioButton)
                option.setAccessibilityHelp(item.hint ?? "")
                option.toolTip = item.hint
                buttons.append(option)
            }
            for i in stride(from: 0, to: buttons.count, by: 2) {
                let row = NSStackView(views: Array(buttons.dropFirst(i).prefix(2)))
                row.spacing = 8
                grid.addArrangedSubview(row)
            }
        }
        if let confirmed { reflect(confirmed.0, fast: confirmed.1, animate: false) }
        stack.frame.size = NSSize(width: 342, height: stack.fittingSize.height)
        GlassSheet.show(popup, body:stack, from:button)
    }

    private func makeStack() -> NSStackView {
        let symbol = NSImageView()
        symbol.image = Artwork.icon("equalizer", 20)
        symbol.contentTintColor = Palette.accent
        symbol.widthAnchor.constraint(equalToConstant: 20).isActive = true
        let header = NSStackView(views: [symbol,heading,NSView(),original])
        header.spacing = 8
        header.alignment = .centerY
        let title = NSTextField(labelWithString: "快节奏")
        title.textColor = Palette.ink
        title.font = .systemFont(ofSize: 14,weight: .semibold)
        let hint = NSTextField(labelWithString: "缩短较长的静音，可与音效一起使用")
        hint.textColor = Palette.secondary
        hint.font = .systemFont(ofSize: 12)
        let text = NSStackView(views: [title,hint])
        text.orientation = .vertical
        text.spacing = 3
        text.alignment = .leading
        let bottom = NSStackView(views: [text,NSView(),fast.surface])
        bottom.alignment = .centerY
        let rule = PaintedView(Palette.rule)
        rule.heightAnchor.constraint(equalToConstant: 1).isActive = true
        for view: NSView in [header,descriptionLine,rule,bottom] {
            view.widthAnchor.constraint(equalToConstant: 306).isActive = true
        }
        let stack = NSStackView(views: [header,descriptionLine,grid,rule,bottom])
        stack.orientation = .vertical
        stack.spacing = 10
        stack.setCustomSpacing(3, after: header)
        stack.edgeInsets = NSEdgeInsets(top: 16,left: 18,bottom: 17,right: 18)
        stack.alignment = .leading
        return stack
    }

    private func reflect(_ index: Int, fast enabled: Bool, animate: Bool = true) {
        guard buttons.indices.contains(index), choices.indices.contains(index) else { return }
        current = index
        let picked = choices[index]
        heading.stringValue = "音效 · " + picked.label
        descriptionLine.stringValue = picked.hint ?? ""
        descriptionLine.textColor = Palette.secondary
        descriptionLine.toolTip = descriptionLine.intrinsicContentSize.width > descriptionLine.bounds.width &&
            descriptionLine.bounds.width > 0 ? picked.hint : nil
        if confirmed?.0 == index { comparison.reflect(index,in:choices,original:restore) }
        comparison.configure(original,index,in:choices,original:restore)
        fast.state = enabled ? .on : .off
        for option in buttons {
            option.selected = option.tag == index
            option.setAccessibilityValue(option.selected ? 1 : 0)
        }
        grid.select(buttons[index],animate: animate)
    }
    @objc private func selectPreset(_ sender: DeskButton) {
        let index = sender.tag
        guard choices.indices.contains(index), current != index else { return }
        reflect(index, fast: fast.state == .on)
        request("sound.select", key: choices[index].key)
    }
    @objc private func resetSound() {
        guard let index = comparison.destination(current,in: choices,original: restore) else { return }
        selectPreset(buttons[index])
    }
    @objc private func setFast() {
        request("sound.fast",arg: fast.state == .on ? 1:0)
    }

    func preview(from button: NSButton) async {
        guard CommandLine.arguments.contains("--offline-smoke") else { return }
        open(from: button)
        await pending?.value
        guard popup.isShown, buttons.count == 14, let start = confirmed,
              let clear = choices.firstIndex(where: { $0.key == "clear" }) else { exit(125) }
        guard start.0 == 0, clear == 2, grid.step(from:buttons[0],key:125), current == clear else { exit(134) }
        fast.state = .on
        setFast()
        await pending?.value
        guard confirmed?.0 == clear, confirmed?.1 == true, player.listening.fast,
              player.listening.effect == choices[clear].label else { exit(125) }
        await withCheckedContinuation { done in
            snapshot(popup.contentViewController?.view.window, "minisound") { done.resume() }
        }
        resetSound()
        await pending?.value
        guard confirmed?.0 == 0, confirmed?.1 == true,
              player.listening.fast, player.listening.effect.isEmpty else { exit(126) }
        guard comparison.destination(current,in: choices,original: restore) == clear else { exit(162) }
        resetSound()
        await pending?.value
        guard confirmed?.0 == clear, player.listening.fast else { exit(162) }
        selectPreset(buttons[start.0])
        fast.state = start.1 ? .on : .off
        setFast()
        await pending?.value
        guard confirmed?.0 == start.0, confirmed?.1 == start.1 else { exit(126) }
        dismiss()
    }
}
