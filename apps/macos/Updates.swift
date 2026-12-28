import AppKit
import CoreServices

private final class UpdateSurface: NSStackView {
    override func draw(_ dirtyRect: NSRect) {
        Palette.paper.setFill()
        NSBezierPath(rect: dirtyRect).fill()
        super.draw(dirtyRect)
    }
}

/// A process-wide release panel, independent of the shelf actor and site login.
@MainActor
final class DesktopUpdates: NSObject {
    private struct State: Decodable {
        let revision: UInt64
        let current, latest, notes, error, phase, file: String
        let automatic, prompt: Bool
        let checked, size, percent: Int
        var checking: Bool { phase == "checking" }
        var downloading: Bool { phase == "downloading" }
        var verifying: Bool { phase == "verifying" }
        var ready: Bool { phase == "ready" }
        var busy: Bool { checking || downloading || verifying }
    }

    private weak var host: NSWindow?
    private var state: State?
    private var observer: Task<Void, Never>?
    private let preview = CommandLine.arguments.contains("--update-smoke")
    private let accessory = NSTitlebarAccessoryViewController()
    private lazy var badge = DeskButton(title: "查看更新", target: self, action: #selector(review),
                                        kind: .soft, glyph: "download", height: 25, size: 12)
    private lazy var panel = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 452, height: 395),
                                     styleMask: [.titled, .closable], backing: .buffered, defer: false)
    private let layout = UpdateSurface()
    private let heading = NSTextField(labelWithString: "Audnext Desktop")
    private let version = NSTextField(labelWithString: "")
    private let summary = NSTextField(wrappingLabelWithString: "")
    private let status = NSTextField(wrappingLabelWithString: "")
    private let failure = NSTextField(wrappingLabelWithString: "")
    private let progress = NSProgressIndicator()
    private let changes = PanelCard()
    private lazy var main = DeskButton(title: "检查更新", target: self, action: #selector(primary),
                                       kind: .primary, height: 40, size: 14)
    private lazy var automatic = NSButton(checkboxWithTitle: "自动检查新版本", target: self, action: #selector(toggle))
    private lazy var later = DeskButton(title: "24 小时后提醒", target: self, action: #selector(snooze),
                                        kind: .plain, height: 28, size: 12)
    private lazy var check = DeskButton(title: "重新检查", target: self, action: #selector(manual),
                                        kind: .link, height: 28, size: 12)
    private var loaded = false
    var changed: (Bool) -> Void = { _ in }

    func start(_ window: NSWindow) {
        host = window
        badge.frame = NSRect(x: 0, y: 0, width: 158, height: 25)
        badge.iconSize = 14
        accessory.layoutAttribute = .right
        accessory.view = badge
        aud_update_command(AUD_UPDATE_START, 0)
        observer = Task { [weak self] in
            while !Task.isCancelled {
                self?.poll()
                let active = self?.state?.busy != false || self?.panel.isVisible == true || self?.preview == true
                try? await Task.sleep(nanoseconds: active ? 160_000_000 : 1_100_000_000)
            }
        }
    }

    private func configure() {
        loaded = true
        panel.title = "Audnext · 版本更新"
        panel.isReleasedWhenClosed = false
        panel.backgroundColor = Palette.paper
        panel.contentView = layout
        layout.orientation = .vertical
        layout.alignment = .leading
        layout.spacing = 12
        layout.edgeInsets = NSEdgeInsets(top: 22, left: 24, bottom: 20, right: 24)
        func row(_ view: NSView) {
            layout.addArrangedSubview(view)
            view.widthAnchor.constraint(equalToConstant: 404).isActive = true
        }
        let logo = NSImageView(image: NSApp.applicationIconImage)
        logo.imageScaling = .scaleProportionallyUpOrDown
        logo.widthAnchor.constraint(equalToConstant: 52).isActive = true
        logo.heightAnchor.constraint(equalToConstant: 52).isActive = true
        heading.font = .systemFont(ofSize: 21, weight: .semibold)
        heading.textColor = Palette.ink
        version.textColor = Palette.secondary
        version.font = .systemFont(ofSize: 13)
        let titles = NSStackView(views: [heading, version])
        titles.orientation = .vertical
        titles.alignment = .leading
        titles.spacing = 4
        let header = NSStackView(views: [logo, titles, NSView()])
        header.spacing = 12
        row(header)
        let name = NSTextField(labelWithString: "本次更新")
        name.textColor = Palette.accent
        name.font = .systemFont(ofSize: 13, weight: .semibold)
        changes.orientation = .vertical
        changes.alignment = .leading
        changes.edgeInsets = NSEdgeInsets(top: 14, left: 16, bottom: 14, right: 16)
        changes.addArrangedSubview(name)
        changes.addArrangedSubview(summary)
        summary.textColor = Palette.ink
        summary.font = .systemFont(ofSize: 14)
        summary.preferredMaxLayoutWidth = 372
        summary.maximumNumberOfLines = 7
        summary.isSelectable = true
        summary.widthAnchor.constraint(equalToConstant: 372).isActive = true
        row(changes)
        progress.style = .bar
        progress.minValue = 0
        progress.maxValue = 100
        progress.setAccessibilityLabel("更新进度")
        row(progress)
        status.textColor = Palette.secondary
        failure.textColor = Palette.danger
        for text in [status, failure] {
            text.font = .systemFont(ofSize: 13)
            text.preferredMaxLayoutWidth = 404
            row(text)
        }
        row(main)
        row(automatic)
        let privacy = NSTextField(wrappingLabelWithString: "启动时检查，此后每 6 小时最多一次。仅连接 GitHub，不会发送站点或账号信息。")
        privacy.textColor = Palette.secondary
        privacy.font = .systemFont(ofSize: 12)
        privacy.preferredMaxLayoutWidth = 404
        row(privacy)
        let link = DeskButton(title: "GitHub 发布页 ↗", target: self, action: #selector(releases),
                              kind: .link, height: 28, size: 12)
        row(NSStackView(views: [check, later, NSView(), link]))
        main.isEnabled = false
    }

    func show(checkNow: Bool = true) {
        if !loaded { configure() }
        panel.appearance = host?.appearance
        if let state { render(state) }
        if !panel.isVisible { panel.center() }
        panel.makeKeyAndOrderFront(nil)
        if checkNow && state?.busy != true { manual() }
    }

    private func send(_ operation: UInt32) {
        if aud_update_command(operation, state?.revision ?? 0) == 0 {
            failure.stringValue = "更新服务暂不可用，请打开发布页"
            failure.isHidden = false
        }
    }

    @objc private func primary() {
        guard let value = state else { return }
        if value.downloading { send(AUD_UPDATE_CANCEL) }
        else if value.ready { send(AUD_UPDATE_OPEN) }
        else if value.size > 0 { send(AUD_UPDATE_DOWNLOAD) }
        else { manual() }
    }

    @objc private func manual() { send(AUD_UPDATE_CHECK) }
    @objc private func review() { show(checkNow: false) }
    @objc private func toggle() { send(automatic.state == .on ? AUD_UPDATE_ENABLE : AUD_UPDATE_DISABLE) }
    @objc private func snooze() {
        send(AUD_UPDATE_SNOOZE)
        panel.orderOut(nil)
    }
    @objc private func releases() {
        if let url = URL(string: "https://github.com/hicocos/Audnext-Desktop/releases/latest") {
            NSWorkspace.shared.open(url)
        }
    }

    private func poll() {
        guard let raw = aud_update_snapshot(state?.revision ?? 0) else { return }
        defer { aud_update_snapshot_free(raw) }
        guard let value = try? JSONDecoder().decode(State.self, from: Data(String(cString: raw).utf8)) else {
            failure.stringValue = "无法读取更新信息"
            failure.isHidden = false
            return
        }
        let completed = state?.downloading == true && !value.downloading && value.ready
        state = value
        let visible = value.prompt || value.downloading || completed
        changed(visible)
        if let window = host {
            if visible {
                badge.title = value.downloading ? "正在下载 \(value.percent)%" :
                    (value.ready ? "更新包已下载" : "新版本 \(value.latest)")
                if !window.titlebarAccessoryViewControllers.contains(accessory) {
                    window.addTitlebarAccessoryViewController(accessory)
                }
            } else if let index = window.titlebarAccessoryViewControllers.firstIndex(of: accessory) {
                window.removeTitlebarAccessoryViewController(at: index)
            }
        }
        if panel.isVisible { render(value) }
        if preview {
            if value.prompt && value.revision == 1 {
                review()
                guard main.isEnabled, !changes.isHidden, !later.isHidden else { exit(235) }
                snapshot(panel, "update") { [weak self] in self?.snooze() }
            } else if !value.prompt && value.revision == 2 { exit(EXIT_SUCCESS) }
            else { exit(234) }
        } else if !value.file.isEmpty && panel.isVisible {
            // Preserve the download origin when the user opens the ZIP with
            // Archive Utility. macOS still decides whether to run the app.
            var archive = URL(fileURLWithPath: value.file)
            var metadata = URLResourceValues()
            metadata.quarantineProperties = [
                kLSQuarantineTypeKey as String: kLSQuarantineTypeWebDownload as String,
                kLSQuarantineOriginURLKey as String: URL(string: "https://github.com/hicocos/Audnext-Desktop/releases")!
            ]
            do {
                try archive.setResourceValues(metadata)
                NSWorkspace.shared.activateFileViewerSelecting([archive])
            } catch {
                failure.stringValue = "未能保存下载来源，请从 GitHub 发布页下载。"
                failure.isHidden = false
            }
        }
    }

    private func render(_ value: State) {
        let newer = !value.latest.isEmpty
        if value.checking { heading.stringValue = "正在检查更新…" }
        else if newer { heading.stringValue = "发现新版本 \(value.latest)" }
        else if !value.error.isEmpty { heading.stringValue = "暂时无法检查更新" }
        else { heading.stringValue = value.checked > 0 ? "已是最新版本" : "Audnext Desktop" }
        let size = value.size > 0 ? String(format:"  ·  %.1f MB",Double(value.size) / 1048576) : ""
        var detail = "当前版本 \(value.current)  ·  Apple Silicon\(size)"
        if value.checked > 0 && !newer && !value.checking {
            let date = Date(timeIntervalSince1970: TimeInterval(value.checked))
            detail += "  ·  上次检查 " + date.formatted(.dateTime.month(.twoDigits).day(.twoDigits).hour().minute())
        }
        version.stringValue = detail
        summary.stringValue = value.notes
        changes.isHidden = value.checking || value.notes.isEmpty
        failure.stringValue = value.error
        failure.isHidden = value.error.isEmpty
        check.isHidden = !newer
        check.isEnabled = !value.busy
        later.isHidden = value.busy || !newer || !value.automatic
        automatic.state = value.automatic ? .on : .off
        automatic.isEnabled = !value.busy
        progress.isHidden = !value.busy
        progress.isIndeterminate = value.checking || value.verifying
        if progress.isIndeterminate { progress.startAnimation(nil) }
        else { progress.stopAnimation(nil); progress.doubleValue = Double(value.percent) }
        main.isEnabled = !value.checking && !value.verifying
        if value.checking || value.verifying {
            status.stringValue = value.checking ? "正在获取 GitHub 最新正式版信息…" : "正在重新核对文件大小和 SHA-256…"
            main.title = value.checking ? "检查中…" : "校验中…"
        } else if value.downloading {
            status.stringValue = "正在下载 \(value.percent)%  ·  可以关闭此窗口，继续收听。"
            main.title = "取消下载"
        } else if value.ready {
            status.stringValue = "校验后在 Finder 中显示 ZIP。解压后退出旧版，将 Audnext 拖入「应用程序」并选择替换。"
            main.title = "在 Finder 中显示"
        } else if newer && value.size > 0 {
            status.stringValue = "下载后会自动校验。替换应用时，已有的书签、设置和本机下载都会保留。"
            main.title = value.error.isEmpty ? "下载更新" : "重新下载"
        } else {
            status.stringValue = newer ? "此版本暂未提供 Mac 更新包，请查看发布页。" :
                (value.error.isEmpty ? "可在这里检查 Audnext 的桌面正式版。" : "请稍后重试或前往发布页。")
            main.title = value.error.isEmpty ? "检查更新" : "重新检查"
        }
        layout.layoutSubtreeIfNeeded()
        panel.setContentSize(NSSize(width: 452, height: max(250, layout.fittingSize.height)))
    }
}
