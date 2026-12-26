import AppKit

@MainActor
final class SyncButton: NSButton {
    private let shelf: Shelf
    private let global: Bool
    private var poll: Task<Void, Never>?
    private var snapshot: ProgressSnapshot?

    init(_ shelf: Shelf, global: Bool) {
        self.shelf = shelf
        self.global = global
        super.init(frame: .zero)
        title = "同步进度"
        bezelStyle = .rounded
        target = self
        action = #selector(clicked)
        setAccessibilityLabel("收听进度同步")
    }

    required init?(coder: NSCoder) { return nil }
    deinit { poll?.cancel() }

    func reset() {
        poll?.cancel()
        poll = nil
        snapshot = nil
        title = "同步进度"
        toolTip = nil
    }

    func useCompactIcon(_ compact: Bool) {
        if compact {
            image = NSImage(systemSymbolName: "arrow.triangle.2.circlepath", accessibilityDescription: "收听进度同步")
            imagePosition = .imageOnly
        } else {
            image = nil
            imagePosition = .noImage
        }
    }

    func monitor() {
        reset()
        poll = Task { [weak self, shelf, global] in
            while !Task.isCancelled {
                do {
                    let info = try await shelf.progress(global: global)
                    try Task.checkCancellation()
                    self?.display(info)
                    try await Task.sleep(nanoseconds: 1_000_000_000)
                } catch { return }
            }
        }
    }

    private func display(_ info: ProgressSnapshot) {
        snapshot = info
        toolTip = info.text
        switch info.state {
        case 1: title = "同步中…"
        case 2: title = "进度暂存 · 重试"
        case 3: title = "处理进度冲突"
        case 4: title = "仅同步历史"
        default: title = info.text
        }
    }

    @objc private func clicked() {
        guard let info = snapshot else { return }
        if info.state == 3, let window {
            let alert = NSAlert()
            alert.messageText = info.text
            let here = timestamp(info.local)
            let there = info.remote < 0 ? "未开始" : timestamp(info.remote)
            alert.informativeText = "本机 \(here)   ·   站点 \(there)\n保留站点位置后，本次会话只补充收听历史。"
            alert.addButton(withTitle: "稍后处理")
            alert.addButton(withTitle: "保留本机")
            alert.addButton(withTitle: "保留站点")
            alert.beginSheetModal(for: window) { [weak self] response in
                if response == .alertSecondButtonReturn { self?.submit(1, token: info.token) }
                if response == .alertThirdButtonReturn { self?.submit(2, token: info.token) }
            }
        } else { submit(0, token: 0) }
    }

    private func submit(_ choice: Int32, token: UInt64) {
        title = "正在核对…"
        Task { [weak self, shelf] in
            do { try await shelf.sync(choice, token: token) }
            catch { self?.title = "进度已变化，请核对" }
        }
    }
}
