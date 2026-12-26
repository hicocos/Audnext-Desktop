import AppKit

@main
@MainActor
enum Audnext {
    static func main() {
        let started = DispatchTime.now()
        if CommandLine.arguments.contains("--smoke") {
            Task.detached {
                do {
                    try await smokeTest()
                    exit(EXIT_SUCCESS)
                } catch {
                    print("Shelf smoke failed: \(error)")
                    exit(EXIT_FAILURE)
                }
            }
            dispatchMain()
        }
        let app = NSApplication.shared
        let delegate = ShelfWindow()
        if CommandLine.arguments.contains("--measure-startup") || CommandLine.arguments.contains("--ui-smoke") {
            delegate.launchTime = started
        }
        app.setActivationPolicy(.regular)
        app.delegate = delegate
        withExtendedLifetime(delegate) { app.run() }
    }
}

@MainActor
final class ShelfWindow: NSObject, NSApplicationDelegate, NSSearchFieldDelegate,
                         NSTableViewDataSource, NSTableViewDelegate {
    var launchTime: DispatchTime?
    private let shelf = Shelf()
    private let verifyUI = CommandLine.arguments.contains("--ui-smoke")
    private var request: Task<Void, Never>?
    private var books: [Book] = []
    private var pageIndex: UInt32 = 0
    private var demo = false
    private var transitioning = false
    private let verifySite = CommandLine.arguments.contains("--site-smoke")
    private var checkStep = 0

    private var panel: AlbumPanel?
    private lazy var syncButton = SyncButton(shelf, global: true)
    private var thumbnails: [String: NSImage] = [:]
    private var images: [String: Task<Void, Never>] = [:]
    private lazy var details = NSButton(title: "专辑详情", target: self, action: #selector(openAlbum))
    private let loginView = NSView()
    private let browser = NSView()
    private let site = NSTextField()
    private let user = NSTextField()
    private let password = NSSecureTextField()
    private let notice = NSTextField(wrappingLabelWithString: "")
    private lazy var signIn = NSButton(title: "登录", target: self, action: #selector(login))
    private lazy var sample = NSButton(title: "打开示例书架", target: self, action: #selector(openDemo))
    private let heading = NSTextField(labelWithString: "")
    private let identity = NSTextField(labelWithString: "")
    private lazy var sections = NSSegmentedControl(labels: ["收藏", "在听", "书库"],
        trackingMode: .selectOne, target: self, action: #selector(changeSection))
    private lazy var exitButton = NSButton(title: "退出登录", target: self, action: #selector(logout))
    private lazy var favorite = NSButton(title: "加入收藏", target: self, action: #selector(setFavorite))

    private let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 900, height: 650),
        styleMask: [.titled, .closable, .miniaturizable, .resizable],
        backing: .buffered, defer: false)
    private let search = NSSearchField()
    private let table = NSTableView()
    private let status = NSTextField(labelWithString: "")
    private lazy var back = NSButton(title: "上一页", target: self, action: #selector(previous))
    private lazy var forward = NSButton(title: "下一页", target: self, action: #selector(next))
    private lazy var retry = NSButton(title: "刷新", target: self, action: #selector(reload))

    // Timing starts at Swift main. These samples exclude dynamic loading,
    // and displayIfNeeded does not wait for the compositor to present a frame.
    private func mark(_ event: String) {
        guard let launchTime else { return }
        window.displayIfNeeded()
        let elapsed = DispatchTime.now().uptimeNanoseconds - launchTime.uptimeNanoseconds
        print("\(event)_ms=\(Double(elapsed) / 1_000_000)")
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        if verifyUI || verifySite {
            DispatchQueue.main.asyncAfter(deadline: .now() + 45) { exit(EXIT_FAILURE) }
        }
        installMenu()
        window.title = "Audnext"
        window.isReleasedWhenClosed = false
        window.contentMinSize = NSSize(width: 690, height: 470)
        window.center()
        guard let content = window.contentView else { return }
        for view in [loginView, browser] {
            view.translatesAutoresizingMaskIntoConstraints = false
            content.addSubview(view)
            NSLayoutConstraint.activate([
                view.leadingAnchor.constraint(equalTo: content.leadingAnchor),
                view.topAnchor.constraint(equalTo: content.topAnchor),
                view.trailingAnchor.constraint(equalTo: content.trailingAnchor),
                view.bottomAnchor.constraint(equalTo: content.bottomAnchor)
            ])
        }
        layoutLogin()
        layoutBrowser()
        showLogin()
        if verifyUI || CommandLine.arguments.contains("--measure-startup") { openDemo() }
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        mark("main_to_window")
        if verifySite {
            guard let raw = ProcessInfo.processInfo.environment["AUDNEXT_SMOKE_PORT"],
                  let port = UInt16(raw), port > 0 else { exit(EXIT_FAILURE) }
            site.stringValue = "https://127.0.0.1:\(port)"
            user.stringValue = "fixture-reader"
            password.stringValue = "fixture-password"
            signIn.performClick(nil)
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        request?.cancel()
        guard panel != nil || transitioning || (!browser.isHidden && !demo) else { return .terminateNow }
        Task {
            try? await shelf.logout()
            sender.reply(toApplicationShouldTerminate: true)
        }
        return .terminateLater
    }

    private func installMenu() {
        let bar = NSMenu()
        let app = NSMenu(title: "Audnext")
        bar.addItem(withTitle: "", action: nil, keyEquivalent: "").submenu = app
        app.addItem(withTitle: "退出 Audnext", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        let edit = NSMenu(title: "编辑")
        bar.addItem(withTitle: "", action: nil, keyEquivalent: "").submenu = edit
        edit.addItem(withTitle: "剪切", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: "拷贝", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: "粘贴", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: "全选", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        edit.addItem(.separator())
        edit.addItem(withTitle: "搜索书架", action: #selector(find), keyEquivalent: "f").target = self
        let windowMenu = NSMenu(title: "窗口")
        bar.addItem(withTitle: "", action: nil, keyEquivalent: "").submenu = windowMenu
        windowMenu.addItem(withTitle: "最小化", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        windowMenu.addItem(withTitle: "关闭", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        NSApp.mainMenu = bar
    }

    private func layoutLogin() {
        let title = NSTextField(labelWithString: "登录 Audnext")
        title.font = .systemFont(ofSize: 26, weight: .bold)
        let caption = NSTextField(labelWithString: "连接你的站点，查看收藏和在听的有声书。")
        caption.textColor = .secondaryLabelColor
        let form = NSStackView()
        form.orientation = .vertical
        form.alignment = .leading
        form.spacing = 8
        form.addArrangedSubview(title)
        form.addArrangedSubview(caption)
        form.setCustomSpacing(22, after: caption)
        for (field, label, hint) in [(site, "站点地址", "https://books.example.org"),
                                     (user, "账号", "输入用户名"), (password, "密码", "输入密码")] {
            field.placeholderString = hint
            field.controlSize = .large
            field.setAccessibilityLabel(label)
            form.addArrangedSubview(NSTextField(labelWithString: label))
            form.addArrangedSubview(field)
            field.widthAnchor.constraint(equalToConstant: 360).isActive = true
            form.setCustomSpacing(14, after: field)
        }
        signIn.keyEquivalent = "\r"
        signIn.controlSize = .large
        sample.controlSize = .large
        let actions = NSStackView(views: [signIn, sample])
        actions.distribution = .fillEqually
        actions.widthAnchor.constraint(equalToConstant: 360).isActive = true
        form.addArrangedSubview(actions)
        notice.textColor = .secondaryLabelColor
        form.addArrangedSubview(notice)
        notice.widthAnchor.constraint(equalToConstant: 360).isActive = true
        form.translatesAutoresizingMaskIntoConstraints = false
        loginView.addSubview(form)
        NSLayoutConstraint.activate([
            form.centerXAnchor.constraint(equalTo: loginView.centerXAnchor),
            form.centerYAnchor.constraint(equalTo: loginView.centerYAnchor)
        ])
    }

    private func layoutBrowser() {
        heading.font = .systemFont(ofSize: 23, weight: .bold)
        identity.textColor = .secondaryLabelColor
        identity.lineBreakMode = .byTruncatingTail
        identity.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        search.delegate = self
        search.controlSize = .large
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        table.style = .inset
        table.rowHeight = 56
        table.target = self
        table.doubleAction = #selector(openAlbum)
        table.columnAutoresizingStyle = .lastColumnOnlyAutoresizingStyle
        table.allowsColumnReordering = false
        for (key, label, width) in [("art", "封面", 58), ("title", "书名", 320), ("info", "作者与收听信息", 340)] {
            let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(key))
            column.title = label
            column.width = CGFloat(width)
            column.minWidth = key == "art" ? 52 : 150
            table.addTableColumn(column)
        }
        table.delegate = self
        table.dataSource = self
        scroll.documentView = table
        status.textColor = .secondaryLabelColor
        status.lineBreakMode = .byTruncatingTail
        status.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let buttons = NSStackView(views: [details, favorite, retry, back, forward])
        let views: [NSView] = [heading, identity, sections, search, syncButton, exitButton, scroll, status, buttons]
        for view in views {
            view.translatesAutoresizingMaskIntoConstraints = false
            browser.addSubview(view)
        }
        NSLayoutConstraint.activate([
            heading.topAnchor.constraint(equalTo: browser.topAnchor, constant: 22),
            heading.leadingAnchor.constraint(equalTo: browser.leadingAnchor, constant: 24),
            identity.leadingAnchor.constraint(equalTo: heading.trailingAnchor, constant: 14),
            identity.centerYAnchor.constraint(equalTo: heading.centerYAnchor),
            identity.trailingAnchor.constraint(lessThanOrEqualTo: syncButton.leadingAnchor, constant: -12),
            syncButton.trailingAnchor.constraint(equalTo: exitButton.leadingAnchor, constant: -10),
            syncButton.centerYAnchor.constraint(equalTo: exitButton.centerYAnchor),
            exitButton.trailingAnchor.constraint(equalTo: browser.trailingAnchor, constant: -24),
            exitButton.centerYAnchor.constraint(equalTo: heading.centerYAnchor),
            sections.leadingAnchor.constraint(equalTo: heading.leadingAnchor),
            sections.centerYAnchor.constraint(equalTo: search.centerYAnchor),
            search.trailingAnchor.constraint(equalTo: exitButton.trailingAnchor),
            search.topAnchor.constraint(equalTo: heading.bottomAnchor, constant: 20),
            search.widthAnchor.constraint(equalToConstant: 270),
            scroll.leadingAnchor.constraint(equalTo: browser.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: browser.trailingAnchor),
            scroll.topAnchor.constraint(equalTo: search.bottomAnchor, constant: 14),
            scroll.bottomAnchor.constraint(equalTo: buttons.topAnchor, constant: -14),
            buttons.trailingAnchor.constraint(equalTo: search.trailingAnchor),
            buttons.bottomAnchor.constraint(equalTo: browser.bottomAnchor, constant: -14),
            status.leadingAnchor.constraint(equalTo: heading.leadingAnchor),
            status.trailingAnchor.constraint(lessThanOrEqualTo: buttons.leadingAnchor, constant: -8),
            status.centerYAnchor.constraint(equalTo: buttons.centerYAnchor)
        ])
    }

    private func busyLogin(_ value: Bool) {
        transitioning = value
        for control: NSControl in [signIn, sample, site, user, password] { control.isEnabled = !value }
    }

    private func showLogin(_ message: String = "") {
        syncButton.reset()
        cancelImages()
        panel?.removeFromSuperview()
        panel = nil
        busyLogin(false)
        browser.isHidden = true
        loginView.isHidden = false
        books.removeAll()
        table.reloadData()
        password.stringValue = ""
        identity.stringValue = ""
        search.stringValue = ""
        status.stringValue = ""
        notice.textColor = message.isEmpty ? .secondaryLabelColor : .systemRed
        notice.stringValue = message.isEmpty ? "登录仅在本次使用期间有效，密码不会保存。" : message
        window.makeFirstResponder(site.stringValue.isEmpty ? site : user)
    }

    @objc private func login() {
        guard !transitioning else { return }
        let address = site.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let username = user.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let secret = password.stringValue
        guard !address.isEmpty, !username.isEmpty, !secret.isEmpty else {
            showLogin("请填写站点地址、账号和密码")
            return
        }
        password.stringValue = ""
        busyLogin(true)
        notice.textColor = .secondaryLabelColor
        notice.stringValue = "正在连接站点…"
        request = Task {
            do {
                try await shelf.login(address, username, secret)
                try Task.checkCancellation()
                openBrowser(demo: false, label: "\(username)  ·  \(address)")
            } catch {
                if verifySite { exit(EXIT_FAILURE) }
                showLogin((error as? ShelfError)?.message ?? "登录失败")
            }
        }
    }

    @objc private func openDemo() {
        guard !transitioning else { return }
        openBrowser(demo: true, label: "10 万本模拟书目 · 本地索引")
    }

    private func openBrowser(demo: Bool, label: String) {
        self.demo = demo
        syncButton.isHidden = demo
        if !demo { syncButton.monitor() }
        transitioning = false
        password.stringValue = ""
        user.stringValue = ""
        loginView.isHidden = true
        browser.isHidden = false
        heading.stringValue = demo ? "示例书架" : "我的书架"
        identity.stringValue = label
        exitButton.title = demo ? "返回登录" : "退出登录"
        exitButton.isEnabled = true
        table.tableColumns.first?.isHidden = demo
        sections.isHidden = demo
        sections.selectedSegment = 0
        search.placeholderString = demo ? "搜索书名或作者" : "搜索全站书库"
        search.stringValue = ""
        search.isEnabled = true
        sections.isEnabled = true
        load(0)
        window.makeFirstResponder(search)
    }

    @objc private func logout() {
        guard !transitioning else { return }
        request?.cancel()
        showLogin()
        busyLogin(true)
        notice.stringValue = "正在退出…"
        request = Task {
            do {
                try await shelf.logout()
                showLogin()
                if verifySite {
                    guard checkStep == 7, books.isEmpty, password.stringValue.isEmpty,
                          browser.isHidden, !loginView.isHidden else { exit(EXIT_FAILURE) }
                    print("AppKit online shelf passed")
                    NSApp.terminate(nil)
                }
            } catch {
                if verifySite { exit(EXIT_FAILURE) }
                showLogin((error as? ShelfError)?.message ?? "未能确认站点退出")
            }
        }
    }

    @objc private func find() {
        if !browser.isHidden { window.makeFirstResponder(search) }
    }
    @objc private func previous() { if back.isEnabled && pageIndex > 0 { load(pageIndex - 1) } }
    @objc private func next() { if forward.isEnabled { load(pageIndex + 1) } }
    @objc private func reload() { load(0) }
    @objc private func changeSection() {
        search.stringValue = ""
        load(0)
    }

    func controlTextDidChange(_ notification: Notification) {
        guard !browser.isHidden, !transitioning else { return }
        if !demo { sections.selectedSegment = 2 }
        load(0, editing: true)
    }

    private func cancelImages() {
        for job in images.values { job.cancel() }
        images.removeAll()
        thumbnails.removeAll()
    }

    @objc private func openAlbum() {
        let row = table.selectedRow
        guard !demo, !transitioning, panel == nil, books.indices.contains(row) else { return }
        let id = books[row].id
        transitioning = true
        syncButton.reset()
        cancelImages()
        status.stringValue = "正在读取专辑…"
        for control: NSControl in [search, sections, retry, favorite, details, back, forward, exitButton, table] {
            control.isEnabled = false
        }
        request = Task {
            do {
                let album = try await shelf.album(id)
                try Task.checkCancellation()
                guard let root = window.contentView else { return }
                let view = AlbumPanel(shelf: shelf, album: album, verify: verifySite) { [weak self] error in
                    self?.returnToShelf(error)
                }
                panel = view
                browser.isHidden = true
                view.frame = root.bounds
                view.autoresizingMask = [.width, .height]
                root.addSubview(view)
                window.makeFirstResponder(view)
                if verifySite { view.checkPlayer() }
            } catch {
                if !Task.isCancelled { returnToShelf(error) }
            }
        }
    }

    private func returnToShelf(_ error: Error?) {
        panel?.removeFromSuperview()
        panel = nil
        browser.isHidden = false
        transitioning = false
        for control: NSControl in [search, sections, retry, favorite, details, back, forward, exitButton, table] {
            control.isEnabled = true
        }
        if let error { handleError(error) }
        else if verifySite { logout() }
        else { syncButton.monitor(); load(pageIndex) }
    }

    private func lockPage() {
        cancelImages()
        details.isHidden = true
        back.isEnabled = false
        forward.isEnabled = false
        retry.isEnabled = false
        favorite.isHidden = true
        books = []
        table.deselectAll(nil)
        table.reloadData()
    }

    private func handleError(_ error: Error) {
        if verifySite || verifyUI { exit(EXIT_FAILURE) }
        let message = (error as? ShelfError)?.message ?? "读取失败，请刷新重试"
        if (error as? ShelfError)?.signedOut == true {
            showLogin(message)
        } else {
            lockPage()
            retry.isEnabled = true
            status.stringValue = message
            status.toolTip = message
        }
    }

    @objc private func setFavorite() {
        let row = table.selectedRow
        guard !transitioning, books.indices.contains(row), let value = books[row].favorite else { return }
        let book = books[row]
        transitioning = true
        sections.isEnabled = false
        search.isEnabled = false
        exitButton.isEnabled = false
        lockPage()
        status.stringValue = "正在更新收藏…"
        request = Task {
            do {
                try await shelf.favorite(book.id, enabled: !value)
                try Task.checkCancellation()
                load(sections.selectedSegment == 0 ? 0 : pageIndex)
            } catch {
                if !Task.isCancelled { handleError(error) }
            }
            transitioning = false
            sections.isEnabled = true
            search.isEnabled = true
            exitButton.isEnabled = true
        }
    }

    private func load(_ index: UInt32, editing: Bool = false) {
        request?.cancel()
        let query = search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let section = demo ? nil : UInt32(max(0, sections.selectedSegment))
        lockPage()
        status.toolTip = nil
        status.stringValue = "正在读取书架…"
        request = Task {
            do {
                if editing { try await Task.sleep(nanoseconds: demo ? 80_000_000 : 300_000_000) }
                let page = try await shelf.page(query, index: index, section: section)
                try Task.checkCancellation()
                pageIndex = index
                books = page.books
                table.reloadData()
                if !books.isEmpty { table.scrollRowToVisible(0) }
                back.isEnabled = index > 0
                forward.isEnabled = page.hasNext
                retry.isEnabled = true
                if books.isEmpty {
                    status.stringValue = section == 0 ? "暂无收藏，去书库找本书吧" :
                        (section == 1 ? "暂无在听记录" : "未找到符合条件的书目")
                } else {
                    status.stringValue = "第 \(index + 1) 页 · 本页 \(books.count) 本"
                }
                if launchTime != nil {
                    mark("main_to_first_page")
                    launchTime = nil
                }
                if verifyUI { checkDemo(query) }
                if verifySite { checkOnline() }
            } catch {
                if !Task.isCancelled { handleError(error) }
            }
        }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { books.count }

    func tableViewSelectionDidChange(_ notification: Notification) {
        let row = table.selectedRow
        details.isHidden = demo || !books.indices.contains(row)
        guard books.indices.contains(row), let saved = books[row].favorite else {
            favorite.isHidden = true
            return
        }
        favorite.title = saved ? "取消收藏" : "加入收藏"
        favorite.isHidden = false
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard let key = tableColumn?.identifier, books.indices.contains(row) else { return nil }
        if key.rawValue == "art" {
            let id = books[row].id
            let image = NSImageView()
            image.imageScaling = .scaleProportionallyUpOrDown
            image.image = thumbnails[id] ?? NSImage(systemSymbolName: "book.closed", accessibilityDescription: nil)
            if thumbnails[id] == nil && images[id] == nil && !demo && !transitioning {
                images[id] = Task {
                    do {
                        let data = try await shelf.thumbnail(id)
                        try Task.checkCancellation()
                        guard let data, let cover = NSImage(data: data), books.indices.contains(row),
                              books[row].id == id else { return }
                        thumbnails[id] = cover
                        if let v = table.view(atColumn: 0, row: row, makeIfNecessary: false) as? NSImageView {
                            v.image = cover
                        }
                    } catch {
                        if !Task.isCancelled && (error as? ShelfError)?.signedOut == true { handleError(error) }
                    }
                }
            }
            return image
        }
        let field = tableView.makeView(withIdentifier: key, owner: self) as? NSTextField
            ?? NSTextField(labelWithString: "")
        let isTitle = key.rawValue == "title"
        field.identifier = key
        field.lineBreakMode = .byTruncatingTail
        field.font = .systemFont(ofSize: isTitle ? 14 : 13, weight: isTitle ? .medium : .regular)
        field.textColor = isTitle ? .labelColor : .secondaryLabelColor
        field.stringValue = isTitle ? books[row].title : books[row].subtitle
        field.toolTip = field.stringValue
        return field
    }

    private func checkDemo(_ query: String) {
        guard table.numberOfRows == Int(Shelf.pageSize),
              books.first?.id == "1", forward.isEnabled else { exit(EXIT_FAILURE) }
        if query.isEmpty {
            search.stringValue = "森林"
            load(0, editing: true)
        } else {
            guard books.allSatisfy({ $0.title.contains("森林") }) else { exit(EXIT_FAILURE) }
            print("AppKit shelf and search passed")
            NSApp.terminate(nil)
        }
    }

    // CI starts a loopback HTTPS fixture. No real accounts are used here.
    private func checkOnline() {
        let step = checkStep
        checkStep += 1
        guard table.numberOfRows == 1, let first = books.first else { exit(EXIT_FAILURE) }
        switch step {
        case 0:
            guard first.favorite == true else { exit(EXIT_FAILURE) }
            sections.selectedSegment = 1
            changeSection()
        case 1:
            guard first.subtitle == "已听 25%" else { exit(EXIT_FAILURE) }
            sections.selectedSegment = 2
            changeSection()
        case 2:
            guard first.favorite == false else { exit(EXIT_FAILURE) }
            table.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
            setFavorite()
        case 3:
            guard first.favorite == true else { exit(EXIT_FAILURE) }
            search.stringValue = "森林"
            controlTextDidChange(Notification(name: NSControl.textDidChangeNotification))
        case 4:
            guard forward.isEnabled, first.title == "森林来信" else { exit(EXIT_FAILURE) }
            next()
        case 5:
            guard back.isEnabled, !forward.isEnabled, first.title == "森林回声" else { exit(EXIT_FAILURE) }
            previous()
        case 6:
            guard !back.isEnabled, first.title == "森林来信" else { exit(EXIT_FAILURE) }
            table.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
            openAlbum()
        default: exit(EXIT_FAILURE)
        }
    }
}
