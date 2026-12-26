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
    private var offset: UInt32 = 0

    private let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 840, height: 620),
        styleMask: [.titled, .closable, .miniaturizable, .resizable],
        backing: .buffered, defer: false)
    private let search = NSSearchField()
    private let table = NSTableView()
    private let status = NSTextField(labelWithString: "")
    private lazy var back = NSButton(title: "上一页", target: self, action: #selector(previous))
    private lazy var forward = NSButton(title: "下一页", target: self, action: #selector(next))
    private lazy var retry = NSButton(title: "重试", target: self, action: #selector(reload))

    // Timing starts at Swift main. These samples exclude dynamic loading,
    // and displayIfNeeded does not wait for the compositor to present a frame.
    private func mark(_ event: String) {
        guard let launchTime else { return }
        window.displayIfNeeded()
        let elapsed = DispatchTime.now().uptimeNanoseconds - launchTime.uptimeNanoseconds
        print("\(event)_ms=\(Double(elapsed) / 1_000_000)")
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        if verifyUI {
            DispatchQueue.main.asyncAfter(deadline: .now() + 30) { exit(EXIT_FAILURE) }
        }
        installMenu()
        window.title = "Audnext"
        window.isReleasedWhenClosed = false
        window.contentMinSize = NSSize(width: 590, height: 360)
        window.center()
        layout()
        load(offset: 0)
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        mark("main_to_window")
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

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

    private func layout() {
        guard let content = window.contentView else { return }
        let title = NSTextField(labelWithString: "示例书架")
        title.font = .systemFont(ofSize: 24, weight: .bold)
        let subtitle = NSTextField(labelWithString: "10 万本模拟书目 · 本地索引")
        subtitle.textColor = .secondaryLabelColor
        let heading = NSStackView(views: [title, subtitle])
        heading.orientation = .vertical
        heading.alignment = .leading
        heading.spacing = 4
        search.placeholderString = "搜索书名或作者"
        search.delegate = self
        search.controlSize = .large

        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        table.style = .inset
        table.rowHeight = 38
        table.columnAutoresizingStyle = .firstColumnOnlyAutoresizingStyle
        table.allowsColumnReordering = false
        for (key, label, width) in [("title", "书名", 530), ("author", "作者", 210)] {
            let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(key))
            column.title = label
            column.width = CGFloat(width)
            column.minWidth = 120
            table.addTableColumn(column)
        }
        table.delegate = self
        table.dataSource = self
        scroll.documentView = table
        status.textColor = .secondaryLabelColor
        let buttons = NSStackView(views: [retry, back, forward])
        let views: [NSView] = [heading, search, scroll, status, buttons]
        for view in views {
            view.translatesAutoresizingMaskIntoConstraints = false
            content.addSubview(view)
        }
        NSLayoutConstraint.activate([
            heading.topAnchor.constraint(equalTo: content.topAnchor, constant: 20),
            heading.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: 24),
            search.trailingAnchor.constraint(equalTo: content.trailingAnchor, constant: -24),
            search.centerYAnchor.constraint(equalTo: heading.centerYAnchor),
            search.widthAnchor.constraint(equalToConstant: 260),
            scroll.leadingAnchor.constraint(equalTo: content.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: content.trailingAnchor),
            scroll.topAnchor.constraint(equalTo: heading.bottomAnchor, constant: 18),
            scroll.bottomAnchor.constraint(equalTo: buttons.topAnchor, constant: -14),
            buttons.trailingAnchor.constraint(equalTo: search.trailingAnchor),
            buttons.bottomAnchor.constraint(equalTo: content.bottomAnchor, constant: -14),
            status.leadingAnchor.constraint(equalTo: heading.leadingAnchor),
            status.centerYAnchor.constraint(equalTo: buttons.centerYAnchor)
        ])
    }

    @objc private func find() { window.makeFirstResponder(search) }
    @objc private func previous() { if back.isEnabled { load(offset: offset - Shelf.pageSize) } }
    @objc private func next() { if forward.isEnabled { load(offset: offset + Shelf.pageSize) } }
    @objc private func reload() { load(offset: offset) }

    func controlTextDidChange(_ notification: Notification) {
        load(offset: 0, editing: true)
    }

    private func load(offset: UInt32, editing: Bool = false) {
        request?.cancel()
        let query = search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        self.offset = offset
        back.isEnabled = false
        forward.isEnabled = false
        retry.isHidden = true
        status.stringValue = "正在读取书架…"
        if editing {
            books = []
            table.reloadData()
        }
        request = Task { [weak self] in
            guard let self else { return }
            do {
                if editing { try await Task.sleep(nanoseconds: 80_000_000) }
                let page = try await shelf.page(query, offset: offset)
                // A query can finish after the user has changed the search field.
                try Task.checkCancellation()
                books = page.books
                table.deselectAll(nil)
                table.reloadData()
                if !books.isEmpty { table.scrollRowToVisible(0) }
                back.isEnabled = offset > 0
                forward.isEnabled = page.hasNext
                status.stringValue = books.isEmpty ? "未找到符合条件的书目" :
                    "第 \(offset / Shelf.pageSize + 1) 页 · 第 \(offset + 1)–\(Int(offset) + books.count) 本"
                if launchTime != nil {
                    mark("main_to_first_page")
                    launchTime = nil
                }
                if verifyUI {
                    guard table.numberOfRows == Int(Shelf.pageSize),
                          books.first?.id == 1, forward.isEnabled else { exit(EXIT_FAILURE) }
                    if query.isEmpty {
                        search.stringValue = "森林"
                        load(offset: 0, editing: true)
                    } else {
                        guard books.allSatisfy({ $0.title.contains("森林") }) else { exit(EXIT_FAILURE) }
                        print("AppKit shelf and search passed")
                        NSApp.terminate(nil)
                    }
                }
            } catch {
                guard !Task.isCancelled else { return }
                books = []
                table.reloadData()
                retry.isHidden = false
                status.stringValue = "读取失败，请重试"
            }
        }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { books.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard let key = tableColumn?.identifier, books.indices.contains(row) else { return nil }
        let field = tableView.makeView(withIdentifier: key, owner: self) as? NSTextField
            ?? NSTextField(labelWithString: "")
        let isTitle = key.rawValue == "title"
        field.identifier = key
        field.lineBreakMode = .byTruncatingTail
        field.font = .systemFont(ofSize: isTitle ? 14 : 13, weight: isTitle ? .medium : .regular)
        field.textColor = isTitle ? .labelColor : .secondaryLabelColor
        field.stringValue = isTitle ? books[row].title : books[row].author
        return field
    }
}
