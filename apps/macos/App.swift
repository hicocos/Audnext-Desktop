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
        if CommandLine.arguments.contains("--measure-startup") || CommandLine.arguments.contains("--ui-smoke")
            || CommandLine.arguments.contains("--background-smoke") {
            delegate.launchTime = started
        }
        app.setActivationPolicy(.regular)
        app.delegate = delegate
        withExtendedLifetime(delegate) { app.run() }
    }
}

@MainActor
final class ShelfWindow: NSObject, NSApplicationDelegate, NSWindowDelegate, NSSearchFieldDelegate,
                         NSTableViewDataSource, NSTableViewDelegate, NSCollectionViewDataSource, NSCollectionViewDelegate {
    var launchTime: DispatchTime?
    private let shelf = Shelf()
    private let body = NSView()
    private lazy var returnFlight = CoverTransition(frame: .zero)
    private weak var shelfCover: NSView?
    private weak var shelfPicture: NSImage?
    private var toolSheet: LibraryPanel?
    private var libraryTools: LibraryPanel {
        if let toolSheet { return toolSheet }
        let tools = LibraryPanel(shelf)
        connectTools(tools)
        toolSheet = tools
        return tools
    }
    private let updates = DesktopUpdates()
    private lazy var loginUpdate = DeskButton(title: "检查更新", target: self, action: #selector(checkUpdates),
                                               kind: .plain, height: 27, size: 13)
    private lazy var explore = DeskButton(title: "发现", target: self, action: #selector(openDiscover), kind: .rail, glyph: "compass", height: 37, size: 14)
    private lazy var readingTools = DeskButton(title: "我的收听", target: self, action: #selector(openLibrary), kind: .rail, glyph: "sliders", height: 37, size: 14)
    private lazy var bell = DeskButton(title: "消息", target: self, action: #selector(openInbox), kind: .plain, glyph: "bell", height: 34, size: 13)
    private var announcementFirst = false
    private var notifications: Task<Void, Never>?
    private var presenceTask: Task<Void, Never>?
    private var accountRead: Task<Void, Never>?
    private var identityLoaded = false
    private lazy var player = PlaybackController(shelf)
    private lazy var dock = TransportView(player, compact: false)
    private lazy var small = TransportView(player, compact: true)
    private var bottom: NSLayoutConstraint!
    private var backgroundTest = false
    private var checkedEmptySearch = false
    private var lastFrames: UInt64 = 0
    private var miniWindow: NSWindow?
    private var pendingMiniOptions: UInt32?
    private func configureMini(_ options: UInt32, initial: Bool = false) {
        if miniWindow != nil {
            small.configureMini(options, initial: initial)
        } else if !initial || pendingMiniOptions == nil {
            pendingMiniOptions = options
        }
    }
    private func prepareMiniWindow() -> NSWindow {
        if let miniWindow { return miniWindow }
        let value = NSWindow(contentRect: NSRect(x: 0, y: 0, width: MiniPlayer.width, height: MiniPlayer.fullHeight),
                             styleMask: [.titled, .closable, .miniaturizable], backing: .buffered, defer: false)
        value.title = "Audnext · 迷你播放器"
        value.acceptsMouseMovedEvents = true
        value.isReleasedWhenClosed = false
        value.level = .floating
        value.collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary]
        value.contentView = small
        value.isMovableByWindowBackground = true
        value.delegate = self
        value.center()
        value.setFrameAutosaveName("AudnextMini")
        miniWindow = value
        value.appearance = player.timerOptions.night == 1 ? NSAppearance(named: .darkAqua) : nil
        if let pendingMiniOptions { small.configureMini(pendingMiniOptions) }
        pendingMiniOptions = nil
        return value
    }
    private let verifyUI = CommandLine.arguments.contains("--ui-smoke")
    private var request: Task<Void, Never>?
    private var books: [Book] = []
    private var pageIndex: UInt32 = 0
    private var hadNextPage = false
    private var indicated: String?
    private var indicatedState: Int32 = -1
    private var demo = false
    private var offline = false
    private var transfers: Task<Void, Never>?
    private var transitioning = false
    private var disconnecting = false
    private var disconnected = false
    private let verifySite = CommandLine.arguments.contains("--site-smoke")
    private let verifyDownload = CommandLine.arguments.contains("--download-smoke")
    private let verifyOffline = CommandLine.arguments.contains("--offline-smoke")
    private let rememberTest = CommandLine.arguments.contains("--remember-smoke")
    private let restoreTest = CommandLine.arguments.contains("--restore-smoke")
    private let clearedTest = CommandLine.arguments.contains("--cleared-smoke")
    private var checkStep = 0
    private var catalogStep = 0
    private var discoveryStep = 0

    private var panel: AlbumPanel? { didSet { updatePlayerTheme() } }
    private lazy var syncButton = SyncButton(shelf, global: true)
    private var thumbnails: [String: ShelfThumbnail] = [:]
    private var images: [String: Task<Void, Never>] = [:]
    private var queuedCovers = Set<Int>()
    private var coverPump: Task<Void,Never>?
    private lazy var playSelected = DeskButton(title: "继续听", target: self, action: #selector(resumeSelection), kind: .primary, glyph: "play-fill", height: 34, size: 13)
    private lazy var details = DeskButton(title: "专辑详情", target: self, action: #selector(openAlbum), kind: .soft, glyph: nil, height: 34, size: 13)
    private let loginView = LibraryBackground()
    private let browser = NSView()
    private var browserReady = false
    private let site = NSTextField()
    private let user = NSTextField()
    private let password = NSSecureTextField()
    private let lanMonitor = LANMonitor()
    private let saveAccount = NSButton(checkboxWithTitle: "记住账号", target: nil, action: nil)
    private lazy var recentButton = DeskButton(title: "最近使用", target: self, action: #selector(accounts), kind: .link, glyph: "history", height: 24, size: 12)
    private lazy var profileButton = DeskButton(title: "账号中心", target: self, action: #selector(myProfile), kind: .rail, glyph: "user-round", height: 37, size: 14)
    private lazy var accountButton = DeskButton(title: "账号", target: self, action: #selector(accounts), kind: .plain, glyph: nil, height: 27, size: 12)
    private var lanConsent: (String, UInt64)?
    private let remember = NSButton(checkboxWithTitle: "下次自动登录", target: nil, action: nil)
    private lazy var forget = DeskButton(title: "清除自动登录", target: self, action: #selector(forgetLogin), kind: .link, glyph: nil, height: 26, size: 12)
    private let notice = NSTextField(wrappingLabelWithString: "")
    private lazy var signIn = DeskButton(title: "登录站点", target: self, action: #selector(login), kind: .primary, glyph: nil, height: 43, size: 15)
    private lazy var local = DeskButton(title: "离线书架", target: self, action: #selector(openOffline), kind: .soft, glyph: "download", height: 36, size: 13)
    private lazy var accountAccess = DeskButton(title: "注册·续期·找回", target: self, action: #selector(recoverAccount), kind: .link, glyph: nil, height: 27, size: 13)
    private lazy var startHelp = DeskButton(title: "使用帮助", target: self, action: #selector(openGuide), kind: .plain, glyph: nil, height: 27, size: 13)
    private lazy var heading = NSTextField(labelWithString: "")
    private lazy var identity = NSTextField(labelWithString: "")
    private lazy var empty = ShelfMessage(frame: .zero)
    private var searchOrigin: SearchOrigin?
    private var focusResults = false
    private var loadingNotice: Task<Void, Never>?
    private var homeRefresh: Task<Void, Never>?
    private lazy var returnSearch = DeskButton(title: "", target: self, action: #selector(endSearch), kind: .round, glyph: "arrow-left")
    private lazy var sections = SectionPicker(explore: explore)
    private lazy var railToggle = DeskButton(title: "", target: self, action: #selector(toggleRail),
                                             kind: .round, glyph: "chevron-left", height: 30)
    private var railCompact = false
    private var railThreshold: Bool?
    private var railDense: Bool?
    private var layoutRail: ((Bool, Bool) -> Void)?
    private lazy var allNotes = DeskButton(title: "全部书签", target: self, action: #selector(openNotes), kind: .rail, glyph: "bookmark", height: 37, size: 14)
    private lazy var listeningLog = DeskButton(title: "收听记录", target: self, action: #selector(openLog), kind: .rail, glyph: "history", height: 37, size: 14)
    private var listening: [Book] = []
    private var arrivals: [Book] = []
    private var seriesBooks: [Book] = []
    private var featureIndex = 0
    private var seriesPage = false
    private lazy var feedHeading = NSStackView()
    private lazy var feedTitle = NSTextField(labelWithString: "最近上架")
    private lazy var feedTabs = ShelfChoices(["最近上架","系列续听"],size:14)
    private lazy var browseAll = DeskButton(title: "全部书库", target: self, action: #selector(allBooks), height: 31, size: 13)
    private var feedHeight: NSLayoutConstraint!
    private lazy var scopes = DeskButton(title: "全部书库", target: self, action: #selector(scopePicker), kind: .soft, glyph: "library", height: 35, size: 13)
    private lazy var lists = DeskButton(title: "书单", target: self, action: #selector(openLists), kind: .rail, glyph: "playlist", height: 37, size: 14)
    private lazy var favoriteTracks = DeskButton(title: "收藏音频", target: self, action: #selector(openTracks), kind: .rail, glyph: "audio-lines", height: 37, size: 14)
    private lazy var sortControl = ShelfChoices([])
    private lazy var progressModes = ShelfChoices(["全部","未开始","在听","已听完"])
    private var progressLeft: NSLayoutConstraint!
    private var progressTop: NSLayoutConstraint!
    private lazy var personBack = DeskButton(title:"返回",target:self,action:#selector(returnToPeople),
                                              kind:.soft,glyph:"chevron-left",height:34,size:13)
    private var contributor: CatalogContributor?
    private lazy var finder = CatalogField(search)
    private lazy var history = SearchPalette(frame:.zero)
    private lazy var searchModes = ShelfChoices(["书目","作者","演播者","本机"])
    private let materials = MaterialButton()
    private lazy var shelfMaterial = MaterialButton()
    private lazy var recentSearches = DeskButton(title: "", target: self, action: #selector(openHistory), kind: .round, glyph: "history", height: 34, size: 13)
    private var searchMode: UInt32 = 0
    private var peopleMode: UInt32 = 0
    private var pageToken: UInt64 = 0
    private var sortKeys: [UInt32] = []
    private lazy var featuredCard = ContinueCard(frame: .zero)
    private var featureLoad: Task<Void,Never>?
    private var featureImages: [(id: String, png: Data)] = []
    private var featuredHeight: NSLayoutConstraint!
    private var featuredTop: NSLayoutConstraint!
    private var featured: Book?
    private lazy var homeButtons = NSStackView()
    private var homeHeight: NSLayoutConstraint!
    private var homeLinks: [PanelCommand] = []
    // Discovery has its own selection in the rail. Its items and actions
    // live in the same browser as the rest of the catalog.
    private var discoverTab = 0
    private var discovering: Bool { sections.selectedSegment == 5 && contributor == nil }
    private lazy var shuffleDiscovery = DeskButton(title: "换一批", target:self, action:#selector(shufflePicks),
        kind:.soft, glyph:"rotate-cw", height:34, size:13)
    private var currentSection: Int {
        get { sections.selectedSegment == 5 ? 2 : (sections.selectedSegment + 4) % 5 }
        set { sections.selectedSegment = newValue == 5 ? 5 : (newValue + 1) % 5 }
    }
    private var catalogOptions: UInt32 = 0
    private var localFilter: UInt32 = 0
    private lazy var localStatus = CatalogMenu(sorting:false)
    private lazy var localOrder = CatalogMenu(sorting:true)
    private lazy var localOptions = NSStackView()
    private lazy var transferButton = DeskButton(title: "下载管理", target: self, action: #selector(showTransfers), kind: .soft, glyph: nil, height: 34, size: 13)
    private lazy var exitButton = DeskButton(title: "退出登录", target: self, action: #selector(logout), kind: .plain, glyph: nil, height: 27, size: 12)
    private lazy var favorite = DeskButton(title: "加入收藏", target: self, action: #selector(setFavorite), kind: .soft, glyph: "heart", height: 34, size: 13)

    private var backgroundItem: NSStatusItem?
    private var backgroundMini = false
    private let window = ReaderWindow(
        contentRect: NSRect(x: 0, y: 0, width: 1080, height: 752),
        styleMask: [.titled, .closable, .miniaturizable, .resizable],
        backing: .buffered, defer: false)
    private lazy var search = NSSearchField()
    private lazy var table = ListeningTable()
    private lazy var shelfScroll = ListeningScroll()
    private lazy var coverScroll = ListeningScroll()
    private lazy var wall = CoverGrid()
    private var grid = false
    private var layoutTask: Task<Void, Never>?
    private lazy var layoutButton = DeskButton(title: "", target: self, action: #selector(toggleLayout), kind: .round, glyph: "grid", height: 34, size: 13)
    private var selectedBook: Int { grid ? wall.selectedBook : table.selectedRow }
    private lazy var viewChoice = CatalogLayoutButton(toggle:layoutButton)
    private lazy var selectionBar = CatalogFooter(frame:.zero)
    private lazy var status = NSTextField(labelWithString: "")
    private lazy var back = DeskButton(title: "上一页", target: self, action: #selector(previous), kind: .round, glyph: "chevron-left", height: 34, size: 13)
    private lazy var forward = DeskButton(title: "下一页", target: self, action: #selector(next), kind: .round, glyph: "chevron-right", height: 34, size: 13)
    private lazy var retry = DeskButton(title: "刷新", target: self, action: #selector(reload), kind: .round, glyph: "rotate-cw", height: 34, size: 13)

    // Timing starts at Swift main. These samples exclude dynamic loading,
    // and displayIfNeeded does not wait for the compositor to present a frame.
    private func mark(_ event: String) {
        guard let launchTime else { return }
        window.displayIfNeeded()
        let elapsed = DispatchTime.now().uptimeNanoseconds - launchTime.uptimeNanoseconds
        print("\(event)_ms=\(Double(elapsed) / 1_000_000)")
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        if verifyUI || verifySite || verifyOffline || verifyDownload || rememberTest || restoreTest || clearedTest {
            DispatchQueue.main.asyncAfter(deadline: .now() + 45) { exit(EXIT_FAILURE) }
        }
        installMenu()
        window.title = "Audnext"
        window.acceptsMouseMovedEvents = true
        NSWorkspace.shared.notificationCenter.addObserver(self, selector: #selector(displayOptionsChanged),
            name: NSWorkspace.accessibilityDisplayOptionsDidChangeNotification, object: nil)
        window.delegate = self
        window.roomActivity = { [weak self] in self?.panel?.wakeRoom() }
        window.space = { [weak self] in
            guard let self, self.loginView.isHidden, !self.transitioning || self.panel != nil else { return false }
            if window.immersive, let panel { panel.shortcut("play"); return true }
            if player.active { player.toggle(); return true }
            if let panel { panel.shortcut("play"); return true }
            return false
        }
        window.escape = { [weak self] in
            guard let self else { return false }
            if let panel { panel.shortcut("back"); return true }
            return leaveSearchLayer()
        }
        window.isReleasedWhenClosed = false
        window.contentMinSize = NSSize(width: 740, height: 540)
        window.center()
        let root = LibraryBackground(frame: window.contentLayoutRect)
        root.signInOverlay = loginView
        window.contentView = root
        let content = body
        content.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(content)
        bottom = body.bottomAnchor.constraint(equalTo: root.bottomAnchor)
        NSLayoutConstraint.activate([
            body.topAnchor.constraint(equalTo: root.topAnchor),
            body.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            body.trailingAnchor.constraint(equalTo: root.trailingAnchor), bottom
        ])
        player.display = { [weak self] value in
            guard let self else { return }
            // The player owns the queue, media keys and journal independently
            // of the views. Refresh them once on return from the menu bar.
            if backgroundItem != nil && player.active { return }
            panel?.report(value)
            updateTransport()
        }
        player.jumped = { [weak self] direction,moved in
            guard let self else { return }
            if miniWindow?.isVisible == true { small.acknowledgeSkip(direction, moved: moved) }
            else if !dock.isHidden { dock.acknowledgeSkip(direction, moved: moved) }
            else { panel?.acknowledgeSkip(direction, moved: moved) }
        }
        player.rateChanged = { [weak self] in self?.panel?.refreshRate() }
        player.listeningChanged = { [weak self] in self?.panel?.refreshSound() }
        player.skipChanged = { [weak self] token, rule in
            guard let self, token == player.selectionRate.token, token == player.transportRate.token else { return }
            panel?.reflectSkip(rule)
        }
        player.tools = { [weak self] action in
            guard let self else { return }
            guard self.window.attachedSheet == nil else { return }
            let small = self.miniWindow?.isVisible == true
            if small { self.showMain() }
            self.libraryTools.show(self.window, action: action, fromMini: small)
        }
        player.detailTools = { [weak self] action,key,at in
            guard let self else { return }
            if self.miniWindow?.isVisible == true { self.showMain() }
            self.libraryTools.show(self.window, action: action, key: key, arg: at)
        }
        player.changed = { [weak self] fromTools in
            guard let self, fromTools || self.panel?.follows == true else { return }
            self.panel?.cancelTasks()
            self.panel?.removeFromSuperview()
            self.panel = nil
            self.loadAlbum(nil)
        }
        player.likeError = { [weak self] error in
            guard let self else { return }
            if (error as? ShelfError)?.signedOut == true { self.handleError(error); return }
            let msg = (error as? ShelfError)?.message ?? "收藏失败，请重试"
            if let active = self.panel { active.showMessage(msg) }
            else { self.status.stringValue = msg }
        }
        player.failure = { [weak self] error in self?.playbackFailed(error) }
        player.playerThemeChanged = { [weak self] in self?.updatePlayerTheme() }
        player.showMini = { [weak self] in self?.openMini() }
        player.showFull = { [weak self] in self?.expandPlayer() }
        browser.isHidden = true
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
        showLogin()
        if verifyUI || CommandLine.arguments.contains("--measure-startup") { openDemo() }
        window.makeKeyAndOrderFront(nil)
        NSApp.activate(ignoringOtherApps: true)
        mark("main_to_window")
        if CommandLine.arguments.contains("--background-smoke") {
            Task { await checkWindowClose() }
            return
        }
        let updatePreview = CommandLine.arguments.contains("--update-smoke")
        if updatePreview || !(verifySite || verifyDownload || verifyOffline || verifyUI || rememberTest ||
                              restoreTest || clearedTest || CommandLine.arguments.contains("--measure-startup")) {
            updates.changed = { [weak self] visible in
                self?.readingTools.title = visible ? "我的收听 · 更新" : "我的收听"
            }
            updates.start(window)
        }
        if updatePreview {
            guard ProcessInfo.processInfo.environment["AUDNEXT_TEST_RENDER"] != nil else { exit(233) }
            return
        }
        if verifyOffline {
            guard ProcessInfo.processInfo.environment["AUDNEXT_SMOKE_PORT"] != nil else { exit(EXIT_FAILURE) }
            snapshot(window, "login") { [weak self] in self?.local.performClick(nil) }
        } else if verifySite || verifyDownload || rememberTest {
            guard let raw = ProcessInfo.processInfo.environment["AUDNEXT_SMOKE_PORT"],
                  let port = UInt16(raw), port > 0 else { exit(EXIT_FAILURE) }
            site.stringValue = "https://127.0.0.1:\(port)"
            user.stringValue = "fixture-reader"
            password.stringValue = "fixture-password"
            if rememberTest { remember.state = .on }
            if verifyDownload {
                password.stringValue = ""
                Task {
                    do {
                        try await libraryTools.previewAccess(window, address: site.stringValue, username: user.stringValue)
                        password.stringValue = "fixture-password"
                        signIn.performClick(nil)
                    } catch { exit(96) }
                }
            } else { signIn.performClick(nil) }
        } else if !demo {
            restoreLogin()
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        aud_background_enabled() == 0
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if backgroundItem != nil { restoreBackground(); return false }
        return true
    }

    private func clearBackground() {
        if let item = backgroundItem { NSStatusBar.system.removeStatusItem(item) }
        backgroundItem = nil
    }

    @objc private func toggleBackgroundPlayback() {
        if player.active { player.toggle() }
    }

    @objc private func restoreBackground() {
        guard !disconnecting else { return }
        let restoreMini = backgroundMini && player.active
        clearBackground()
        if player.active { panel?.report(player.status) }
        updateTransport()
        NSApp.activate(ignoringOtherApps: true)
        if restoreMini { openMini() } else { showMain() }
    }

    private func hideToMenuBar(_ sender: NSWindow) {
        guard backgroundItem == nil else { return }
        backgroundMini = sender === miniWindow
        let item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)
        if let icon = NSApp.applicationIconImage?.copy() as? NSImage {
            icon.size = NSSize(width:18,height:18)
            item.button?.image = icon
        } else { item.button?.title = "A" }
        item.button?.setAccessibilityLabel("Audnext")
        item.button?.toolTip = "Audnext"
        let menu = NSMenu()
        menu.addItem(withTitle:"打开 Audnext", action:#selector(restoreBackground), keyEquivalent:"").target = self
        if player.active {
            menu.addItem(withTitle:"播放 / 暂停", action:#selector(toggleBackgroundPlayback),keyEquivalent:"").target = self
        }
        menu.addItem(.separator())
        menu.addItem(withTitle:"退出 Audnext",action:#selector(NSApplication.terminate(_:)),keyEquivalent:"q").target = NSApp
        item.menu = menu
        backgroundItem = item
        if browserReady { history.dismiss() }
        if !loginView.isHidden { password.stringValue = "" }
        window.orderOut(nil)
        miniWindow?.orderOut(nil)
    }

    private func checkWindowClose() async {
        let expected = ProcessInfo.processInfo.environment["AUDNEXT_EXPECT_BACKGROUND"] == "1"
        guard expected == (aud_background_enabled() != 0) else { exit(241) }
        window.performClose(nil)
        try? await Task.sleep(nanoseconds:200_000_000)
        guard expected, !window.isVisible, backgroundItem?.menu != nil else { exit(242) }
        _ = applicationShouldHandleReopen(NSApp,hasVisibleWindows:false)
        guard window.isVisible, backgroundItem == nil else { exit(243) }
        window.performClose(nil)
        guard backgroundItem != nil else { exit(244) }
        NSApp.terminate(nil)
    }

    func windowDidResize(_ notification: Notification) {
        guard browserReady, let resized = notification.object as? NSWindow, resized === window else { return }
        history.dismiss()
        adjustRail()
        sizeCatalog()
        sizeHome()
        if !empty.isHidden { empty.sizeArt(browser.bounds.height - 210) }
    }

    @objc private func toggleRail() {
        guard window.isKeyWindow, !browser.isHidden, window.attachedSheet == nil else { return }
        railCompact.toggle()
        adjustRail(force: true)
        sizeCatalog()
        sizeHome()
    }

    private func adjustRail(force: Bool = false) {
        guard let layoutRail else { return }
        let narrow = window.contentLayoutRect.width < 920
        let dense = window.contentLayoutRect.height - (dock.isHidden ? 0 : TransportView.height) < 725
        if railThreshold != narrow { railCompact = narrow }
        if !force && railThreshold == narrow && railDense == dense { return }
        railThreshold = narrow
        railDense = dense
        layoutRail(railCompact, dense)
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        guard !disconnecting else { return false }
        if aud_background_enabled() != 0 { hideToMenuBar(sender) }
        else { NSApp.terminate(nil) }
        return false
    }

    private func updatePlayerTheme() {
        let tone = player.timerOptions.night == 1 ? NSAppearance(named: .darkAqua) : nil
        window.appearance = panel == nil ? nil : tone
        Glass.titlebar(window)
        if let miniWindow {
            miniWindow.appearance = tone
            Glass.titlebar(miniWindow)
        }
    }

    private func openMini() {
        guard backgroundItem == nil, player.active else { return }
        returnFlight.stop()
        player.sound.dismiss()
        dock.dismissTools()
        let mini = prepareMiniWindow()
        mini.level = small.pinned ? .floating : .normal
        MiniPlayer.resize(mini, singleLine: small.singleLine)
        small.render()
        Glass.titlebar(mini)
        mini.makeKeyAndOrderFront(nil)
        window.orderOut(nil)
    }

    private func showMain() {
        guard backgroundItem == nil else { return }
        if browserReady { player.sound.dismiss() }
        if miniWindow != nil { small.dismissTools() }
        window.makeKeyAndOrderFront(nil)
        miniWindow?.orderOut(nil)
    }

    private func expandPlayer() {
        if miniWindow?.isVisible == true || miniWindow?.isMiniaturized == true { showMain() }
        guard player.active, panel?.follows != true, !transitioning || panel != nil else { return }
        panel?.cancelTasks()
        panel?.removeFromSuperview()
        panel = nil
        loadAlbum(nil)
    }

    private func updateTransport() {
        guard browserReady else { return }
        toolSheet?.refreshPlaying()
        let show = player.active && panel?.follows != true
        if show { dock.render() }
        let key = player.active ? player.album?.key : nil
        if key != indicated || player.status.state != indicatedState {
            indicated = key
            indicatedState = player.status.state
            updateFeatureAction()
            if !browser.isHidden {
                for row in books.indices {
                    if let actions = visibleActions(row) { bind(actions, to: row) }
                }
                updateSelection()
            }
        }
        if !browser.isHidden, !demo, let mark = player.shelfMark {
            if let featured, player.isPlayingBook(featured.id) { featuredCard.present(featured,mark) }
            for row in books.indices where player.isPlayingBook(books[row].id) {
                visibleActions(row)?.present(mark)
            }
        }
        if dock.isHidden == show {
            dock.isHidden = !show
            bottom.constant = show ? -TransportView.height : 0
            if !browser.isHidden { adjustRail(); sizeHome() }
        }
        if miniWindow?.isVisible == true || miniWindow?.isMiniaturized == true {
            if player.active { small.render() }
            else { showMain() }
        }
    }

    private func playbackFailed(_ error: Error) {
        if verifySite || verifyOffline { exit(EXIT_FAILURE) }
        updateTransport()
        if (error as? ShelfError)?.signedOut == true {
            request?.cancel()
            showLogin((error as? ShelfError)?.message ?? "请重新登录")
        } else if panel?.follows == true {
            panel?.failed(error)
        } else {
            status.stringValue = (error as? ShelfError)?.message ?? "播放失败"
        }
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        if disconnected { return .terminateNow }
        if disconnecting { return .terminateCancel }
        clearBackground()
        accountRead?.cancel()
        presenceTask?.cancel()
        notifications?.cancel()
        request?.cancel()
        transfers?.cancel()
        syncButton.reset()
        cancelImages()
        panel?.cancelTasks()
        player.reset()
        guard panel != nil || transitioning || (!browser.isHidden && !demo) else { return .terminateNow }
        // Keep the main queue running while the actor stops playback and closes
        // the session. A nested AppKit termination loop can block that same queue.
        disconnecting = true
        window.orderOut(nil)
        miniWindow?.orderOut(nil)
        Task {
            await shelf.disconnect()
            disconnected = true
            sender.terminate(nil)
        }
        return .terminateCancel
    }

    private func installMenu() {
        let bar = NSMenu()
        let app = NSMenu(title: "Audnext")
        bar.addItem(withTitle: "", action: nil, keyEquivalent: "").submenu = app
        app.addItem(withTitle: "检查更新…", action: #selector(checkUpdates), keyEquivalent: "").target = self
        app.addItem(withTitle: "外观与阅读…", action: #selector(appearanceOptions), keyEquivalent: ",").target = self
        app.addItem(.separator())
        app.addItem(withTitle: "退出 Audnext", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        let edit = NSMenu(title: "编辑")
        bar.addItem(withTitle: "", action: nil, keyEquivalent: "").submenu = edit
        edit.addItem(withTitle: "剪切", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: "拷贝", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: "粘贴", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: "全选", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        edit.addItem(.separator())
        edit.addItem(withTitle: "搜索书架或目录", action: #selector(find), keyEquivalent: "f").target = self
        for (index,label) in ["搜索书目","搜索作者","搜索演播者","搜索本机下载"].enumerated() {
            let item = edit.addItem(withTitle:label,action:#selector(searchScopeShortcut(_:)),keyEquivalent:String(index+1))
            item.tag = index
            item.target = self
        }
        let playback = NSMenu(title: "播放")
        bar.addItem(withTitle: "", action: nil, keyEquivalent: "").submenu = playback
        let actions = [
            ("播放或暂停", "p"), ("跳到指定时间", "j"), ("定位当前章节", "l"), ("本书书签", "b"),
            ("快退", "\u{f702}"), ("快进", "\u{f703}"), ("上一章或上一集", "\u{f700}"), ("下一章或下一集", "\u{f701}"),
            ("音量与输出设备", "v"), ("片段复听", "r"), ("迷你播放器", "m"),
            ("减速 0.05 倍", "1"), ("加速 0.05 倍", "2"), ("在播放处加书签", "b"), ("查找设置和功能", "k"),
            ("专注收听", "i"), ("返回目录或书架", "["),
            ("播放倍速…", "0"), ("片头片尾…", "s"), ("音效与快节奏…", "e"), ("定时关闭…", "t"),
            ("切换小窗单行模式", "c")
        ]
        for (index,pair) in actions.enumerated() {
            if index == 4 || index == 8 || index == 17 { playback.addItem(.separator()) }
            let item = playback.addItem(withTitle: pair.0, action: #selector(playbackShortcut(_:)), keyEquivalent: pair.1)
            item.tag = index
            item.target = self
            item.keyEquivalentModifierMask = index < 4 || (14...16).contains(index) ? [.command] : [.command, .option]
        }
        let windowMenu = NSMenu(title: "窗口")
        bar.addItem(withTitle: "", action: nil, keyEquivalent: "").submenu = windowMenu
        windowMenu.addItem(withTitle: "最小化", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        windowMenu.addItem(withTitle: "关闭", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        let help = NSMenu(title: "帮助")
        bar.addItem(withTitle: "", action: nil, keyEquivalent: "").submenu = help
        let guide = help.addItem(withTitle: "使用帮助与快捷键", action: #selector(openGuide), keyEquivalent: "?")
        guide.target = self
        NSApp.mainMenu = bar
    }

    @objc private func appearanceOptions() {
        if miniWindow?.isKeyWindow == true && player.active { player.tools("appearance"); return }
        guard window.isKeyWindow, window.attachedSheet == nil, !search.isComposing else { return }
        if !loginView.isHidden { materials.openOptions() }
        else if demo { shelfMaterial.openOptions() }
        else if !transitioning || panel != nil { libraryTools.show(window, action: "appearance") }
    }

    @objc private func displayOptionsChanged() {
        Glass.refresh(force: true)
        guard !browser.isHidden else { return }
        selectionBar.refreshMaterial()
        if !empty.isHidden { empty.sizeArt(browser.bounds.height - 210) }
        guard currentSection == 2, !books.isEmpty, !transitioning else { return }
        let scroll = grid ? coverScroll:shelfScroll
        let spot = scroll.anchor(in:books)
        let selection = selectedBook
        returnFlight.stop()
        displayBooks(asGrid:grid,selected:selection)
        if let spot {
            browser.layoutSubtreeIfNeeded()
            scroll.restore(spot,in:books)
        }
    }

    private func layoutLogin() {
        loginView.login = true
        let coast = CoastView()
        let form = NSStackView()
        let pane = NSView()
        let glass = SignInGlass()
        for view: NSView in [coast, pane, glass, form, materials] {
            view.translatesAutoresizingMaskIntoConstraints = false
            loginView.addSubview(view)
        }
        let logo = NSImageView()
        logo.image = Artwork.image("Brand", ext: "png")
        logo.imageScaling = .scaleProportionallyUpOrDown
        let brand = NSTextField(labelWithString: "Audnext")
        brand.font = .systemFont(ofSize: 24, weight: .bold)
        brand.textColor = .white
        let badge = NSStackView(views: [logo, brand])
        badge.spacing = 9
        badge.translatesAutoresizingMaskIntoConstraints = false
        coast.addSubview(badge)
        form.orientation = .vertical
        form.alignment = .leading
        form.spacing = 6
        let formWidth = form.widthAnchor.constraint(equalToConstant: 370)
        formWidth.priority = .defaultHigh
        func append(_ view: NSView, _ gap: CGFloat = 6) {
            form.addArrangedSubview(view)
            view.widthAnchor.constraint(equalTo: form.widthAnchor).isActive = true
            form.setCustomSpacing(gap, after: view)
        }
        func label(_ text: String) -> NSTextField {
            let view = NSTextField(labelWithString: text)
            view.textColor = Palette.ink
            view.font = .systemFont(ofSize: 13, weight: .medium)
            return view
        }
        let title = label("登录站点")
        title.font = .systemFont(ofSize: 29, weight: .bold)
        let caption = label("连接你的有声书站点，在不同设备间接着听。")
        caption.textColor = Palette.secondary
        append(title)
        append(caption, 20)
        recentButton.iconSize = 14
        append(NSStackView(views: [label("站点地址"), NSView(), recentButton]), 3)
        append(EntryField(site, name: "站点地址", hint: "https://books.example.org"), 12)
        append(label("账号"))
        append(EntryField(user, name: "账号", hint: "输入用户名"), 12)
        append(label("密码"))
        append(EntryField(password, name: "密码", hint: "输入密码"), 10)
        for field in [site, user, password] {
            field.target = self
            field.action = #selector(loginReturn(_:))
        }
        remember.setAccessibilityHelp("仅在个人电脑上启用。续期凭据由 macOS 钥匙串保护。")
        saveAccount.setAccessibilityHelp("使用系统钥匙串保护最近使用的账号和站点，不保存密码。")
        forget.isHidden = true
        let choice = NSStackView(views: [saveAccount, remember, NSView(), forget])
        choice.spacing = 12
        append(choice, 14)
        signIn.title = "登录"
        signIn.keyEquivalent = "\r"
        append(signIn, 10)
        local.setAccessibilityHelp("打开上次登录账号已下载的专辑，无需连接站点")
        append(local, 10)
        startHelp.inset = 4
        accountAccess.title = "注册 · 续期 · 找回密码"
        accountAccess.setAccessibilityHelp("填写站点和用户名后，可注册新账号、续期或用恢复码重置密码")
        loginUpdate.inset = 4
        append(NSStackView(views: [accountAccess, NSView(), loginUpdate, startHelp]), 8)
        notice.textColor = Palette.secondary
        notice.alignment = .center
        notice.font = .systemFont(ofSize: 12)
        notice.preferredMaxLayoutWidth = 354
        append(notice, 0)
        let fitting = coast.widthAnchor.constraint(equalTo: loginView.widthAnchor, multiplier: 0.46)
        fitting.priority = .defaultHigh
        NSLayoutConstraint.activate([
            materials.leadingAnchor.constraint(equalTo: coast.leadingAnchor, constant: 26),
            materials.bottomAnchor.constraint(equalTo: coast.bottomAnchor, constant: -23),
            glass.leadingAnchor.constraint(equalTo: form.leadingAnchor, constant: -36),
            glass.trailingAnchor.constraint(equalTo: form.trailingAnchor, constant: 36),
            glass.topAnchor.constraint(equalTo: form.topAnchor, constant: -36),
            glass.bottomAnchor.constraint(equalTo: form.bottomAnchor, constant: 36),
            logo.widthAnchor.constraint(equalToConstant: 44), logo.heightAnchor.constraint(equalToConstant: 44),
            badge.leadingAnchor.constraint(equalTo: coast.leadingAnchor, constant: 28),
            badge.topAnchor.constraint(equalTo: coast.topAnchor, constant: 26),
            coast.leadingAnchor.constraint(equalTo: loginView.leadingAnchor),
            coast.topAnchor.constraint(equalTo: loginView.topAnchor),
            coast.bottomAnchor.constraint(equalTo: loginView.bottomAnchor),
            fitting, formWidth,
            pane.leadingAnchor.constraint(equalTo: coast.trailingAnchor),
            pane.trailingAnchor.constraint(equalTo: loginView.trailingAnchor),
            pane.topAnchor.constraint(equalTo: loginView.topAnchor),
            pane.bottomAnchor.constraint(equalTo: loginView.bottomAnchor),
            pane.widthAnchor.constraint(greaterThanOrEqualToConstant: 456),
            form.centerYAnchor.constraint(equalTo: pane.centerYAnchor),
            form.centerXAnchor.constraint(equalTo: pane.centerXAnchor),
            form.leadingAnchor.constraint(greaterThanOrEqualTo: pane.leadingAnchor, constant: 38)
        ])
    }

    @objc private func loginReturn(_ sender: NSTextField) {
        guard !transitioning else { return }
        if sender === site { window.makeFirstResponder(user) }
        else if sender === user { window.makeFirstResponder(password) }
        else { login() }
    }

    // The login screen can open help, updates and account recovery before
    // there is a library. Keep these callbacks independent of shelf layout.
    private func connectTools(_ tools: LibraryPanel) {
        tools.playback = player
        tools.playerTool = { [weak self] route, returnToMini in
            guard let self, player.active, loginView.isHidden, window.attachedSheet == nil else { return }
            if let route, route.next != String(player.transportRate.token) { return }
            if returnToMini || route?.value == 4 { openMini() }
            guard let route else { return }
            let action: String
            switch route.value {
            case 1: action = "speed"
            case 2: action = "skip"
            case 3: action = "timer"
            case 5: action = "sound"
            case 6: action = "volume"
            default: return
            }
            if miniWindow?.isVisible == true { small.shortcut(action) }
            else if let panel, panel.follows {
                guard route.value >= 3 || player.selectionRate.token == player.transportRate.token else { return }
                panel.shortcut(action)
            } else { dock.shortcut(action) }
        }
        tools.discovery = { [weak self] in self?.openDiscover() }
        tools.profileChanged = { [weak self] name, picture in
            guard let self else { return }
            accountRead?.cancel()
            accountRead = nil
            showIdentity(name,picture)
        }
        tools.navigate = { [weak self] data in
            guard let self else { return }
            if data.navigate == "reauth" {
                self.remember.state = .off
                self.showLogin(data.note)
                return
            }
            if data.navigate == "updates" { self.checkUpdates() }
            if data.navigate == "releases", let url = URL(string: "https://github.com/hicocos/Audnext-Desktop/releases") {
                NSWorkspace.shared.open(url)
            }
            if data.navigate == "playing" { self.player.command(-3) }
            if data.navigate == "captions.cleared" { self.panel?.clearCaptions() }
            if data.navigate == "search" {
                self.search.stringValue = data.note
                self.chooseScope(UInt32(clamping: data.value), submit: true)
                return
            }
            if data.navigate == "library" {
                self.history.dismiss()
                self.searchOrigin = nil
                self.contributor = nil
                self.scopes.title = data.title
                if self.currentSection == 0 || self.currentSection == 3 {
                    self.currentSection = 4
                    self.search.stringValue = ""
                    self.search.entryHint = "搜书名、作者或粘贴书籍链接"
                }
                self.load(0, fresh: true)
            }
            if data.navigate == "detail" {
                self.panel?.cancelTasks()
                self.panel?.removeFromSuperview()
                self.panel = nil
                self.loadAlbum(data.next)
            }
        }
        tools.playbackStopped = { [weak self] in
            guard let self else { return }
            self.player.reset(keepPreferences: true)
            self.panel?.report(AudStatus())
            self.updateTransport()
        }
        tools.shortcutsChanged = { [weak self] links in
            guard let self, !self.demo, !self.offline, self.currentSection == 4,
                  !self.browser.isHidden else { return }
            self.showHomeLinks(links)
        }
        tools.listeningChanged = { [weak self] in self?.player.listening = $0 }
        tools.miniChanged = { [weak self] options, timer in
            self?.player.timerOptions = timer
            self?.configureMini(options)
        }
        tools.styleChanged = { [weak self] data, options in
            self?.player.timerOptions = options
            self?.applyDisplay(data, refresh: true)
        }
        tools.failed = { [weak self] error in self?.handleError(error) }
        tools.dismissed = { [weak self] in
            guard let self else { return }
            self.monitorBadge()
            if self.libraryTools.recordsEdited && [1,4].contains(self.currentSection) && !self.browser.isHidden {
                self.load(0, fresh:true)
            } else if self.libraryTools.downloadsEdited, let panel = self.panel {
                panel.transfersDidChange()
            } else if self.libraryTools.downloadsEdited && self.currentSection == 3 && !self.browser.isHidden {
                self.load(self.pageIndex, preserve: true)
            }
        }
    }

    // Avoid building two transports, a mini window, table/grid and library
    // constraints just to display the login form. Reuse them across logins.
    private func prepareBrowser() {
        guard !browserReady, let root = body.superview else { return }
        dock.isHidden = true
        dock.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(dock)
        NSLayoutConstraint.activate([
            dock.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            dock.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            dock.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            dock.heightAnchor.constraint(equalToConstant: TransportView.height)
        ])
        layoutBrowser()
        browserReady = true
    }

    private func layoutBrowser() {
        heading.font = .systemFont(ofSize: 25, weight: .bold)
        heading.textColor = Palette.ink
        identity.textColor = .secondaryLabelColor
        identity.lineBreakMode = .byTruncatingTail
        identity.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        search.delegate = self
        search.controlSize = .large
        connectHistory()
        sections.target = self
        sections.action = #selector(changeSection)
        empty.perform = { [weak self] action in self?.performEmpty(action) }
        returnSearch.isHidden = true
        returnSearch.toolTip = "结束搜索，返回原来的书架 (Esc)"
        returnSearch.setAccessibilityLabel("结束搜索")
        let scroll = shelfScroll
        scroll.prepareVerticalList()
        scroll.rowLight = GlassFeedback()
        coverScroll.rowLight = GlassFeedback()
        table.style = .plain
        table.backgroundColor = .clear
        scroll.wantsLayer = true
        scroll.layer?.cornerRadius = 12
        scroll.layer?.masksToBounds = true
        table.headerView = nil
        table.rowHeight = 76
        table.target = self
        table.doubleAction = #selector(openAlbum)
        table.columnAutoresizingStyle = .lastColumnOnlyAutoresizingStyle
        table.allowsColumnReordering = false
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("book"))
        column.title = "书目"
        column.width = 680
        column.resizingMask = .autoresizingMask
        table.addTableColumn(column)
        table.delegate = self
        table.dataSource = self
        scroll.documentView = table
        scroll.observeDocument()
        wall.prepare()
        wall.dataSource = self
        wall.delegate = self
        wall.open = { [weak self] row in
            guard let self, self.grid, !self.transitioning, self.retry.isEnabled, self.panel == nil, self.books.indices.contains(row) else { return }
            self.loadAlbum(self.books[row].id)
        }
        wall.backgroundColors = [.clear]
        coverScroll.prepareVerticalList()
        coverScroll.wantsLayer = true
        coverScroll.layer?.cornerRadius = 12
        coverScroll.layer?.masksToBounds = true
        coverScroll.documentView = wall
        coverScroll.observeDocument()
        coverScroll.isHidden = true
        layoutButton.imagePosition = .imageOnly
        layoutButton.setAccessibilityLabel("切换列表和封面网格")
        viewChoice.choose = { [weak self] width in
            self?.chooseLayout(width == 0 ? "0":"cover.\(width)")
        }
        status.textColor = Palette.secondary
        status.lineBreakMode = .byTruncatingTail
        status.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        playSelected.keyEquivalent = "\r"
        playSelected.keyEquivalentModifierMask = .command
        playSelected.setAccessibilityHelp("播放或续听选中的专辑 (⌘↩)")
        playSelected.isHidden = true
        let buttons = NSStackView(views: [playSelected, details, favorite, retry, back, selectionBar.counter, forward])
        buttons.spacing = 6
        selectionBar.install(status,buttons:buttons)
        selectionBar.onOpen = { [weak self] in self?.openAlbum() }
        selectionBar.onPage = { [weak self] index in
            guard let self, !self.transitioning, self.retry.isEnabled, !self.search.isComposing,
                  self.currentSection == 2, index != self.pageIndex else { return }
            self.load(index)
        }
        bell.imagePosition = .imageLeading
        bell.inset = 8
        let sidebar = PaintedView(Palette.rail, radius: 26)
        sidebar.opticalRole = .rail
        sidebar.opticalInset = 8
        let wordmark = NSTextField(labelWithString: "Audnext")
        wordmark.font = .systemFont(ofSize: 21, weight: .bold)
        wordmark.textColor = Palette.ink
        let logo = NSImageView()
        logo.image = Artwork.image("Brand", ext: "png")
        logo.imageScaling = .scaleProportionallyUpOrDown
        railToggle.iconSize = 14
        let brand = NSStackView(views: [logo, wordmark, railToggle])
        brand.spacing = 6
        let border = PaintedView(Palette.rail)
        border.classicOnly = true
        let separator = PaintedView(Palette.rule)
        separator.heightAnchor.constraint(equalToConstant: 1).isActive = true
        scopes.toolTip = "选择书库范围"
        lists.title = "我的书单"
        profileButton.toolTip = "账号中心"
        profileButton.iconSize = 25
        profileButton.setAccessibilityLabel("账号中心")
        readingTools.setAccessibilityHelp("偏好、账号与收听工具 (⌘K)")
        let nav = NSStackView(views: [scopes, sections, lists, favoriteTracks, allNotes, listeningLog])
        nav.orientation = .vertical
        nav.spacing = 3
        nav.alignment = .leading
        nav.setCustomSpacing(13, after: scopes)
        let railButtons = [scopes,explore,readingTools,lists,favoriteTracks,allNotes,listeningLog,profileButton]
        let widths = (railButtons.map { $0.widthAnchor } + [separator.widthAnchor]).map { $0.constraint(equalToConstant: 170) }
        NSLayoutConstraint.activate(widths)
        let clip = NSScrollView()
        clip.contentView = TopAlignedClip(frame: .zero)
        clip.prepareVerticalList()
        let doc = TopAlignedList()
        doc.translatesAutoresizingMaskIntoConstraints = false
        clip.documentView = doc
        nav.translatesAutoresizingMaskIntoConstraints = false
        doc.addSubview(nav)
        accountButton.inset = 6
        exitButton.inset = 6
        let sessionButtons = NSStackView(views: [accountButton, exitButton])
        sessionButtons.spacing = 5
        identity.font = .systemFont(ofSize: 12)
        identity.textColor = Palette.secondary
        let footer = NSStackView(views: [readingTools, separator, profileButton, identity, sessionButtons])
        footer.alignment = .centerX
        footer.orientation = .vertical
        footer.spacing = 5
        for view: NSView in [brand,clip,footer] {
            view.translatesAutoresizingMaskIntoConstraints = false
            sidebar.addSubview(view)
        }
        for button in [retry,back,forward] {
            button.imagePosition = .imageOnly
            button.toolTip = button.title
            button.setAccessibilityLabel(button.title)
            button.iconSize = 15
        }
        syncButton.useCompactIcon(true)
        search.setAccessibilityHelp("搜索书名、作者或粘贴本站分享链接 (⌘F)")
        feedHeading.orientation = .horizontal
        feedHeading.alignment = .centerY
        feedHeading.spacing = 10
        feedTitle.font = .systemFont(ofSize: 19, weight: .semibold)
        feedTitle.textColor = Palette.ink
        browseAll.title = "全部书库  ›"
        feedTabs.setAccessibilityLabel("首页书目")
        feedTabs.target = self
        feedTabs.action = #selector(selectFeed)
        for view: NSView in [feedTitle,feedTabs,NSView(),browseAll] { feedHeading.addArrangedSubview(view) }
        feedHeading.isHidden = true
        feedHeight = feedHeading.heightAnchor.constraint(equalToConstant: 0)
        featuredCard.neighbor = { [weak self] step in
            guard let self, !transitioning, retry.isEnabled, [3,4].contains(currentSection), listening.count > 1 else { return nil }
            return listening[(featureIndex + step + listening.count) % listening.count].title
        }
        featuredCard.next.target = self
        featuredCard.next.action = #selector(rotateFeature(_:))
        featuredCard.previous.target = self
        featuredCard.previous.action = #selector(rotateFeature(_:))
        transferButton.toolTip = "暂停、续传、优先下载和更新离线许可"
        recentSearches.imagePosition = .imageOnly
        recentSearches.toolTip = "最近搜索"
        recentSearches.setAccessibilityLabel("最近搜索")
        progressModes.target = self
        progressModes.action = #selector(filterCatalog)
        progressModes.setAccessibilityLabel("收听进度筛选")
        progressModes.isHidden = true
        for bar in [progressModes,sortControl,searchModes] { bar.catalog = true }
        personBack.isHidden = true
        personBack.iconSize = 14
        personBack.setContentCompressionResistancePriority(.defaultLow,for:.horizontal)
        searchModes.target = self
        searchModes.action = #selector(selectScope)
        searchModes.setAccessibilityLabel("搜索范围")
        searchModes.shortcuts(["⌘1","⌘2","⌘3","⌘4"])
        searchModes.isHidden = true
        shelfMaterial.kind = .round
        shelfMaterial.opticalRole = nil
        shelfMaterial.glyph = "sun"
        shelfMaterial.iconOnly = true
        shelfMaterial.controlHeight = 34
        shelfMaterial.target = self
        shelfMaterial.action = #selector(appearanceOptions)
        shelfMaterial.setAccessibilityLabel("外观与阅读")
        shelfMaterial.toolTip = "外观与阅读 (⌘,)"
        let controls = NSStackView(views: [recentSearches,syncButton,transferButton,viewChoice,shelfMaterial,bell])
        controls.spacing = 5
        shuffleDiscovery.isHidden = true
        sortControl.target = self
        sortControl.action = #selector(orderBooks)
        sortControl.setAccessibilityLabel("书目排序")
        sortControl.isHidden = true
        localOptions.orientation = .horizontal
        localOptions.spacing = 7
        localStatus.onPick = { [weak self] in self?.changeLocalView($0,sorting:false) }
        localOrder.onPick = { [weak self] in self?.changeLocalView($0,sorting:true) }
        for box in [localStatus, localOrder] { localOptions.addArrangedSubview(box) }
        localOptions.isHidden = true
        let pageTitle = NSStackView(views: [returnSearch,heading])
        pageTitle.spacing = 5
        let views: [NSView] = [pageTitle, finder, controls, sidebar, border, featuredCard, homeButtons, feedHeading, searchModes, progressModes, personBack, sortControl, shuffleDiscovery, localOptions, scroll, coverScroll, empty, selectionBar]
        for view in views {
            view.translatesAutoresizingMaskIntoConstraints = false
            browser.addSubview(view)
        }
        browser.addSubview(history)
        heading.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        heading.lineBreakMode = .byTruncatingTail
        featuredCard.isHidden = true
        featuredTop = featuredCard.topAnchor.constraint(equalTo:finder.bottomAnchor,constant:13)
        featuredHeight = featuredCard.heightAnchor.constraint(equalToConstant: 0)
        homeButtons.isHidden = true
        homeButtons.orientation = .horizontal
        homeButtons.alignment = .centerY
        homeButtons.distribution = .fill
        homeButtons.spacing = 8
        homeHeight = homeButtons.heightAnchor.constraint(equalToConstant: 0)
        featuredCard.play.target = self
        featuredCard.play.action = #selector(playFeatured)
        featuredCard.more.target = self
        featuredCard.more.action = #selector(showFeaturedDetails)
        let railWidth = sidebar.widthAnchor.constraint(equalToConstant: 200)
        let docWidth = doc.widthAnchor.constraint(equalToConstant: 170)
        layoutRail = { [weak self] compact, dense in
            guard let self else { return }
            railWidth.constant = compact ? 76 : 200
            docWidth.constant = compact ? 46 : 170
            for c in widths { c.constant = docWidth.constant }
            logo.isHidden = compact
            wordmark.isHidden = compact
            self.railToggle.glyph = compact ? "menu" : "chevron-left"
            let action = compact ? "展开侧栏" : "收起侧栏"
            self.railToggle.toolTip = action
            self.railToggle.setAccessibilityLabel(action)
            self.railToggle.iconSize = compact ? 19 : 15
            self.railToggle.controlHeight = compact ? 37 : 30
            self.sections.resizeRail(compact: compact, dense: dense)
            for item in railButtons {
                item.iconOnly = compact
                item.leading = !compact && item !== self.scopes
                item.controlHeight = dense ? 32 : 37
                item.toolTip = compact ? item.title : nil
                if item !== self.profileButton { item.setAccessibilityLabel(item.title) }
            }
            self.scopes.glyph = compact ? "filter" : "library"
            self.scopes.setAccessibilityLabel("选择书库范围 · " + self.scopes.title)
            nav.spacing = dense ? 1 : 3
            nav.setCustomSpacing(dense ? 7 : 13, after: self.scopes)
            footer.spacing = dense ? 3 : 5
            sessionButtons.orientation = compact ? .vertical : .horizontal
            sessionButtons.alignment = compact ? .centerX : .centerY
            sessionButtons.spacing = compact ? 1 : 5
            let insecure = self.site.stringValue.hasPrefix("http://")
            self.accountButton.title = compact ? (insecure ? "未加密" : "账号") : (insecure ? "未加密 · 账号" : "最近账号")
            self.accountButton.toolTip = compact && insecure ? "未加密连接与最近账号" : nil
            self.accountButton.inset = compact ? 2 : 6
            self.exitButton.glyph = compact ? "log-out" : nil
            self.exitButton.iconOnly = compact
            self.exitButton.toolTip = compact ? self.exitButton.title : nil
            self.exitButton.setAccessibilityLabel(self.exitButton.title)
            self.identity.isHidden = compact || (!self.demo && !self.offline)
        }
        progressLeft = progressModes.leadingAnchor.constraint(equalTo:pageTitle.leadingAnchor)
        progressTop = progressModes.centerYAnchor.constraint(equalTo:finder.bottomAnchor,constant:31)
        let searchWidth = finder.widthAnchor.constraint(equalToConstant: 492)
        searchWidth.priority = .init(246)
        NSLayoutConstraint.activate([
            sidebar.leadingAnchor.constraint(equalTo: browser.leadingAnchor),
            sidebar.topAnchor.constraint(equalTo: browser.topAnchor),
            sidebar.bottomAnchor.constraint(equalTo: browser.bottomAnchor),
            railWidth,
            border.leadingAnchor.constraint(equalTo: sidebar.trailingAnchor),
            border.topAnchor.constraint(equalTo: sidebar.topAnchor),
            border.bottomAnchor.constraint(equalTo: sidebar.bottomAnchor),
            border.widthAnchor.constraint(equalToConstant: 1),
            brand.centerXAnchor.constraint(equalTo: sidebar.centerXAnchor),
            brand.topAnchor.constraint(equalTo: sidebar.topAnchor, constant: 17),
            logo.widthAnchor.constraint(equalToConstant: 37),
            logo.heightAnchor.constraint(equalToConstant: 37),
            clip.leadingAnchor.constraint(equalTo: sidebar.leadingAnchor, constant: 15),
            clip.trailingAnchor.constraint(equalTo: sidebar.trailingAnchor, constant: -4),
            clip.topAnchor.constraint(equalTo: brand.bottomAnchor, constant: 20),
            clip.bottomAnchor.constraint(equalTo: footer.topAnchor, constant: -9),
            doc.leadingAnchor.constraint(equalTo: clip.contentView.leadingAnchor),
            doc.topAnchor.constraint(equalTo: clip.contentView.topAnchor),
            docWidth,
            nav.topAnchor.constraint(equalTo: doc.topAnchor),
            nav.bottomAnchor.constraint(equalTo: doc.bottomAnchor),
            nav.leadingAnchor.constraint(equalTo: doc.leadingAnchor),
            identity.widthAnchor.constraint(lessThanOrEqualToConstant: 166),
            footer.centerXAnchor.constraint(equalTo: sidebar.centerXAnchor),
            footer.bottomAnchor.constraint(equalTo: sidebar.bottomAnchor, constant: -13),
            controls.trailingAnchor.constraint(equalTo: browser.trailingAnchor, constant: -22),
            controls.centerYAnchor.constraint(equalTo: finder.centerYAnchor),
            pageTitle.leadingAnchor.constraint(equalTo: sidebar.trailingAnchor, constant: 23),
            pageTitle.centerYAnchor.constraint(equalTo: finder.centerYAnchor),
            pageTitle.trailingAnchor.constraint(lessThanOrEqualTo: finder.leadingAnchor, constant: -12),
            finder.trailingAnchor.constraint(equalTo: controls.leadingAnchor, constant: -10),
            finder.topAnchor.constraint(equalTo: browser.topAnchor, constant: 16),
            searchWidth, finder.widthAnchor.constraint(greaterThanOrEqualToConstant: 134),
            featuredTop,
            featuredCard.leadingAnchor.constraint(equalTo: pageTitle.leadingAnchor),
            featuredCard.trailingAnchor.constraint(equalTo: controls.trailingAnchor),
            featuredHeight,
            searchModes.leadingAnchor.constraint(equalTo: pageTitle.leadingAnchor),
            searchModes.centerYAnchor.constraint(equalTo: finder.bottomAnchor,constant:31),
            personBack.leadingAnchor.constraint(equalTo:pageTitle.leadingAnchor),
            personBack.centerYAnchor.constraint(equalTo:searchModes.centerYAnchor),
            personBack.widthAnchor.constraint(lessThanOrEqualToConstant:220),
            progressLeft, progressTop,
            shuffleDiscovery.trailingAnchor.constraint(equalTo:controls.trailingAnchor),
            shuffleDiscovery.centerYAnchor.constraint(equalTo:searchModes.centerYAnchor),
            sortControl.trailingAnchor.constraint(equalTo: controls.trailingAnchor),
            sortControl.centerYAnchor.constraint(equalTo: searchModes.centerYAnchor),
            localOptions.trailingAnchor.constraint(equalTo: controls.trailingAnchor),
            localOptions.centerYAnchor.constraint(equalTo:finder.bottomAnchor,constant:31),
            scroll.leadingAnchor.constraint(equalTo: pageTitle.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: controls.trailingAnchor),
            homeButtons.topAnchor.constraint(equalTo: featuredCard.bottomAnchor),
            homeButtons.leadingAnchor.constraint(equalTo: pageTitle.leadingAnchor),
            homeButtons.trailingAnchor.constraint(equalTo: controls.trailingAnchor),
            homeHeight,
            feedHeight,
            feedHeading.topAnchor.constraint(equalTo: homeButtons.bottomAnchor),
            feedHeading.leadingAnchor.constraint(equalTo: pageTitle.leadingAnchor),
            feedHeading.trailingAnchor.constraint(equalTo: controls.trailingAnchor),
            scroll.topAnchor.constraint(equalTo: feedHeading.bottomAnchor, constant: 5),
            scroll.bottomAnchor.constraint(equalTo: selectionBar.topAnchor, constant: -2),
            coverScroll.leadingAnchor.constraint(equalTo: scroll.leadingAnchor),
            coverScroll.trailingAnchor.constraint(equalTo: scroll.trailingAnchor),
            coverScroll.topAnchor.constraint(equalTo: scroll.topAnchor),
            coverScroll.bottomAnchor.constraint(equalTo: scroll.bottomAnchor),
            empty.centerXAnchor.constraint(equalTo: scroll.centerXAnchor),
            empty.centerYAnchor.constraint(equalTo: scroll.centerYAnchor),
            empty.widthAnchor.constraint(equalToConstant: 400),
            selectionBar.leadingAnchor.constraint(equalTo: pageTitle.leadingAnchor, constant: -6),
            selectionBar.trailingAnchor.constraint(equalTo: controls.trailingAnchor, constant: 6),
            selectionBar.bottomAnchor.constraint(equalTo: browser.bottomAnchor, constant: -8)
        ])
    }

    @objc private func showTransfers() {
        libraryTools.show(window, action:currentSection == 1 ? "recent" : "transfers")
    }
    @objc private func myProfile() { libraryTools.show(window, action:"account") }
    @objc private func scopePicker() { libraryTools.show(window, action: "library") }
    @objc private func openLists() { libraryTools.show(window, action: "lists") }
    @objc private func openTracks() { libraryTools.show(window, action: "tracks") }
    @objc private func playFeatured() {
        guard !transitioning, let item = featured, item.quickPlay else { return }
        playOnShelf(item.id)
    }
    @objc private func showFeaturedDetails() {
        guard !transitioning, let item = featured else { return }
        loadAlbum(item.id, banner:true)
    }
    @objc private func openNotes() { libraryTools.show(window, action: "notebook") }
    @objc private func openLog() {
        libraryTools.show(window, action: offline ? "local.days" : "recent", arg: offline ? 30 : 0)
    }
    @objc private func allBooks() {
        guard !transitioning, !demo, !offline else { return }
        currentSection = 2
        changeSection()
    }

    // Keep the user's place in the carousel while downloads, permissions
    // and listening positions change. No item outside this page is playable.
    private func populateDownloads(preferred: String? = nil) {
        guard currentSection == 3, pageIndex == 0, search.stringValue.isEmpty,
              localFilter == 0 else { return }
        let eligible = books.enumerated().filter { $0.element.quickPlay && $0.element.local.state == 4 }
        let ordered = eligible.sorted { lhs, rhs in
            let a = lhs.element, b = rhs.element
            if (a.progress > 0) != (b.progress > 0) { return a.progress > 0 }
            if a.local.played != b.local.played { return a.local.played > b.local.played }
            return lhs.offset < rhs.offset
        }
        let keep = preferred ?? featured?.id
        let next = ordered.map { $0.element }
        guard !next.isEmpty else {
            if featured != nil { hideFeatured(); sizeCatalog() }
            return
        }
        let same = listening.map { $0.id } == next.map { $0.id }
        listening = next
        featureIndex = next.firstIndex { $0.id == keep } ?? 0
        let target = next[featureIndex]
        if same, featured?.id == target.id {
            featured = target
            updateFeatureAction()
        } else {
            showFeatured(target)
            sizeCatalog()
        }
    }

    private func populateHome(returning origin: SearchOrigin?) {
        listening = books.filter { $0.group == 1 }
        seriesBooks = books.filter { $0.group == 3 }
        arrivals = books.filter { $0.group == 0 || $0.group == 2 }
        if listening.isEmpty {
            if !seriesBooks.isEmpty { listening = [seriesBooks.removeFirst()] }
            else if let first = arrivals.first, first.group != 0 || first.progress >= 0 {
                listening = [arrivals.removeFirst()]
            }
        }
        featureIndex = origin?.feature.flatMap { id in listening.firstIndex { $0.id == id } } ?? 0
        if listening.indices.contains(featureIndex) { showFeatured(listening[featureIndex]) }
        seriesPage = !seriesBooks.isEmpty && (arrivals.isEmpty || origin?.series == true)
        updateHomeShelf()
    }
    private func updateHomeShelf() {
        feedHeading.isHidden = false
        feedHeight.constant = window.contentLayoutRect.height < 565 ? 33 : 36
        books = seriesPage ? seriesBooks : arrivals
        feedTitle.stringValue = seriesPage ? "系列续听" : (books.first?.group == 2 ? "最近上架" : "我的书架")
        let only = seriesBooks.isEmpty || arrivals.isEmpty
        feedTitle.isHidden = !only
        feedTabs.isHidden = only
        feedTabs.setLabels([arrivals.first?.group == 2 ? "最近上架" : "我的书架","系列续听"])
        feedTabs.selectedSegment = seriesPage ? 1 : 0
    }
    @objc private func selectFeed() {
        guard !transitioning, retry.isEnabled, currentSection == 4 else {
            feedTabs.selectedSegment = seriesPage ? 1 : 0
            return
        }
        if seriesPage != (feedTabs.selectedSegment == 1) { switchFeed() }
    }
    private func switchFeed() {
        guard !transitioning, retry.isEnabled, currentSection == 4,
              !seriesBooks.isEmpty, !arrivals.isEmpty else { return }
        seriesPage.toggle()
        updateHomeShelf()
        displayBooks(asGrid: grid, selected: -1)
    }
    @objc private func rotateFeature(_ sender: NSButton) {
        guard !transitioning, retry.isEnabled, [3,4].contains(currentSection), listening.count > 1 else { return }
        let step = sender === featuredCard.previous ? -1 : 1
        featureIndex = (featureIndex + step + listening.count) % listening.count
        showFeatured(listening[featureIndex], step:step)
    }

    private func sizeHome() {
        guard let featuredHeight, featured != nil else { return }
        let height = window.contentLayoutRect.height - (dock.isHidden ? 0 : TransportView.height)
        let room = height - max(0, ReadingStyle.tile.height - 222) - (currentSection == 3 ? 35:0)
        let small = room < 567 || window.contentLayoutRect.width < 800
        featuredHeight.constant = small ? 126 : room < 625 || currentSection == 3 ? 154 : 192
        if !feedHeading.isHidden { feedHeight.constant = small ? 33 : 36 }
        if !homeButtons.isHidden {
            let short = small || room < 625
            homeHeight.constant = short ? 51 : 62
            if let row = homeButtons.arrangedSubviews.first as? NSStackView {
                for case let button as DeskButton in row.arrangedSubviews {
                    let height: CGFloat = short ? 36 : 42
                    if height != button.controlHeight { button.controlHeight = height }
                }
            }
        }
        featuredCard.needsLayout = true
        featuredCard.needsDisplay = true
    }

    private func showHomeLinks(_ links: [PanelCommand]) {
        homeLinks = links
        homeButtons.arrangedSubviews.forEach {
            homeButtons.removeArrangedSubview($0)
            $0.removeFromSuperview()
        }
        homeButtons.isHidden = links.isEmpty
        homeHeight?.constant = links.isEmpty ? 0 : 62
        sizeHome()
        guard !links.isEmpty else { return }
        let symbols = [
            "favorites": "heart", "lists": "playlist", "marks": "bookmark", "history": "history", "journal": "clock",
            "downloads": "download", "inProgress": "headphones", "stats": "audio-lines", "sync": "rotate-cw",
            "discover": "compass", "playback": "play", "messages": "bell", "servers": "user-round", "preferences": "settings"
        ]
        let buttons = NSStackView()
        buttons.orientation = .horizontal
        buttons.distribution = .fillEqually
        buttons.spacing = 8
        for (i, link) in links.enumerated() {
            let button = DeskButton(title: link.label, target: self, action: #selector(followShortcut(_:)),
                                    kind: .soft, glyph: symbols[link.key], height: 42, size: 14)
            button.radius = 11
            button.opticalRole = .control
            button.iconInk = Palette.color(["favorites": 0xDD6575, "lists": 0x697EC8, "marks": 0xCE8C28][link.key] ?? 0x139E8B)
            button.tag = i
            button.setContentHuggingPriority(.defaultLow, for: .horizontal)
            buttons.addArrangedSubview(button)
        }
        buttons.setHuggingPriority(.defaultLow, for: .horizontal)
        homeButtons.addArrangedSubview(buttons)
        let edit = DeskButton(title: "", target: self, action: #selector(editShortcuts), kind: .round, glyph: "square-pen")
        edit.toolTip = "编辑首页快捷入口"
        edit.setAccessibilityLabel("编辑首页快捷入口")
        homeButtons.addArrangedSubview(edit)
        sizeHome()
    }
    @objc private func editShortcuts() {
        if !transitioning { libraryTools.show(window, action: "home.edit") }
    }
    @objc private func followShortcut(_ sender: NSButton) {
        guard !transitioning, !demo, !offline, currentSection == 4, homeLinks.indices.contains(sender.tag) else { return }
        let link = homeLinks[sender.tag]
        if link.action == "discover" { openDiscover() }
        else if link.action == "section" {
            currentSection = Int(link.arg)
            changeSection()
        } else {
            libraryTools.show(window, action: link.action, arg: link.arg)
        }
    }
    private func hideFeatured() {
        showHomeLinks([])
        featured = nil
        listening = []
        seriesBooks = []
        arrivals = []
        featureIndex = 0
        feedHeading.isHidden = true
        feedHeight?.constant = 0
        featuredHeight?.constant = 0
        featuredTop?.constant = 13
        featuredCard.isHidden = true
        featuredCard.name.stringValue = ""
        featuredCard.detail.stringValue = ""
        featuredCard.name.toolTip = nil
        featuredCard.detail.toolTip = nil
        featuredCard.play.setAccessibilityLabel("播放")
        featuredCard.counter.stringValue = ""
        featureLoad?.cancel()
        featureLoad = nil
        featureImages.removeAll()
        featuredCard.reset()
    }

    private func showFeatured(_ first: Book, step: Int = 0) {
        featureLoad?.cancel()
        featureLoad = nil
        featured = first
        sizeHome()
        featuredCard.isHidden = false
        featuredCard.configure(first, at: featureIndex, count: listening.count, step:step)
        updateFeatureAction()
        let id = first.id
        if let saved = featureImages.first(where: { $0.id == id }),
           let image = thumbnails[id]?.image ?? NSImage(data:saved.png) {
            featuredCard.setCover(image,bytes:saved.png,animate:false)
            return
        }
        if let saved = thumbnails[id] {
            featuredCard.setCover(saved.image,bytes:saved.bytes,animate:false)
            return
        }
        if step == 0 { requestImage(id); return }
        featureLoad = Task { [weak self] in
            try? await Task.sleep(nanoseconds: 65_000_000)
            guard !Task.isCancelled, let self, featured?.id == id, featuredCard.artwork.jacket == nil else { return }
            requestImage(id)
        }
    }

    private func applyDisplay(_ value: AudDisplay, refresh: Bool = false) {
        let material = Glass.flags
        Glass.refresh()
        if material != Glass.flags {
            selectionBar.refreshMaterial()
            if !empty.isHidden { empty.sizeArt(browser.bounds.height - 210) }
        }
        player.timeMode = Int(value.clock)
        guard ReadingStyle.apply(value) else { return }
        wall.changeDensity()
        table.rowHeight = demo ? 56 : max(76, ReadingStyle.text(47) + 14)
        sizeHome()
        if refresh {
            if !browser.isHidden && !books.isEmpty { displayBooks(asGrid: grid, selected: selectedBook) }
            panel?.applyDisplay()
        }
    }

    private func busyLogin(_ value: Bool) {
        transitioning = value
        for control: NSControl in [signIn, local, accountAccess, startHelp, site, user, password, remember, saveAccount, recentButton, forget] { control.isEnabled = !value }
    }

    private func resetBrowser() {
        selectionBar.reset()
        clearCoverSource()
        loadingNotice?.cancel()
        history.dismiss()
        contributor = nil
        personBack.title = ""
        personBack.toolTip = nil
        searchOrigin = nil
        focusResults = false
        empty.clear()
        applyDisplay(ReadingStyle.standard)
        notifications?.cancel()
        presenceTask?.cancel()
        player.reset()
        dock.clear()
        pendingMiniOptions = nil
        if miniWindow != nil { small.clear() }
        updateTransport()
        transfers?.cancel()
        syncButton.reset()
        cancelImages()
        panel?.cancelTasks()
        panel?.removeFromSuperview()
        panel = nil
        books.removeAll()
        layoutTask?.cancel()
        wall.reloadData()
        table.reloadData()
        identity.stringValue = ""
        identity.toolTip = nil
        accountRead?.cancel()
        accountRead = nil
        identityLoaded = false
        profileButton.portrait = nil
        profileButton.title = "账号中心"
        profileButton.setAccessibilityLabel("账号中心")
        profileButton.toolTip = nil
        scopes.title = "全部书库"
        scopes.toolTip = nil
        scopes.setAccessibilityLabel("选择书库范围")
        sections.setLabel("本机下载", forSegment: 4)
        search.stringValue = ""
        status.stringValue = ""
        status.toolTip = nil
    }

    private func showLogin(_ message: String = "") {
        homeRefresh?.cancel()
        browser.isHidden = true
        toolSheet?.dismiss()
        if browserReady { resetBrowser() }
        password.stringValue = ""
        forget.isHidden = true
        busyLogin(false)
        loginView.isHidden = false
        Glass.titlebar(window)
        notice.textColor = message.isEmpty ? .secondaryLabelColor : .systemRed
        notice.stringValue = message.isEmpty ? "密码不会保存。自动登录凭据由系统钥匙串保护。" : message
        window.makeFirstResponder(site.stringValue.isEmpty ? site : user)
    }

    private func restoreLogin() {
        busyLogin(true)
        notice.stringValue = "正在检查自动登录…"
        request = Task {
            do {
                let origin = try await shelf.restore()
                try Task.checkCancellation()
                if origin.isEmpty {
                    if restoreTest { exit(EXIT_FAILURE) }
                    showLogin()
                    if clearedTest { NSApp.terminate(nil) }
                    return
                }
                if clearedTest || (restoreTest && origin != "https://127.0.0.1:" + (ProcessInfo.processInfo.environment["AUDNEXT_SMOKE_PORT"] ?? "")) { exit(EXIT_FAILURE) }
                site.stringValue = origin
                remember.state = .on
                openBrowser(demo: false, label: "账号中心  ·  \(origin)")
            } catch {
                guard !Task.isCancelled else { return }
                if restoreTest || clearedTest { exit(EXIT_FAILURE) }
                showLogin((error as? ShelfError)?.message ?? "自动登录失败，请重新登录")
                forget.isHidden = false
            }
        }
    }

    @objc private func forgetLogin() {
        guard !transitioning else { return }
        busyLogin(true)
        request = Task {
            do {
                try await shelf.forget()
                remember.state = .off
                showLogin()
                notice.stringValue = "已清除本机自动登录凭据"
            } catch {
                showLogin((error as? ShelfError)?.message ?? "清除失败")
                forget.isHidden = false
            }
        }
    }

    @objc private func recoverAccount() {
        guard !transitioning, !loginView.isHidden, window.attachedSheet == nil else { return }
        let address = site.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let username = user.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !address.isEmpty, !username.isEmpty else {
            notice.stringValue = "请先填写站点地址和账号"
            window.makeFirstResponder(address.isEmpty ? site : user)
            return
        }
        var network: UInt64 = 0
        if address.hasPrefix("http://") {
            if let saved = lanConsent, saved.0 == address, saved.1 == aud_network_generation() { network = saved.1 }
            else { network = confirmLAN(address) }
            guard network > 0 else { return }
            lanConsent = (address, network)
            remember.state = .off
        }
        password.stringValue = ""
        notice.stringValue = "请使用当前密码登录"
        libraryTools.show(window, action: "access.open", key: address, value: username, arg: Int64(network))
    }

    @objc private func login() {
        guard !transitioning else { return }
        let address = site.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let username = user.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let secret = password.stringValue
        guard !address.isEmpty, !username.isEmpty, !secret.isEmpty else {
            notice.stringValue = address.isEmpty ? "请填写站点地址" : username.isEmpty ? "请填写账号" : "请填写密码"
            notice.textColor = .systemRed
            window.makeFirstResponder(address.isEmpty ? site : username.isEmpty ? user : password)
            return
        }
        var network: UInt64 = 0
        if address.hasPrefix("http://") {
            if let saved = lanConsent, saved.0 == address, saved.1 == aud_network_generation() { network = saved.1 }
            else { network = confirmLAN(address) }
            guard network > 0 else { return }
            lanConsent = (address, network)
            remember.state = .off
        }
        password.stringValue = ""
        busyLogin(true)
        notice.textColor = .secondaryLabelColor
        notice.stringValue = "正在连接站点…"
        request = Task {
            do {
                let saved = remember.state == .on, recent = saveAccount.state == .on, grant = network
                async let response = self.shelf.login(address, username, secret, remember: saved, recent: recent, network: grant)
                prepareBrowser()
                var check = try await response
                while let pending = check {
                    try Task.checkCancellation()
                    notice.stringValue = pending.step == 2 ? "等待 Telegram 绑定…" : "等待人机验证…"
                    let answer = try await pending.ask(window)
                    notice.stringValue = "正在提交验证…"
                    check = try await shelf.verifyLogin(pending.step,answer)
                }
                try Task.checkCancellation()
                openBrowser(demo: false, label: "\(username)  ·  \(address)")
            } catch {
                await shelf.cancelLogin()
                guard !Task.isCancelled else { return }
                if verifySite || verifyDownload || rememberTest { exit(EXIT_FAILURE) }
                showLogin((error as? ShelfError)?.message ?? "登录失败")
            }
        }
    }

    private func openDemo() {
        guard !transitioning else { return }
        openBrowser(demo: true, label: "10 万本模拟书目 · 本地索引")
    }

    @objc private func openOffline() {
        guard !transitioning else { return }
        busyLogin(true)
        password.stringValue = ""
        notice.textColor = .secondaryLabelColor
        notice.stringValue = "正在打开本机下载…"
        request = Task {
            do {
                try await shelf.openOffline()
                try Task.checkCancellation()
                openBrowser(demo: false, label: "本机下载  ·  重新登录后同步进度", offline: true)
            } catch {
                if verifyOffline { exit(EXIT_FAILURE) }
                showLogin((error as? ShelfError)?.message ?? "无法打开离线书架")
            }
        }
    }

    private func openBrowser(demo: Bool, label: String, offline: Bool = false) {
        prepareBrowser()
        history.dismiss()
        contributor = nil
        searchOrigin = nil
        focusResults = false
        self.demo = demo
        self.offline = offline
        player.offline = offline
        explore.isHidden = demo || offline
        scopes.isHidden = demo || offline
        scopes.title = "全部书库"
        lists.isHidden = demo
        favoriteTracks.isHidden = true
        sortControl.isHidden = true
        readingTools.isHidden = demo
        bell.isHidden = demo || offline
        bell.title = "消息"
        announcementFirst = false
        profileButton.isHidden = demo || offline
        accountButton.isHidden = demo || offline
        syncButton.isHidden = demo || offline
        if !demo && !offline { syncButton.monitor() }
        transitioning = false
        password.stringValue = ""
        user.stringValue = ""
        loginView.isHidden = true
        Glass.titlebar(window)
        Glass.releaseLoginScene()
        window.contentView?.needsDisplay = true
        browser.isHidden = false
        heading.stringValue = demo ? "示例书架" : (offline ? "离线书架" : "我的书架")
        identity.stringValue = offline ? "本机下载 · 离线模式" : "示例书架 · 本地索引"
        identity.toolTip = label
        identity.isHidden = !demo && !offline
        profileButton.title = label.components(separatedBy: "  ·  ").first ?? "账号中心"
        profileButton.setAccessibilityLabel("账号中心 · " + profileButton.title)
        profileButton.toolTip = profileButton.iconOnly ? "账号中心":nil
        allNotes.isHidden = demo
        listeningLog.isHidden = demo
        exitButton.title = demo || offline ? "返回登录" : "退出登录"
        exitButton.isEnabled = true
        table.rowHeight = demo ? 56 : 76
        sections.isHidden = demo || offline
        catalogOptions = 0
        localFilter = 0
        localStatus.selectItem(at: 0)
        localOrder.selectItem(at: 0)
        searchMode = 0
        peopleMode = 0
        pageToken = 0
        recentSearches.isHidden = demo
        currentSection = offline ? 3 : (demo ? 0 : 4)
        sections.setLabel("本机下载", forSegment: 4)
        search.entryHint = demo ? "搜索书名或作者" : (offline ? "搜索本机书名、作者、演播或系列" : "搜书名、作者或粘贴书籍链接")
        search.stringValue = ""
        search.isEnabled = true
        sections.isEnabled = true
        adjustRail(force: true)
        load(0)
        monitorBadge()
        monitorPresence()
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
                remember.state = .off
                showLogin()
                if restoreTest { NSApp.terminate(nil) }
                if verifySite {
                    guard checkStep == 7, books.isEmpty, password.stringValue.isEmpty,
                          browser.isHidden, !loginView.isHidden else { exit(EXIT_FAILURE) }
                    print("AppKit online shelf passed")
                    NSApp.terminate(nil)
                }
            } catch {
                if verifySite || restoreTest { exit(EXIT_FAILURE) }
                showLogin((error as? ShelfError)?.message ?? "未能确认站点退出")
            }
        }
    }

    @objc private func find() {
        if toolSheet?.focusDownloads() == true { return }
        guard window.isKeyWindow, window.attachedSheet == nil, !transitioning || panel != nil else { return }
        if let panel { panel.shortcut("find") }
        else if !browser.isHidden {
            window.makeFirstResponder(search)
            search.selectText(nil)
            showHistory(explicit:false)
            finder.sweep()
        }
    }
    @objc private func searchScopeShortcut(_ item: NSMenuItem) {
        guard window.isKeyWindow, window.attachedSheet == nil, !transitioning, !browser.isHidden,
              !demo, panel == nil, contributor == nil, !search.isComposing, !search.stringValue.contains("://"),
              searchOptions.indices.contains(item.tag), !offline || item.tag == 3 else { return }
        history.dismiss()
        let mode = searchOptions[item.tag]
        if currentSection != (mode == 3 ? 3:2) || (mode != 3 && mode != searchMode) {
            chooseScope(mode)
        }
        window.makeFirstResponder(search)
        search.selectText(nil)
        finder.sweep()
    }
    @objc private func playbackShortcut(_ item: NSMenuItem) {
        if item.tag == 14 && toolSheet?.focusTools() == true { return }
        guard !transitioning || panel != nil, window.attachedSheet == nil, window.isKeyWindow || miniWindow?.isKeyWindow == true else { return }
        switch item.tag {
        case 15 where window.isKeyWindow: panel?.shortcut("focus")
        case 16 where window.isKeyWindow:
            if let panel { panel.shortcut("back") }
            else { _ = leaveSearchLayer() }
        case 14 where !demo && loginView.isHidden: player.tools("tools")
        case 0:
            if window.isKeyWindow, window.immersive, let panel { panel.shortcut("play") }
            else if player.active { player.toggle() }
            else { panel?.shortcut("play") }
        case 1 where window.isKeyWindow: panel?.shortcut("time")
        case 21 where miniWindow?.isKeyWindow == true: small.toggleLine()
        case 2 where miniWindow?.isKeyWindow == true: small.openChapters()
        case 2 where window.isKeyWindow:
            if let panel { panel.shortcut("locate") }
            else { dock.openChapters() }
        case 3 where window.isKeyWindow && !demo && loginView.isHidden:
            if let panel { panel.shortcut("marks") }
            else { libraryTools.show(window, action: "notebook") }
        case 17...20 where !demo && loginView.isHidden:
            let action = ["speed","skip","sound","timer"][item.tag-17]
            if miniWindow?.isKeyWindow == true { small.shortcut(action) }
            else if let panel, action != "timer" || panel.follows { panel.shortcut(action) }
            else if player.active { dock.shortcut(action) }
        case 13: player.addInstant()
        case 4: player.skipSeconds(-1)
        case 5: player.skipSeconds(1)
        case 6: player.command(4)
        case 7: player.command(5)
        case 8:
            if miniWindow?.isKeyWindow == true { small.volumePopup() }
            else if let panel { panel.shortcut("volume") }
            else if player.active { dock.volumePopup() }
        case 9 where window.isKeyWindow: panel?.shortcut("repeat")
        case 10 where player.active:
            if miniWindow?.isKeyWindow == true { showMain() } else { openMini() }
        case 11,12:
            let delta = item.tag == 11 ? -5:5
            if miniWindow?.isKeyWindow == true { small.stepRate(delta) }
            else if let panel { panel.stepRate(delta) }
            else { dock.stepRate(delta) }
        default: break
        }
    }
    @objc private func previous() { if !transitioning && back.isEnabled && pageIndex > 0 { load(pageIndex - 1) } }
    @objc private func next() { if !transitioning && forward.isEnabled { load(pageIndex + 1) } }
    @objc private func reload() { if !transitioning { load(0, fresh: true) } }

    private var searchOptions: [UInt32] { [0, 256, 512, 3] }

    private func connectHistory() {
        history.onManage = { [weak self] in
            guard let self, !transitioning else { return }
            libraryTools.show(window, action:"search.history",arg:currentSection == 3 ? 1:0)
        }
        history.onScope = { [weak self] mode in
            guard let self else { return }
            chooseScope(mode)
            window.makeFirstResponder(search)
        }
        history.onChoice = { [weak self] text,mode in
            guard let self, !transitioning, !browser.isHidden else { return }
            search.stringValue = text
            chooseScope(mode,submit:true)
            finder.sweep()
        }
        history.onFailure = { [weak self] error in
            if (error as? ShelfError)?.signedOut == true { self?.handleError(error) }
            else { self?.status.stringValue = (error as? ShelfError)?.message ?? "无法读取最近搜索" }
        }
        window.catalogEvent = { [weak self] event in
            guard let self, !browser.isHidden, !demo, !transitioning, panel == nil else { return false }
            if event.type == .keyDown {
                if search.isComposing {
                    history.dismiss()
                    return false
                }
                let bare = event.modifierFlags.intersection([.command,.control,.option,.shift]).isEmpty
                if bare, !history.requested, event.keyCode == 126, selectedBook == 0,
                   window.firstResponder === table || window.firstResponder === wall {
                    window.makeFirstResponder(search)
                    search.selectText(nil)
                    finder.sweep()
                    return true
                }
                guard history.requested else { return false }
                if bare && history.handle(event.keyCode,repeating:event.isARepeat) { return true }
                if event.keyCode == 48 || event.modifierFlags.contains(.command) { history.dismiss() }
                return false
            }
            let inside = { (view: NSView) -> Bool in
                !view.isHiddenOrHasHiddenAncestor && view.bounds.contains(view.convert(event.locationInWindow,from:nil))
            }
            if event.type == .leftMouseDown, inside(finder) {
                showHistory(explicit:false)
            } else if !inside(history) && !inside(recentSearches) {
                history.dismiss()
            }
            return false
        }
    }
    func windowDidResignKey(_ notification: Notification) {
        if let resigned = notification.object as? NSWindow, resigned === window {
            history.dismiss()
            finder.needsDisplay = true
        }
    }
    private func showHistory(explicit: Bool) {
        guard !demo, !transitioning, !browser.isHidden, contributor == nil, !search.isComposing,
              explicit || search.stringValue.isEmpty, window.attachedSheet == nil else { return }
        history.show(shelf,under:finder,local:currentSection == 3,offline:offline)
    }

    private func openContributor(_ row: Int) {
        guard !transitioning, contributor == nil, !browser.isHidden, window.attachedSheet == nil,
              retry.isEnabled, peopleMode != 0, books.indices.contains(row) else { return }
        let name = books[row]
        contributor = CatalogContributor(id:name.id,name:name.title,query:search.stringValue,
                                         mode:peopleMode,directory:originHere(selected:name.id))
        searchMode = 0
        catalogOptions = 0
        search.stringValue = ""
        load(0)
    }
    @objc private func returnToPeople() {
        guard let who = contributor, !transitioning, !browser.isHidden else { return }
        contributor = nil
        searchMode = who.mode
        catalogOptions = who.directory.progress
        search.stringValue = who.query
        load(who.directory.page,returning:who.directory)
    }

    /// A search in a person's works is one level below the directory and
    /// does not replace the user's original shelf or its selected book.
    private func refineWorks(editing: Bool) {
        guard let person = contributor else { return }
        if search.stringValue.isEmpty {
            let origin = person.works
            contributor?.works = nil
            if let origin { catalogOptions = origin.progress }
            load(origin?.page ?? 0,returning:origin)
        } else {
            if person.works == nil {
                let origin = originHere()
                contributor?.works = origin
            }
            load(0,editing:editing)
        }
    }

    private func leaveSearchLayer() -> Bool {
        guard !transitioning, !browser.isHidden, !search.isComposing else { return false }
        if history.requested { history.dismiss() }
        else if contributor != nil {
            if search.stringValue.isEmpty { returnToPeople() }
            else {
                search.stringValue = ""
                refineWorks(editing:false)
            }
        } else if searchOrigin != nil { endSearch() }
        else { return false }
        return true
    }

    @objc private func openHistory() {
        if history.requested { history.dismiss() }
        else { showHistory(explicit:true) }
    }
    @objc private func selectScope() {
        guard searchOptions.indices.contains(searchModes.selectedSegment) else { return }
        if discovering {
            guard !transitioning, !search.isComposing else { return }
            discoverTab = searchModes.selectedSegment
            searchMode = discoverTab == 2 ? 256 : discoverTab == 3 ? 512 : 0
            load(0)
        } else { chooseScope(searchOptions[searchModes.selectedSegment]) }
    }
    private func originHere(selected: String? = nil) -> SearchOrigin {
        let id = selected ?? (books.indices.contains(selectedBook) ? books[selectedBook].id : nil)
        return SearchOrigin(section:sections.selectedSegment == 5 ? 5 : currentSection,page:pageIndex,book:id,feature:featured?.id,
                            series:seriesPage,mode:searchMode,progress:catalogOptions,local:localFilter,
                            viewport:(grid ? coverScroll : shelfScroll).anchor(in:books))
    }
    private func rememberSearchOrigin() {
        guard !demo, contributor == nil, searchOrigin == nil, !search.stringValue.isEmpty else { return }
        searchOrigin = originHere()
    }
    @objc private func endSearch() { finishSearch(keepEditing: false) }
    private func finishSearch(keepEditing: Bool) {
        guard !transitioning, !browser.isHidden, panel == nil else { return }
        focusResults = false
        let origin = searchOrigin
        searchOrigin = nil
        search.stringValue = ""
        if let origin {
            currentSection = origin.section
            catalogOptions = origin.progress
            searchMode = origin.mode
            localFilter = origin.local
        }
        if !keepEditing { window.makeFirstResponder(nil) }
        load(origin?.page ?? 0, returning: origin)
    }
    private func performEmpty(_ intent: ShelfMessage.Intent) {
        guard !transitioning, !browser.isHidden, panel == nil else { return }
        switch intent {
        case .reset:
            if !leaveSearchLayer() {
                search.stringValue = ""
                load(0)
            }
        case .removeFilter:
            if currentSection == 3 { localFilter = 0 } else { catalogOptions = 0 }
            load(0)
        case .library: scopePicker()
        case .people: returnToPeople()
        case .books:
            catalogOptions = 0
            chooseScope(0)
        case .search: find()
        case .catalog: allBooks()
        case .transfers: showTransfers()
        case .login: if offline || demo { logout() }
        case .refresh: reload()
        }
    }
    private func showEmptyResults(_ query: String) {
        if (currentSection == 3 && localFilter != 0) || (currentSection == 2 && peopleMode == 0 && catalogOptions != 0) {
            empty.show("当前筛选下没有书目", query.isEmpty ? "试试放宽条件，查看其他书目。":"保留关键词，看看其他条件下的书目。",
                       .removeFilter,icon:"filter",editQuery:!query.isEmpty)
        } else if peopleMode != 0 && !query.isEmpty {
            empty.show(peopleMode == 256 ? "没有匹配的作者":"没有匹配的演播者","试试在书名、作者和演播信息中一起查找。",
                       .books,icon:"search",editQuery:true)
        } else if !query.isEmpty {
            let heading = contributor != nil ? "此人的作品中没有匹配项":currentSection == 3 ?
                "本机下载中没有匹配项":"没有找到相关书目"
            empty.show(heading,currentSection == 3 ? "本次仅检索本机内容。":"可缩短关键词，或检查书名和人名的写法。",
                       .reset,icon:"search",editQuery:true,
                       resetLabel:contributor != nil ? "查看全部作品":searchOrigin != nil ? "结束搜索":"清空关键词")
        } else if contributor != nil {
            empty.show("暂无可听作品","可返回查看其他人的作品。",.people,icon:"library")
        } else if peopleMode != 0 {
            empty.show(peopleMode == 256 ? "当前书库暂无作者":"当前书库暂无演播者","换个书库范围再试。",.library,icon:"library")
        } else if demo {
            empty.show("没有匹配的示例", "可以搜索书名或作者。", .search, icon: "search")
        } else if currentSection == 3 {
            empty.show("暂无本机下载", offline ? "登录后，可在专辑页下载整本书。" : "在专辑页选择下载，之后就能在这里离线收听。",
                       offline ? .login : .transfers, icon: "download")
        } else if currentSection == 0 {
            empty.show("还没有收藏", "在书库中收藏喜欢的专辑，方便下次打开。", .catalog, icon: "heart")
        } else if currentSection == 1 {
            empty.show("还没有在听的书", "开始收听后，可以在这里接着听。", .catalog, icon: "headphones")
        } else if currentSection == 4 {
            empty.show(featured == nil ? "书架等你来填满" : "暂时没有其他书目", "", .catalog, icon: "library", compact: featured != nil)
        } else {
            empty.show("当前书库暂无书目", "可以切换书库范围，或稍后刷新。", .library, icon: "library")
        }
    }
    private func selectFirstSearchResult() {
        guard !books.isEmpty, !browser.isHidden, panel == nil, retry.isEnabled else { return }
        if grid {
            window.makeFirstResponder(wall)
            wall.selectItems(at: [IndexPath(item: 0, section: 0)], scrollPosition: .nearestVerticalEdge)
        } else {
            window.makeFirstResponder(table)
            table.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
            table.scrollRowToVisible(0)
        }
        updateSelection()
    }

    private func chooseScope(_ mode: UInt32, submit: Bool = false) {
        guard !transitioning, !demo, !search.isComposing, !offline || mode == 3 else { return }
        contributor = nil
        rememberSearchOrigin()
        searchMode = mode == 3 ? 0 : mode
        currentSection = mode == 3 ? 3 : 2
        load(0, order: 32 | (submit ? 1024 : 0))
    }
    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        guard control === search, !demo, !textView.hasMarkedText() else { return false }
        if commandSelector == #selector(NSResponder.cancelOperation(_:)), leaveSearchLayer() { return true }
        if commandSelector == #selector(NSResponder.moveDown(_:)) {
            if retry.isEnabled { selectFirstSearchResult() }
            else { focusResults = true }
            return true
        }
        guard commandSelector == #selector(NSResponder.insertNewline(_:)) else { return false }
        finder.sweep()
        if contributor != nil { refineWorks(editing:false) }
        else { chooseScope(currentSection == 3 ? 3 : searchMode, submit: true) }
        return true
    }
    private func configureSearch(_ query: String) {
        let local = currentSection == 3
        let catalog = currentSection == 2
        selectionBar.configure(catalog:catalog && !demo)
        favorite.iconOnly = catalog
        favorite.inset = catalog ? 0 : 13
        let link = query.contains("://")
        if link { searchMode = 0 }
        viewChoice.expanded = catalog && !demo && searchMode == 0
        viewChoice.isHidden = demo || (catalog && searchMode != 0)
        recentSearches.isHidden = demo || contributor != nil
        personBack.isHidden = contributor == nil
        personBack.title = contributor?.name ?? ""
        if let who = contributor {
            personBack.toolTip = (who.mode == 256 ? "返回作者列表 · ":"返回演播者列表 · ") + who.name
            personBack.setAccessibilityLabel(personBack.toolTip)
        } else {
            personBack.toolTip = nil
            personBack.setAccessibilityLabel(nil)
        }
        searchModes.isHidden = demo || offline || link || contributor != nil || !(catalog || (local && !query.isEmpty))
        searchModes.setLabels(discovering ? ["随心听","还没听过","作者","演播者"] : ["书目","作者","演播者","本机"])
        searchModes.setAccessibilityLabel(discovering ? "发现分类":"搜索范围")
        searchModes.selectedSegment = discovering ? discoverTab : local ? 3 : (searchOptions.firstIndex(of: searchMode) ?? 0)
        shuffleDiscovery.isHidden = !discovering || discoverTab != 0
        searchModes.isEnabled = !transitioning
        if discovering || !catalog || searchMode != 0 || link { sortControl.isHidden = true }
        progressModes.isHidden = demo || discovering || (!local && (!catalog || searchMode != 0 || link))
        progressModes.setLabels(local ? ["全部","可离线","任务","需处理"] : ["全部","未开始","在听","已听完"])
        progressModes.setAccessibilityLabel(local ? "下载状态筛选" : "收听进度筛选")
        progressModes.selectedSegment = local ? (localFilter < 4 ? Int(localFilter):-1) : Int(catalogOptions & 3)
        if local { localStatus.selectItem(at:Int(localFilter)) }
        if !demo {
            search.entryHint = contributor != nil ? "在此人的作品中搜索" : local ? "搜索本机书名、作者、演播或系列" :
                (catalog && searchMode == 256 ? "搜索作者" :
                    (catalog && searchMode == 512 ? "搜索演播者" : "搜书名、作者或粘贴书籍链接"))
        }
        localOptions.isHidden = demo || !local
        finder.needsDisplay = true
        sizeCatalog()
    }
    private func changeLocalView(_ selected: UInt32, sorting: Bool) {
        guard currentSection == 3, !demo, !transitioning, !search.isComposing else { return }
        if sorting {
            load(0, order: 64 | (selected == 4 ? 128 : selected << 4))
        } else {
            localFilter = selected
            load(0)
        }
    }
    @objc private func orderBooks() {
        let selected = sortControl.selectedSegment
        guard !transitioning, currentSection == 2, sortKeys.indices.contains(selected) else { return }
        load(0, fresh: true, order: 64 | sortKeys[selected])
    }

    private func showOrder(_ page: BookPage, searching: Bool) {
        var choices: [(String,UInt32)] = [("书名", 4)]
        if searching { choices.insert(("相关度", 0), at: 0) }
        if page.recentSort { choices.append(("最近入库", 16)) }
        sortKeys = choices.map { $0.1 }
        sortControl.setLabels(choices.map { $0.0 })
        sortControl.selectedSegment = sortKeys.firstIndex(of: page.order) ?? 0
        sortControl.isHidden = choices.count < 2
        sortControl.isEnabled = true
        sizeCatalog()
    }

    private func sizeCatalog() {
        guard let featuredHeight, let progressTop, let progressLeft,
              !demo, [2,3].contains(currentSection) else { return }
        let width = window.contentLayoutRect.width - (railCompact ? 76:200) - 45
        let local = currentSection == 3
        let noScope = searchModes.isHidden && personBack.isHidden
        let first: CGFloat = noScope ? 0:225
        let orderWidth: CGFloat = local ? max(210,localOptions.fittingSize.width) :
            (sortControl.isHidden ? 0:max(128,sortControl.fittingSize.width))
        let barWidth: CGFloat = max(local ? 236:247,progressModes.fittingSize.width)
        let wrap = !progressModes.isHidden && width < first + barWidth + orderWidth + 34
        let offset = floor((width - barWidth + first - orderWidth) * 0.5)
        progressLeft.constant = wrap || noScope ? 0:max(first+9,offset)
        progressTop.constant = wrap ? 72:31
        let visible = !searchModes.isHidden || !personBack.isHidden || !localOptions.isHidden
        featuredTop.constant = 13 + (visible ? (wrap ? 82:41):0)
        if featured == nil { featuredHeight.constant = 0 }
        else { sizeHome() }
    }

    @objc private func filterCatalog() {
        let selected = progressModes.selectedSegment
        let local = currentSection == 3
        guard !transitioning, !search.isComposing, local || (currentSection == 2 && searchMode == 0),
              (0...3).contains(selected) else {
            progressModes.selectedSegment = local ? (localFilter < 4 ? Int(localFilter):-1) : Int(catalogOptions & 3)
            return
        }
        if local { changeLocalView(UInt32(selected),sorting:false) }
        else {
            catalogOptions = UInt32(selected)
            load(0)
        }
    }

    @objc private func changeSection() {
        contributor = nil
        searchOrigin = nil
        focusResults = false
        searchMode = 0
        search.stringValue = ""
        search.entryHint = currentSection == 3 ? "搜索本机书名、作者、演播或系列" : "搜书名、作者或粘贴书籍链接"
        load(0)
    }

    func controlTextDidChange(_ notification: Notification) {
        guard !browser.isHidden, !transitioning, !search.isComposing else { return }
        focusResults = false
        if contributor != nil && search.stringValue.contains("://") { contributor = nil }
        if contributor != nil { refineWorks(editing:true); return }
        if search.stringValue.isEmpty && searchOrigin != nil { finishSearch(keepEditing: true); return }
        rememberSearchOrigin()
        if !demo && currentSection != 3 { currentSection = 2 }
        load(0, editing: true)
    }

    private func cancelImageRequests() {
        coverPump?.cancel()
        coverPump = nil
        queuedCovers.removeAll()
        for job in images.values { job.cancel() }
        images.removeAll()
    }
    private func cancelImages() {
        hideFeatured()
        cancelImageRequests()
        thumbnails.removeAll()
    }

    @objc private func resumeSelection() {
        let row = selectedBook
        guard !demo, !transitioning, !browser.isHidden, retry.isEnabled, panel == nil,
              peopleMode == 0, books.indices.contains(row), books[row].quickPlay else { return }
        playOnShelf(books[row].id)
    }

    @objc private func openAlbum() {
        let row = selectedBook
        guard !demo, !transitioning, retry.isEnabled, panel == nil, books.indices.contains(row) else { return }
        if peopleMode != 0 {
            openContributor(row)
        } else {
            loadAlbum(books[row].id)
        }
    }

    private func playOnShelf(_ id: String) {
        guard !demo, !transitioning, !browser.isHidden, panel == nil, retry.isEnabled,
              window.attachedSheet == nil, !id.isEmpty else { return }
        if player.isPlayingBook(id) {
            player.toggle()
            return
        }
        let prior = status.stringValue
        loadingNotice?.cancel()
        request?.cancel()
        transfers?.cancel()
        transitioning = true
        status.stringValue = "正在准备播放…"
        let inputs: [NSControl] = [search, sections, retry, favorite, details, playSelected,
                                   back, forward, exitButton, table, localStatus, localOrder]
        for v in inputs { v.isEnabled = false }
        request = Task {
            defer {
                if !Task.isCancelled {
                    transitioning = false
                    for v in inputs { v.isEnabled = true }
                    back.isEnabled = pageIndex > 0
                    forward.isEnabled = hadNextPage
                    updateSelection()
                }
            }
            do {
                let (book,state) = try await shelf.startOnShelf(id, probe: verifySite || verifyOffline)
                try Task.checkCancellation()
                player.followShelf(book, current: state)
                status.stringValue = prior
            } catch {
                guard !Task.isCancelled else { return }
                if (error as? ShelfError)?.signedOut == true {
                    showLogin((error as? ShelfError)?.message ?? "请重新登录")
                    return
                }
                status.stringValue = (error as? ShelfError)?.message ?? "无法播放这本书"
            }
            if !verifySite && !verifyOffline {
                monitorDownloads(currentSection == 3, query: search.stringValue, index: pageIndex)
            }
        }
    }

    // Resolve the real on-screen source after the detail request succeeds.
    // A failed request or a reused list item never borrows another cover.
    private func coverSource(for album: Album, id: String?, banner: Bool) -> NSView? {
        guard Glass.moves, album.artwork != nil, window.isVisible else { return nil }
        guard let id else {
            guard player.album?.key == album.key, !dock.isHidden else { return nil }
            return dock.coverView
        }
        guard album.key.hasPrefix(id+"/"), !browser.isHidden, peopleMode == 0 else { return nil }
        if banner { return featured?.id == id ? featuredCard.artwork : nil }
        guard let row = books.firstIndex(where: { $0.id == id }) else { return nil }
        return displayedJacket(row)
    }

    private func displayedJacket(_ row: Int) -> ShelfCover? {
        guard books.indices.contains(row), let image = thumbnails[books[row].id]?.image else { return nil }
        if grid {
            guard let tile = wall.tile(row), tile.hasCover(image) else { return nil }
            return tile.coverView
        }
        guard let cell = table.view(atColumn:0,row:row,makeIfNecessary:false) as? BookCell,
              cell.art.image === image else { return nil }
        return cell.art
    }

    private func clearCoverSource() {
        shelfCover = nil
        shelfPicture = nil
        returnFlight.stop()
    }

    private func loadAlbum(_ id: String?, banner: Bool = false) {
        if let id, currentSection == 3, let book = books.first(where: { $0.id == id }),
           book.local.state != 0 && book.local.resolved == 0 {
            libraryTools.show(window,action:"transfers",key:"title",value:book.title)
            return
        }
        clearCoverSource()
        loadingNotice?.cancel()
        request?.cancel()
        transitioning = true
        transfers?.cancel()
        syncButton.reset()
        featureLoad?.cancel()
        cancelImageRequests()
        layoutTask?.cancel()
        status.stringValue = "正在读取专辑…"
        for control: NSControl in [search, sections, retry, favorite, details, playSelected, back, forward, exitButton, table] {
            control.isEnabled = false
        }
        request = Task {
            do {
                let album = try await shelf.album(id)
                try Task.checkCancellation()
                let root = body
                let view = AlbumPanel(shelf: shelf, album: album, offline: offline,
                                      controller: player, verify: (verifySite || verifyOffline) && !backgroundTest) { [weak self] error in
                    self?.returnToShelf(error)
                }
                var source: NSRect?
                if let cover = coverSource(for:album,id:id,banner:banner), CoverTransition.visible(cover,in:window) {
                    shelfCover = cover
                    shelfPicture = CoverTransition.picture(cover)
                    source = cover.convert(CoverTransition.artwork(cover),to:nil)
                }
                panel = view
                browser.isHidden = true
                view.frame = root.bounds
                view.autoresizingMask = [.width, .height]
                root.addSubview(view)
                window.makeFirstResponder(view)
                updateTransport()
                if let source {
                    window.contentView?.layoutSubtreeIfNeeded()
                    view.revealAlbum(fromWindow:source)
                }
                if verifyOffline, id != nil { snapshot(window,"arrival") {} }
                if backgroundTest && id == nil {
                    guard view.follows, player.status.state == 2, miniWindow?.isVisible != true else { exit(EXIT_FAILURE) }
                    print("AppKit background, floating controls and return to full player passed")
                    if verifySite { returnToShelf(nil) } else { NSApp.terminate(nil) }
                    return
                }
                if verifyDownload { view.checkDownload() }
                if verifySite || verifyOffline { view.checkPlayer() }
            } catch {
                if !Task.isCancelled { returnToShelf(error) }
            }
        }
    }

    private func returnToShelf(_ error: Error?) {
        let source = error == nil && shelfCover != nil ? panel?.exitCoverFrame() : nil
        panel?.cancelTasks()
        panel?.removeFromSuperview()
        panel = nil
        browser.isHidden = false
        // Playback may have changed while all shelf cells were hidden.
        indicatedState = -1
        updateTransport()
        if let source, let cover = shelfCover, let image = shelfPicture,
           CoverTransition.picture(cover) === image, let host = window.contentView {
            host.layoutSubtreeIfNeeded()
            if CoverTransition.visible(cover,in:window) {
                returnFlight.move(from:host.convert(source,from:nil),to:cover,in:host,entering:false)
            }
        }
        shelfCover = nil
        shelfPicture = nil
        transitioning = false
        for control: NSControl in [search, sections, retry, favorite, details, playSelected, back, forward, exitButton, table] {
            control.isEnabled = true
        }
        if let error { handleError(error) }
        else if (verifySite || verifyOffline) && !backgroundTest {
            backgroundTest = true
            lastFrames = player.status.audible
            load(pageIndex)
        }
        else if verifySite { logout() }
        else if verifyOffline { NSApp.terminate(nil) }
        else {
            if !offline { syncButton.monitor() }
            load(pageIndex, preserve: true)
        }
    }

    private func lockPage() {
        selectionBar.reset()
        clearCoverSource()
        pageToken = 0
        peopleMode = 0
        transfers?.cancel()
        loadingNotice?.cancel()
        empty.clear()
        cancelImages()
        details.isHidden = true
        playSelected.isHidden = true
        back.isEnabled = false
        forward.isEnabled = false
        retry.isEnabled = false
        favorite.isHidden = true
        books = []
        layoutTask?.cancel()
        viewChoice.enabled = false
        wall.deselectAll(nil)
        wall.reloadData()
        table.deselectAll(nil)
        table.reloadData()
    }

    private func handleError(_ error: Error) {
        if verifySite || verifyUI || verifyDownload || verifyOffline { exit(EXIT_FAILURE) }
        let message = (error as? ShelfError)?.message ?? "读取失败，请刷新重试"
        if (error as? ShelfError)?.signedOut == true {
            showLogin(message)
        } else {
            lockPage()
            // The preference may have been saved even when fetching the
            // new page failed. Only a successful page confirms the order.
            sortControl.isHidden = true
            sortControl.isEnabled = true
            sizeCatalog()
            retry.isEnabled = true
            status.stringValue = message
            empty.show("书架暂时无法读取",message,.refresh,icon:"rotate-cw")
        }
    }

    @objc private func setFavorite() {
        let row = selectedBook
        guard !transitioning, retry.isEnabled, books.indices.contains(row), let value = books[row].favorite else { return }
        let book = books[row]
        transitioning = true
        sections.isEnabled = false
        search.isEnabled = false
        exitButton.isEnabled = false
        let inline = currentSection == 2
        let previous = status.stringValue
        if inline {
            history.dismiss()
            favorite.isEnabled = false
        } else { lockPage() }
        status.stringValue = "正在更新收藏…"
        request = Task {
            do {
                try await shelf.favorite(book.id, enabled: !value)
                try Task.checkCancellation()
                if inline, currentSection == 2, books.indices.contains(row), books[row].id == book.id {
                    books[row].favorite = !value
                    pageToken = 0
                    if let visible = visibleActions(row) {
                        bind(visible,to:row)
                        visible.acknowledgeSave()
                    }
                    updateSelection()
                    status.stringValue = previous
                } else {
                    load(currentSection == 0 ? 0 : pageIndex)
                }
            } catch {
                if !Task.isCancelled { handleError(error) }
            }
            transitioning = false
            favorite.isEnabled = true
            sections.isEnabled = true
            search.isEnabled = true
            exitButton.isEnabled = true
            if verifySite && inline { checkOnline() }
        }
    }

    private func finishHome() {
        homeRefresh?.cancel()
        homeRefresh = Task { [weak self, shelf] in
            while !Task.isCancelled {
                let state = await shelf.homeStatus()
                guard state != 0, !Task.isCancelled, let self, self.currentSection == 4,
                      !self.browser.isHidden else { return }
                if state == 2 && self.retry.isEnabled && !self.transitioning {
                    self.load(0, preserve: true)
                    return
                }
                try? await Task.sleep(nanoseconds: 150_000_000)
            }
        }
    }

    private func load(_ index: UInt32, editing: Bool = false, fresh: Bool = false, order: UInt32 = 32,
                      preserve: Bool = false, returning origin: SearchOrigin? = nil) {
        homeRefresh?.cancel()
        request?.cancel()
        transfers?.cancel()
        loadingNotice?.cancel()
        history.dismiss()
        returnSearch.isHidden = searchOrigin == nil || contributor != nil
        let query = search.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let section = demo ? nil : UInt32(max(0, currentSection))
        let id = preserve && books.indices.contains(selectedBook) ? books[selectedBook].id : origin?.book
        let homeOrigin = origin ?? (preserve && section == 4
            ? originHere(selected: id) : nil)
        if !preserve {
            lockPage()
        } else {
            retry.isEnabled = false
            back.isEnabled = false
            forward.isEnabled = false
            details.isHidden = true
            playSelected.isHidden = true
            favorite.isHidden = true
        }
        configureSearch(query)
        let applied: UInt32
        if discovering && searchMode == 0 {
            applied = discoverTab == 1 ? UInt32(AUD_DISCOVER_NEW) : UInt32(AUD_DISCOVER_MIX)
        } else {
            applied = section == 2 ? catalogOptions | order | searchMode :
                (section == 3 ? localFilter | order : order & 1024)
        }
        let restoreTrail = origin != nil && index > 0 && section != 3
        let filters: UInt32 = applied | (fresh ? 8 : 0) | (restoreTrail ? UInt32(AUD_RETURN_PAGE):0)
        let person = contributor
        transferButton.isHidden = demo || (currentSection != 3 && currentSection != 1)
        transferButton.title = currentSection == 1 ? "管理记录" : "下载管理"
        transferButton.toolTip = currentSection == 1 ? "管理在听和已听完的书目" : "暂停、续传、优先下载和更新离线许可"
        if !demo && !offline { heading.stringValue = discovering ? "发现" : ["专辑收藏", "在听", "书库", "本机下载", "首页"][currentSection] }
        if contributor != nil { heading.stringValue = "作品" }
        else if !returnSearch.isHidden { heading.stringValue = currentSection == 3 ? "本机搜索" : "搜索" }
        else if offline { heading.stringValue = "离线书架" }
        sortControl.isEnabled = false
        status.toolTip = nil
        let waiting: String? = section == 2 ?
            (searchMode == 256 ? "正在查找作者…" : searchMode == 512 ? "正在查找演播者…" :
                person != nil ? "正在查找作品…" : query.isEmpty ? "正在读取书库…" : "正在搜索书目…") :
            section == 3 && !query.isEmpty ? "正在搜索本机下载…" : nil
        status.stringValue = waiting ?? (query.isEmpty ? "正在读取书架…" : "正在搜索…")
        if !preserve {
            loadingNotice = Task { [weak self] in
                try? await Task.sleep(nanoseconds: editing ? 380_000_000 : 210_000_000)
                guard let self, !Task.isCancelled, !self.browser.isHidden,
                      !self.retry.isEnabled, self.empty.isHidden else { return }
                self.empty.wait(searching:!query.isEmpty,catalog:waiting)
            }
        }
        request = Task {
            do {
                if editing {
                    try await Task.sleep(nanoseconds: demo ? 80_000_000 : (section == 3 ? 60_000_000 : 180_000_000))
                }
                if section == 4, index == 0, !fresh, !preserve, query.isEmpty,
                   let preview = try? await shelf.panel("home.preview"), !preview.note.isEmpty {
                    try Task.checkCancellation()
                    empty.wait(preview.note)
                    if !preview.title.isEmpty { status.stringValue = preview.title }
                }
                let page = try await shelf.page(query, index: index, section: section, options: filters, contributor:person)
                try Task.checkCancellation()
                loadingNotice?.cancel()
                empty.clear()
                player.timerOptions = page.timerOptions
                if !demo { configureMini(page.miniOptions, initial: true) }
                applyDisplay(page.style)
                if section == 3 {
                    localStatus.selectItem(at: Int(localFilter))
                    localOrder.selectItem(at: Int(page.order))
                    sizeCatalog()
                }
                if section == 3 && page.books.isEmpty && index > 0 { load(index - 1); return }
                let retained = preserve && page.token != 0 && page.token == pageToken && page.grid == grid
                if preserve && !retained {
                    let kept = thumbnails.filter { page.retainedCovers.contains($0.key) }
                    lockPage()
                    thumbnails = kept
                    configureSearch(query)
                }
                let previousIndex = pageIndex
                pageToken = page.token
                pageIndex = page.index
                peopleMode = page.people
                if !retained {
                    books = page.books
                    if section == 4 && index == 0 {
                        let links = try? await shelf.panel("home.links")
                        await shelf.warmHome()
                        try Task.checkCancellation()
                        showHomeLinks(links?.actions ?? [])
                    }
                }
                if !demo && !offline {
                    scopes.title = page.scope
                    scopes.setAccessibilityLabel("选择书库范围 · " + page.scope)
                    favoriteTracks.isHidden = !page.supportsTracks
                    if section == 2 && !discovering && peopleMode == 0 && !query.contains("://") { showOrder(page, searching: !query.isEmpty) }
                }
                if retained {
                    if let feature = featured, featuredCard.artwork.image == nil { showFeatured(feature) }
                    for row in books.indices {
                        let visible = grid ? wall.tile(row) != nil :
                            table.view(atColumn: 0, row: row, makeIfNecessary: false) != nil
                        if visible { requestCover(row) }
                    }
                    updateSelection()
                } else {
                    if section == 4 { populateHome(returning: homeOrigin) }
                    if section == 3 { populateDownloads(preferred:origin?.feature) }
                    let restore = id.flatMap { chosen in books.firstIndex(where: { $0.id == chosen }) }
                    displayBooks(asGrid: page.grid, selected: restore ?? -1)
                    if let anchor = homeOrigin, anchor.page == pageIndex, let spot = anchor.viewport {
                        window.contentView?.layoutSubtreeIfNeeded()
                        (grid ? coverScroll : shelfScroll).restore(spot,in:books)
                    }
                    if section == 2 || searchOrigin != nil || origin != nil {
                        let direction = origin != nil || pageIndex < previousIndex ? -1:pageIndex > previousIndex ? 1:0
                        revealCatalog(grid ? coverScroll:shelfScroll,direction:direction)
                    }
                }
                back.isEnabled = pageIndex > 0
                hadNextPage = page.hasNext
                forward.isEnabled = page.hasNext
                back.isHidden = pageIndex == 0 && !page.hasNext && section != 3
                forward.isHidden = back.isHidden
                retry.isEnabled = true
                if focusResults {
                    focusResults = false
                    if window.firstResponder === search.currentEditor() { selectFirstSearchResult() }
                }
                if books.isEmpty {
                    showEmptyResults(query)
                    status.stringValue = "共 0 本"
                } else {
                    status.stringValue = "第 \(pageIndex + 1) 页 · 本页 \(books.count) 本"
                }
                if section == 4 && featured != nil && books.isEmpty {
                    status.stringValue = "共 1 本"
                }
                if section == 4 && !page.counts.isEmpty {
                    status.stringValue = page.counts
                }
                if section == 2 {
                    selectionBar.position(page.counts,index:pageIndex,more:page.hasNext)
                    if query.contains("://") {
                        status.stringValue = "来自书籍分享  ·  双击查看专辑"
                    } else {
                        let unit = peopleMode == 256 ? "位作者" : peopleMode == 512 ? "位演播者" : "本"
                        let summary = page.hasNext || pageIndex > 0 ? "本页" : query.isEmpty ? "共" : "找到"
                        status.stringValue = "\(summary) \(books.count) \(unit)"
                    }
                    updateSelection()
                }
                if section == 3 {
                    let totals = try await shelf.download()
                    try Task.checkCancellation()
                    showTotals(totals)
                }
                if launchTime != nil {
                    mark("main_to_first_page")
                    launchTime = nil
                }
                readIdentity()
                if section == 4 && index == 0 { finishHome() }
                if verifyUI { checkDemo(query) }
                if backgroundTest { checkBackground(); return }
                if rememberTest || restoreTest {
                    guard books.count == 1 && books[0].favorite == true && password.stringValue.isEmpty else { exit(EXIT_FAILURE) }
                    // Wait for the real rail to receive the authenticated name and picture.
                    return
                }
                if verifySite { checkOnline() }
                if verifyDownload || verifyOffline {
                    if verifyOffline && query == "未收录的示例" {
                        guard books.isEmpty, !empty.isHidden, searchOrigin != nil else { exit(114) }
                        await withCheckedContinuation { done in snapshot(window,"empty") { done.resume() } }
                        checkedEmptySearch = true
                        endSearch()
                        return
                    }
                    if verifyDownload && section == 2 {
                        await previewCatalog()
                    } else if verifyDownload && (section == 0 || section == 4) {
                        guard grid, featured != nil, books.count == 5, wall.numberOfItems(inSection: 0) == 5 else { exit(91) }
                        if let featured { await images[featured.id]?.value }
                        await withCheckedContinuation { done in snapshot(window, "home") { done.resume() } }
                        if let featured, let row = books.firstIndex(where: { $0.id == featured.id }),
                           let tile = wall.tile(row) {
                            guard let cover = featuredCard.artwork.image, tile.hasCover(cover) else { exit(130) }
                        }
                        // Exercise a real selection and the independent hover on a
                        // second thumbnail, without moving the system pointer.
                        let path = IndexPath(item:0,section:0)
                        wall.selectItems(at:[path],scrollPosition:.nearestVerticalEdge)
                        updateSelection()
                        if let tile = wall.tile(2) {
                            tile.view.layoutSubtreeIfNeeded()
                            let original = tile.coverView.frame
                            let at = tile.coverView.convert(NSPoint(x:31,y:55),to:nil)
                            if let event = NSEvent.mouseEvent(with:.mouseMoved,location:at,modifierFlags:[],
                                timestamp:ProcessInfo.processInfo.systemUptime,windowNumber:window.windowNumber,
                                context:nil,eventNumber:0,clickCount:0,pressure:0) {
                                tile.actions.mouseEntered(with:event)
                                coverScroll.mouseMoved(with:event)
                                tile.coverView.mouseMoved(with:event)
                                await withCheckedContinuation { done in snapshot(window,"browse") { done.resume() } }
                                guard !original.isEmpty, tile.coverView.frame == original else { exit(246) }
                                tile.actions.mouseExited(with:event)
                                tile.coverView.mouseExited(with:event)
                                coverScroll.mouseExited(with:event)
                            }
                        }
                        wall.deselectItems(at:[path])
                        updateSelection()
                        await featuredCard.previewTurn()
                        guard featureIndex == 0 else { exit(133) }
                        if ProcessInfo.processInfo.environment["AUDNEXT_TEST_TRANSPARENCY"] == "1" {
                            for (key, flag) in [("classic", AUD_MATERIAL_CLASSIC), ("opaque", AUD_MATERIAL_OPAQUE)] {
                                guard aud_material_set(7, flag) == 1 else { exit(122) }
                                Glass.refresh()
                                guard !Glass.clear else { exit(122) }
                                await withCheckedContinuation { done in snapshot(window, key) { done.resume() } }
                            }
                            guard aud_material_set(7, 0) == 1 else { exit(122) }
                            Glass.refresh()
                        }
                        rotateFeature(featuredCard.next)
                        switchFeed()
                        guard listening.count == 3, featureIndex == 1, books.count == 2, seriesPage else { exit(103) }
                        // Drive the native reflection, without moving the system pointer.
                        let button = featuredCard.more
                        let hover = NSEvent.mouseEvent(with: .mouseMoved, location: button.convert(NSPoint(x: 17, y: 5), to: nil),
                            modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                            context: nil, eventNumber: 0, clickCount: 0, pressure: 0)
                        if let hover { button.mouseEntered(with: hover) }
                        await withCheckedContinuation { done in snapshot(window, "series") { done.resume() } }
                        if let hover { button.mouseExited(with: hover) }
                        rotateFeature(featuredCard.previous)
                        switchFeed()
                        guard featureIndex == 0, books.count == 5 else { exit(103) }
                        let bounds = window.frame
                        window.setContentSize(NSSize(width: 768, height: 546))
                        await withCheckedContinuation { done in snapshot(window, "narrow") { done.resume() } }
                        guard railCompact, featureIndex == 0, books.count == 5 else { exit(116) }
                        window.setFrame(bounds, display: true)
                        try await libraryTools.preview(window)
                        _ = try await shelf.panel("appearance.theme",arg: 2)
                        _ = try await shelf.panel("appearance.font",arg: 120)
                        _ = try await shelf.panel("appearance.cover",arg: 156)
                        let night = await shelf.displayStyle()
                        guard night.percent == 120, night.cover == 156, night.theme == 2 else { exit(97) }
                        applyDisplay(night,refresh:true)
                        await withCheckedContinuation { done in snapshot(window, "night") { done.resume() } }
                        _ = try await shelf.panel("appearance.reset")
                        applyDisplay(await shelf.displayStyle(), refresh: true)
                        openDiscover()
                    } else {
                        guard books.count == (verifyOffline && query.isEmpty ? 4 : 1), books[0].id == "10000000-0000-4000-8000-000000000043",
                              !verifyOffline || (section == 3 && books[0].subtitle.contains("已下载"))
                        else { exit(EXIT_FAILURE) }
                        if verifyOffline && checkedEmptySearch && query.isEmpty {
                            guard selectedBook == 0, searchOrigin == nil else { exit(115) }
                        }
                        selectFirstSearchResult()
                        if verifyOffline && search.stringValue.isEmpty {
                            if !checkedEmptySearch {
                                guard featured?.id == books[0].id, !featuredCard.isHidden,
                                      books[1].local.state == 3, books[0].quickPlay else { exit(210) }
                                await withCheckedContinuation { done in snapshot(window,"offline") { done.resume() } }
                            }
                            search.stringValue = checkedEmptySearch ? "森林" : "未收录的示例"
                            controlTextDidChange(Notification(name: NSControl.textDidChangeNotification))
                        } else if verifyOffline {
                            snapshot(window, "shelf") { [weak self] in self?.checkInlinePlayback() }
                        } else {
                            exit(204)
                        }
                    }
                } else if !demo && !verifySite {
                    monitorDownloads(section == 3, query: query, index: index)
                }
            } catch {
                if !Task.isCancelled { handleError(error) }
            }
        }
    }

    private func showTotals(_ value: DownloadSnapshot) {
        let filtered = !search.stringValue.isEmpty || localFilter != 0
        let page = pageIndex > 0 || hadNextPage ? "第 \(pageIndex + 1) 页" : ""
        let count = filtered ? (page.isEmpty ? "匹配 \(books.count) 本" : "本页匹配 \(books.count) 本") : ""
        status.stringValue = [page,count,filtered ? "本机" + value.text : value.text]
            .filter { !$0.isEmpty }.joined(separator: "  ·  ")
    }

    // Refresh visible rows in place. License expiry and playback can change
    // the available controls even after the last transfer has finished.
    private func monitorDownloads(_ local: Bool, query: String, index: UInt32) {
        transfers = Task {
            do {
                repeat {
                    if backgroundItem != nil {
                        try await Task.sleep(nanoseconds: 1_000_000_000)
                        continue
                    }
                    let value = try await shelf.download()
                    try Task.checkCancellation()
                    let count = value.pending
                    sections.setLabel(count > 0 ? "本机下载 (\(count))" : "本机下载", forSegment: 4)
                    if local && window.attachedSheet == nil {
                        showTotals(value)
                        let page = try await shelf.page(query, index: index, section: 3, options: localFilter)
                        try Task.checkCancellation()
                        guard !transitioning, currentSection == 3, panel == nil else { return }
                        guard page.books.count == books.count,
                              zip(page.books, books).allSatisfy({ pair in
                                  pair.0.id == pair.1.id && pair.0.title == pair.1.title
                              }) else {
                            load(index, preserve: true)
                            return
                        }
                        hadNextPage = page.hasNext
                        forward.isEnabled = page.hasNext
                        for row in books.indices {
                            let book = page.books[row]
                            guard book.local.played != books[row].local.played || book.local.due != books[row].local.due ||
                                  book.local.resolved != books[row].local.resolved || book.local.state != books[row].local.state || book.local.bytes_fraction != books[row].local.bytes_fraction ||
                                  book.subtitle != books[row].subtitle || book.progress != books[row].progress ||
                                  book.quickPlay != books[row].quickPlay || book.duration != books[row].duration else { continue }
                            books[row] = book
                            if grid {
                                wall.tile(row)?.updateProgress(book)
                            } else {
                                let cell = table.view(atColumn: 0, row: row, makeIfNecessary: false) as? BookCell
                                cell?.updateProgress(book)
                            }
                            if let actions = visibleActions(row) { bind(actions, to: row) }
                            if row == selectedBook { updateSelection() }
                        }
                        populateDownloads()
                    }
                    if !local && count == 0 { return }
                    let delay: UInt64 = count > 0 ? 800_000_000 : (player.active ? 10_000_000_000 : 60_000_000_000)
                    try await Task.sleep(nanoseconds: delay)
                } while !Task.isCancelled
            } catch {
                if !Task.isCancelled { handleError(error) }
            }
        }
    }

    @objc private func toggleLayout() { chooseLayout(grid ? "0":"1") }

    private func chooseLayout(_ choice: String) {
        guard !demo, !transitioning, !search.isComposing, retry.isEnabled, layoutButton.isEnabled,
              !browser.isHidden, peopleMode == 0, panel == nil else { return }
        history.dismiss()
        viewChoice.enabled = false
        let section = currentSection
        layoutTask = Task {
            do {
                let answer = try await shelf.panel("layout", key:choice, arg:Int64(section))
                let style = await shelf.displayStyle()
                try Task.checkCancellation()
                guard answer.navigate == "layout", currentSection == section, panel == nil else { return }
                changeLayout(answer.flags != 0,style:style)
            } catch {
                guard !Task.isCancelled else { return }
                viewChoice.enabled = true
                if (error as? ShelfError)?.signedOut == true { handleError(error) }
                else { status.stringValue = (error as? ShelfError)?.message ?? "无法切换视图" }
            }
        }
    }

    private func changeLayout(_ next: Bool, style: AudDisplay) {
        let selection = selectedBook
        let anchor = (grid ? coverScroll:shelfScroll).anchor(in:books)
        let catalog = currentSection == 2
        let host = window.contentView
        let jacket = catalog && Glass.moves ? displayedJacket(selection) : nil
        let image = jacket?.image
        let scene = jacket?.scene
        let source = host.flatMap { root in jacket.flatMap { returnFlight.layoutSource($0,in:root) } }
        // Keep an already authorized thumbnail while a larger version
        // arrives. The layout change invalidated any outstanding tickets.
        cancelImageRequests()
        applyDisplay(style)
        if next && !catalog { for book in books { thumbnails.removeValue(forKey:book.id) } }
        displayBooks(asGrid:next,selected:selection)
        let scroll = grid ? coverScroll : shelfScroll
        host?.layoutSubtreeIfNeeded()
        if selection < 0, let anchor { scroll.restore(anchor,in:books) }
        guard catalog else { return }
        if let source, let image, let host, let target = displayedJacket(selection),
           target.image === image, CoverTransition.visible(target,in:window) {
            returnFlight.move(from:source,to:target,in:host,entering:next,swapping:true,scene:scene)
        } else { revealCatalog(scroll) }
    }

    private func displayBooks(asGrid: Bool, selected: Int) {
        grid = asGrid && !demo
        viewChoice.isHidden = demo || peopleMode != 0
        viewChoice.enabled = !books.isEmpty && peopleMode == 0
        viewChoice.update(grid:grid)
        layoutButton.toolTip = grid ? "切换到列表" : "切换到封面网格"
        layoutButton.glyph = grid ? "list" : "grid"
        shelfScroll.isHidden = grid
        coverScroll.isHidden = !grid
        table.reloadData()
        wall.reloadData()
        if !books.isEmpty {
            if grid {
                let path = IndexPath(item: max(0, selected), section: 0)
                if selected >= 0 { wall.selectItems(at: [path], scrollPosition: .nearestVerticalEdge) }
                else { wall.scrollToItems(at: [path], scrollPosition: .top) }
            } else {
                if selected >= 0 { table.selectRowIndexes(IndexSet(integer: selected), byExtendingSelection: false) }
                table.scrollRowToVisible(max(0, selected))
            }
        }
        updateSelection()
    }

    func collectionView(_ collectionView: NSCollectionView, numberOfItemsInSection section: Int) -> Int {
        grid ? books.count : 0
    }
    func collectionView(_ collectionView: NSCollectionView, itemForRepresentedObjectAt path: IndexPath) -> NSCollectionViewItem {
        let item = collectionView.makeItem(withIdentifier: CoverTile.key, for: path)
        guard let tile = item as? CoverTile, books.indices.contains(path.item) else { return item }
        let book = books[path.item]
        tile.display(book, cover: thumbnails[book.id])
        bind(tile.actions, to: path.item)
        requestCover(path.item)
        return tile
    }
    func collectionView(_ collectionView: NSCollectionView, didSelectItemsAt paths: Set<IndexPath>) {
        if grid { updateSelection() }
    }
    func collectionView(_ collectionView: NSCollectionView, didDeselectItemsAt paths: Set<IndexPath>) {
        if grid { updateSelection() }
    }

    private func needsImage(_ id: String) -> Bool {
        guard let thumb = thumbnails[id] else { return true }
        return currentSection == 2 && grid && !thumb.large
    }
    private func requestCover(_ row: Int) {
        guard !demo, !transitioning, books.indices.contains(row), peopleMode == 0 || books[row].portrait else { return }
        let id = books[row].id
        guard needsImage(id), images[id] == nil else { return }
        queuedCovers.insert(row)
        if coverPump == nil, images.count < 4 {
            // Let the list finish its layout and any Back restoration first.
            coverPump = Task { [weak self] in
                guard let self, !Task.isCancelled else { return }
                coverPump = nil
                startVisibleCovers()
            }
        }
    }

    private func startVisibleCovers() {
        guard !queuedCovers.isEmpty, images.count < 4 else { return }
        let selected = selectedBook
        let scroll = grid ? coverScroll:shelfScroll
        var visible = Set<Int>()
        for row in queuedCovers where books.indices.contains(row) && scroll.containsRow(row) {
            visible.insert(row)
        }
        // Keep the reader queue short so a rapid scroll can reprioritize
        // the next cover without disturbing a session refresh in progress.
        func rank(_ row: Int) -> Int { row == selected ? 0 : visible.contains(row) ? 1:2 }
        let order = queuedCovers.sorted {
            rank($0) == rank($1) ? $0 < $1 : rank($0) < rank($1)
        }
        for row in order {
            if images.count >= 4 { break }
            queuedCovers.remove(row)
            guard books.indices.contains(row), needsImage(books[row].id) else { continue }
            requestImage(books[row].id)
        }
    }

    // The banner and a tile can represent the same book. A reader token
    // is consumed once, so deliver the image to every live occurrence.
    private func requestImage(_ id: String) {
        guard images[id] == nil else { return }
        images[id] = Task {
            do {
                defer {
                    if !Task.isCancelled {
                        images[id] = nil
                        startVisibleCovers()
                    }
                }
                let data = try await shelf.thumbnail(id)
                try Task.checkCancellation()
                guard let data, let cover = NSImage(data: data) else { return }
                let rows = books.indices.filter { books[$0].id == id }
                guard featured?.id == id || !rows.isEmpty else { return }
                let item = ShelfThumbnail(image:cover,bytes:data,large:grid)
                let previous = thumbnails.updateValue(item,forKey:id)
                if let previous { returnFlight.upgrade(previous.image,to:cover) }
                if currentSection == 2, peopleMode == 0, rows.contains(selectedBook) {
                    selectionBar.select(books[selectedBook],cover:item)
                }
                if featured?.id == id {
                    featureLoad?.cancel()
                    featureLoad = nil
                    featureImages.removeAll { $0.id == id }
                    if featureImages.count == 4 { featureImages.removeFirst() }
                    featureImages.append((id,data))
                    featuredCard.setCover(cover,bytes:data,animate:true)
                }
                for row in rows {
                    if grid { wall.tile(row)?.show(item) }
                    else if let v = table.view(atColumn: 0, row: row, makeIfNecessary: false) as? ContributorCell {
                        v.show(cover)
                    } else if let v = table.view(atColumn: 0, row: row, makeIfNecessary: false) as? BookCell {
                        v.art.display(item)
                    }
                }
            } catch {
                if !Task.isCancelled && (error as? ShelfError)?.signedOut == true { handleError(error) }
            }
        }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { books.count }

    func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
        ListeningRow()
    }
    private func updateFeatureAction() {
        guard let book = featured else { return }
        let current = player.isPlayingBook(book.id)
        let pause = current && player.status.state != 3
        featuredCard.present(book,current ? player.shelfMark:nil)
        let button = featuredCard.play
        button.title = pause ? "暂停收听" : current || book.progress > 0 ? "继续收听" : "开始收听"
        button.glyph = pause ? "pause-fill" : "play-fill"
        button.setAccessibilityLabel(button.title + " · " + book.title)
        featuredCard.needsLayout = true
    }
    private func visibleActions(_ row: Int) -> BookActions? {
        if grid { return wall.tile(row)?.actions }
        guard row < table.numberOfRows else { return nil }
        return (table.view(atColumn: 0, row: row, makeIfNecessary: false) as? BookCell)?.actions
    }
    private func bind(_ actions: BookActions, to row: Int) {
        let book = books[row]
        actions.selected = selectedBook == row
        actions.configure(book, active: player.isPlayingBook(book.id), state: player.status.state,
                          enabled: peopleMode == 0 && !demo, catalog: currentSection == 2)
        if player.isPlayingBook(book.id), let mark = player.shelfMark { actions.present(mark) }
        actions.performAction = { [weak self, weak actions, id = book.id] command in
            guard let self, let actions, !self.transitioning, self.retry.isEnabled, !self.demo,
                  self.panel == nil, self.peopleMode == 0, self.window.attachedSheet == nil,
                  !self.browser.isHidden, self.books.indices.contains(row), self.books[row].id == id,
                  self.visibleActions(row) === actions else { return }
            if self.grid {
                self.wall.selectItems(at: [IndexPath(item: row, section: 0)], scrollPosition: .nearestVerticalEdge)
            } else {
                self.table.selectRowIndexes(IndexSet(integer: row), byExtendingSelection: false)
            }
            switch command {
            case .play: if self.books[row].quickPlay { self.playOnShelf(id) }
            case .detail: self.loadAlbum(id)
            case .downloads: self.libraryTools.show(self.window,action:"transfers",key:"title",value:self.books[row].title)
            case .favorite: self.setFavorite()
            }
        }
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        if !grid { updateSelection() }
    }
    private func updateSelection() {
        (grid ? coverScroll : shelfScroll).markSelection()
        let row = selectedBook
        let pending = currentSection == 3 && books.indices.contains(row) && books[row].local.resolved == 0
        details.title = pending ? "管理下载" : currentSection == 2 ? "详情" : "专辑详情"
        details.isHidden = demo || peopleMode != 0 || !books.indices.contains(row)
        let selected = books.indices.contains(row) ? books[row] : nil
        if currentSection == 2 {
            let book = peopleMode == 0 ? selected : nil
            selectionBar.select(book,cover:book.flatMap { thumbnails[$0.id] })
        }
        playSelected.isHidden = details.isHidden || peopleMode != 0 || selected?.quickPlay != true
        let current = selected.map { player.isPlayingBook($0.id) } ?? false
        let pause = current && player.status.state != 3
        playSelected.title = pause ? "暂停" : current || (selected?.progress ?? 0) > 0 ? "继续听" : "播放"
        playSelected.glyph = pause ? "pause-fill" : "play-fill"
        playSelected.setAccessibilityLabel(playSelected.title + "选中的专辑")
        if !grid {
            table.enumerateAvailableRowViews { view, index in
                (view.view(atColumn: 0) as? BookCell)?.actions.selected = index == row
            }
        }
        guard books.indices.contains(row), let saved = books[row].favorite else {
            favorite.isHidden = true
            return
        }
        favorite.title = saved ? "取消收藏" : "加入收藏"
        favorite.setAccessibilityLabel(favorite.title)
        favorite.glyph = saved ? "heart-fill" : "heart"
        favorite.isHidden = false
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard let key = tableColumn?.identifier, books.indices.contains(row) else { return nil }
        let book = books[row]
        if peopleMode != 0 {
            let cell = tableView.makeView(withIdentifier: ContributorCell.key, owner:self) as? ContributorCell ?? ContributorCell(frame:.zero)
            cell.display(book,image:thumbnails[book.id]?.image) { [weak self,id = book.id] in
                guard let self, self.books.indices.contains(row), self.books[row].id == id else { return }
                self.openContributor(row)
            }
            requestCover(row)
            return cell
        }
        let cell = tableView.makeView(withIdentifier: key, owner: self) as? BookCell ?? BookCell(key: key)
        cell.name.font = .systemFont(ofSize: ReadingStyle.text(15), weight: .semibold)
        cell.detail.font = .systemFont(ofSize: ReadingStyle.text(13))
        cell.name.displayMatches(book.title,ranges:book.titleMatches)
        cell.updateProgress(book)
        bind(cell.actions, to: row)
        cell.art.isHidden = demo
        if !demo && !grid {
            cell.art.display(thumbnails[book.id],symbol:NSImage(systemSymbolName: "book.closed", accessibilityDescription: nil),fallback:book.id)
            requestCover(row)
        } else { cell.art.display(nil) }
        return cell
    }

    private func checkInlinePlayback() {
        guard verifyOffline, selectedBook == 0, !playSelected.isHidden else { exit(116) }
        let id = books[0].id
        resumeSelection()
        Task {
            for _ in 0..<150 where player.status.audible == 0 {
                try? await Task.sleep(nanoseconds: 25_000_000)
            }
            guard player.isPlayingBook(id), player.status.audible > 0, panel == nil,
                  !dock.isHidden, search.stringValue == "森林", selectedBook == 0 else { exit(117) }
            let bounds = window.frame
            window.setContentSize(NSSize(width: 768, height: 546))
            await withCheckedContinuation { done in snapshot(window, "quick") { done.resume() } }
            window.setFrame(bounds, display: true)
            resumeSelection()
            for _ in 0..<150 where player.status.state != 3 {
                try? await Task.sleep(nanoseconds: 25_000_000)
            }
            guard player.status.state == 3, !browser.isHidden else { exit(118) }
            await dock.previewChapters()
            guard player.status.state == 3, panel == nil, selectedBook == 0 else { exit(120) }
            let playing = player.transportRate.token
            openMini()
            guard let mini = miniWindow else { exit(171) }
            try? await player.setNight(true)
            guard mini.appearance?.name == .darkAqua else { exit(192) }
            await withCheckedContinuation { done in snapshot(mini, "mininight") { done.resume() } }
            try? await player.setNight(false)
            player.tools("tools")
            await libraryTools.previewNow(playing)
            for _ in 0..<150 where !mini.isVisible { try? await Task.sleep(nanoseconds:25_000_000) }
            guard mini.isVisible else { exit(171) }
            guard !window.isVisible else { exit(181) }
            guard player.status.state == 3, player.transportRate.token == playing else { exit(182) }
            showMain()
            openAlbum()
        }
    }

    private func checkBackground() {
        guard !dock.isHidden, !browser.isHidden, !books.isEmpty else { exit(EXIT_FAILURE) }
        Task { @MainActor in
            @MainActor func until(_ condition: @MainActor () -> Bool) async {
                for _ in 0..<150 {
                    if condition() { return }
                    try? await Task.sleep(nanoseconds: 25_000_000)
                }
                exit(EXIT_FAILURE)
            }
            await until { player.status.audible > lastFrames }
            await withCheckedContinuation { done in snapshot(window, "background") { done.resume() } }
            let playing = player.transportRate.token
            lastFrames = player.status.audible
            window.performClose(nil)
            await until {
                !window.isVisible && miniWindow?.isVisible != true &&
                    backgroundItem != nil && player.status.audible > lastFrames
            }
            restoreBackground()
            guard window.isVisible, backgroundItem == nil, player.transportRate.token == playing else { exit(245) }
            dock.toggle()
            if offline {
                let results = try? await shelf.page("林舟", index: 0, section: 3)
                guard results?.books.count == 1 else { exit(EXIT_FAILURE) }
            }
            await until { player.status.state == 3 }
            openMini()
            guard let mini = miniWindow else { exit(171) }
            await until { mini.isVisible && !window.isVisible }
            mini.performClose(nil)
            await until { !mini.isVisible && !window.isVisible && backgroundItem != nil }
            restoreBackground()
            await until { mini.isVisible && !window.isVisible }
            guard mini.level == .floating else { exit(EXIT_FAILURE) }
            small.togglePin()
            guard mini.level == .normal else { exit(EXIT_FAILURE) }
            small.togglePin()
            player.seek(3200)
            await until { player.status.state == 3 && player.status.position == 3200 }
            lastFrames = player.status.audible
            small.toggle()
            await until { player.status.state == 2 && player.status.audible > lastFrames }
            guard player.sleep.mode == 1, player.sleep.seconds > 1740 else { exit(85) }
            await withCheckedContinuation { done in snapshot(mini, "mini") { done.resume() } }
            if verifyOffline {
                let session = player.album?.token
                small.toggleLine()
                guard small.singleLine, small.bounds.height == MiniPlayer.lineHeight,
                      MiniPlayer.time(4000, total: 16000, label: "") == "00:04 / 00:16",
                      MiniPlayer.time(360000000, total: 720000000, label: "") == "100:00:00 · 50%" else { exit(150) }
                await withCheckedContinuation { done in snapshot(mini, "miniline") { done.resume() } }
                await small.previewChapters()
                await small.previewMiniTools()
                await small.previewTimer()
                await small.previewSkip()
                let playing = player.album?.token
                await small.previewSound()
                guard small.singleLine, small.bounds.height == MiniPlayer.lineHeight else { exit(187) }
                small.toggleLine()
                guard !small.singleLine, player.active, player.album?.token == session,
                      small.bounds.height == MiniPlayer.fullHeight, mini.level == .floating else { exit(151) }
                guard mini.isVisible, !window.isVisible, window.attachedSheet == nil, player.active,
                      player.album?.token == playing, player.status.audible > lastFrames else { exit(126) }
            }
            expandPlayer()
        }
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
    // The isolated window runs through the same handlers as a user.
    private func previewCatalog() async {
        func capture(_ name: String) async {
            await withCheckedContinuation { done in snapshot(window,name) { done.resume() } }
        }
        if sections.selectedSegment == 5 {
            guard window.attachedSheet == nil, !browser.isHidden else { exit(232) }
            let stage = discoveryStep
            discoveryStep += 1
            switch stage {
            case 0:
                guard grid, !books.isEmpty, !shuffleDiscovery.isHidden, heading.stringValue == "发现" else { exit(233) }
                window.contentView?.layoutSubtreeIfNeeded()
                for _ in 0..<32 where books.prefix(8).filter({ thumbnails[$0.id] != nil }).count < 6 {
                    try? await Task.sleep(nanoseconds:25_000_000)
                }
                await capture("discover")
                searchModes.selectedSegment = 1
                selectScope()
            case 1:
                guard grid, discoverTab == 1, !books.isEmpty else { exit(234) }
                searchModes.selectedSegment = 2
                selectScope()
            case 2:
                guard peopleMode == 256, !grid, books.count == 6 else { exit(235) }
                openContributor(0)
            case 3:
                guard contributor != nil, grid, books.count == 4 else { exit(236) }
                returnToPeople()
            case 4:
                guard contributor == nil, peopleMode == 256, selectedBook == 0 else { exit(237) }
                searchModes.selectedSegment = 3
                selectScope()
            case 5:
                guard peopleMode == 512, !grid, books.count == 5 else { exit(238) }
                currentSection = 2
                changeSection()
            default: exit(239)
            }
            return
        }
        let step = catalogStep
        catalogStep += 1
        switch step {
        case 0:
            guard books.count == 24, grid, forward.isEnabled else { exit(187) }
            wall.selectItems(at:[IndexPath(item:1,section:0)],scrollPosition:.nearestVerticalEdge)
            updateSelection()
            window.contentView?.layoutSubtreeIfNeeded()
            for _ in 0..<70 where books.prefix(10).contains(where:{ thumbnails[$0.id] == nil }) {
                try? await Task.sleep(nanoseconds:25_000_000)
            }
            await capture("catalog")
            let old = window.appearance
            window.appearance = NSAppearance(named:.darkAqua)
            await capture("catalognight")
            window.appearance = old
            toggleLayout()
            await layoutTask?.value
            guard !grid, selectedBook == 1 else { exit(212) }
            await capture("tolist")
            try? await Task.sleep(nanoseconds:220_000_000)
            toggleLayout()
            await layoutTask?.value
            guard grid, selectedBook == 1 else { exit(213) }
            await capture("togrid")
            chooseLayout("cover.100")
            await layoutTask?.value
            guard grid, selectedBook == 1, ReadingStyle.current.cover == 100 else { exit(214) }
            await capture("compactcovers")
            chooseLayout("cover.124")
            await layoutTask?.value
            next()
        case 1:
            guard books.count == 6, pageIndex == 1, back.isEnabled else { exit(188) }
            wall.selectItems(at:[IndexPath(item:2,section:0)],scrollPosition:.nearestVerticalEdge)
            updateSelection()
            window.makeFirstResponder(search)
            search.stringValue = "海"
            chooseScope(0,submit:true)
        case 2:
            guard searchOrigin != nil, grid, books.count == 2 else { exit(189) }
            // A new search starts on the cover wall. Explicitly choose a
            // list, then exercise the saved search preference and Back.
            chooseLayout("0")
            await layoutTask?.value
            guard !grid else { exit(215) }
            search.stringValue = "林"
            chooseScope(0,submit:true)
        case 3:
            guard !grid, books.count == 8, !books[0].titleMatches.isEmpty, !books[0].creditMatches.isEmpty else { exit(190) }
            table.selectRowIndexes(IndexSet(integer:0),byExtendingSelection:false)
            await capture("matches")
            progressModes.selectedSegment = 2
            filterCatalog()
        case 4:
            guard books.count == 3, catalogOptions == 2, progressModes.selectedSegment == 2 else { exit(191) }
            table.selectRowIndexes(IndexSet(integer:1),byExtendingSelection:false)
            await capture("filtered")
            let regular = window.frame
            window.setContentSize(NSSize(width:768,height:546))
            sizeCatalog()
            await capture("findcompact")
            let progress = progressModes.frame
            let scopes = searchModes.frame
            let order = sortControl.frame
            guard !progress.isEmpty, !scopes.isEmpty, !order.isEmpty, !progress.intersects(scopes),
                  !progress.intersects(order), !scopes.intersects(order), progress.maxX <= browser.bounds.maxX,
                  order.maxX <= browser.bounds.maxX else { exit(192) }
            window.setFrame(regular,display:true)
            chooseScope(256)
        case 5:
            guard peopleMode == 256, !grid, books.count == 6, books[3].portrait else { exit(193) }
            table.selectRowIndexes(IndexSet(integer:0),byExtendingSelection:false)
            await capture("authors")
            openAlbum()
        case 6:
            guard contributor != nil, peopleMode == 0, grid, books.count == 4, search.stringValue.isEmpty else { exit(194) }
            wall.selectItems(at:[IndexPath(item:2,section:0)],scrollPosition:.nearestVerticalEdge)
            updateSelection()
            await capture("works")
            search.stringValue = "潮汐"
            controlTextDidChange(Notification(name:NSControl.textDidChangeNotification))
        case 7:
            guard contributor != nil, !grid, books.count == 1, books[0].title == "潮汐档案",
                  leaveSearchLayer() else { exit(195) }
        case 8:
            guard contributor != nil, books.count == 4, selectedBook == 2, leaveSearchLayer() else { exit(196) }
        case 9:
            guard contributor == nil, peopleMode == 256, selectedBook == 0, search.stringValue == "林" else { exit(197) }
            endSearch()
        case 10:
            guard pageIndex == 1, selectedBook == 2, searchOrigin == nil, peopleMode == 0, grid else { exit(198) }
            guard let terms = try? await shelf.panel("search.history"), terms.rows.map({ $0.title }) == ["林","海"],
                  terms.rows.first?.info == "作者" else { exit(205) }
            window.makeFirstResponder(search)
            showHistory(explicit:true)
            await capture("suggest")
            guard !history.isHidden, history.handle(125), history.handle(117) else { exit(199) }
            for _ in 0..<100 where history.changing {
                try? await Task.sleep(nanoseconds:20_000_000)
            }
            guard let terms = try? await shelf.panel("search.history"),
                  terms.rows.map({ $0.title }) == ["海"], !history.isHidden,
                  leaveSearchLayer() else { exit(206) }
            search.stringValue = "遗失的群岛"
            chooseScope(0)
        case 11:
            guard books.isEmpty, !empty.isHidden else { exit(200) }
            await capture("nomatches")
            endSearch()
        case 12:
            guard pageIndex == 1, selectedBook == 2, searchOrigin == nil else { exit(201) }
            previous()
        case 13:
            guard grid, books.count == 24 else { exit(202) }
            window.contentView?.layoutSubtreeIfNeeded()
            wall.scrollToItems(at:[IndexPath(item:10,section:0)],scrollPosition:.top)
            search.stringValue = "林"
            chooseScope(512)
        case 14:
            guard peopleMode == 512, !grid, books.count == 5 else { exit(207) }
            table.selectRowIndexes(IndexSet(integer:0),byExtendingSelection:false)
            await capture("voices")
            openAlbum()
        case 15:
            guard contributor?.mode == 512, books.count == 2, leaveSearchLayer() else { exit(208) }
        case 16:
            guard contributor == nil, peopleMode == 512, selectedBook == 0 else { exit(209) }
            endSearch()
        case 17:
            guard grid, pageIndex == 0, books.first?.id == "10000000-0000-4000-8000-000000000043" else { exit(210) }
            await capture("bindings")
            guard let spot = coverScroll.anchor(in:books), spot.item != books[0].id else { exit(211) }
            selectFirstSearchResult()
            openAlbum()
        default: exit(203)
        }
    }

    private func checkOnline() {
        let step = checkStep
        checkStep += 1
        guard table.numberOfRows == 1, let first = books.first else { exit(EXIT_FAILURE) }
        switch step {
        case 0:
            guard first.favorite == true else { exit(EXIT_FAILURE) }
            currentSection = 1
            changeSection()
        case 1:
            guard first.subtitle == "已听 25%" else { exit(EXIT_FAILURE) }
            currentSection = 2
            changeSection()
        case 2:
            guard first.favorite == false else { exit(EXIT_FAILURE) }
            selectFirstSearchResult()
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
            selectFirstSearchResult()
            openAlbum()
        default: exit(EXIT_FAILURE)
        }
    }
}

// Render only the isolated fixture's own test views.
@MainActor
func snapshot(_ window: NSWindow?, _ name: String, then: @escaping () -> Void) {
    guard (name == "update" && CommandLine.arguments.contains("--update-smoke")) ||
          CommandLine.arguments.contains("--offline-smoke") ||
          (["lists", "listdetail", "listmove", "listadd", "home", "browse", "turn", "series", "narrow", "classic", "opaque", "discover", "catalog", "catalognight", "bindings", "voices", "tolist", "togrid", "compactcovers", "matches", "filtered", "findcompact", "authors", "works", "suggest", "nomatches", "tools", "toolslide", "toolstyle", "toolsearch", "toolempty", "account", "accountnight", "points", "storage", "listen", "sound", "sounddetail", "inbox", "download", "access", "transfers", "playback", "playbackchoices", "appearance", "materialsample", "readingscale", "miniprefs", "night", "compact", "recent", "shortcuts", "sync"].contains(name) && CommandLine.arguments.contains("--download-smoke")),
          let folder = ProcessInfo.processInfo.environment["AUDNEXT_TEST_RENDER"],
          let window, let view = window.contentView else { then(); return }
    view.layoutSubtreeIfNeeded()
    window.displayIfNeeded()
    let delay: Double
    switch name {
    case "arrival", "focusroll", "tolist", "togrid": delay = 0.115
    case "toolslide": delay = 0.082
    case "focusenter": delay = 0.158
    case "focusreturn": delay = 0.067
    default: delay = 0.4
    }
    DispatchQueue.main.asyncAfter(deadline:.now()+delay) {
        defer { then() }
        window.displayIfNeeded()
        guard let bitmap = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return }
        view.cacheDisplay(in: view.bounds, to: bitmap)
        let url = URL(fileURLWithPath: folder).appendingPathComponent(name + ".png")
        try? bitmap.representation(using: .png, properties: [:])?.write(to: url)
    }
}

extension ShelfWindow {
    @objc private func accounts(_ sender: NSButton) {
        guard !transitioning else { return }
        Task {
            do {
                let data = try await shelf.panel("accounts")
                guard sender.window != nil, !transitioning else { return }
                let menu = NSMenu()
                let logged = sender === accountButton
                if logged && site.stringValue.hasPrefix("http://") {
                    let connection = try await shelf.panel("network", arg: -1)
                    let title = connection.flags == 1 ? "暂停局域网连接" : "重新确认局域网连接"
                    let item = menu.addItem(withTitle: title, action: #selector(changeLAN(_:)), keyEquivalent: "")
                    item.target = self
                    item.tag = connection.flags
                    menu.addItem(.separator())
                }
                if data.rows.isEmpty {
                    menu.addItem(withTitle: "登录时勾选「记住账号」", action: nil, keyEquivalent: "")
                }
                for row in data.rows {
                    let label = (row.flags == 1 ? "当前 · " : "") + row.title + " · " + row.info + (row.info.hasPrefix("http://") ? "（未加密）" : "")
                    let item = menu.addItem(withTitle: label, action: #selector(useAccount(_:)), keyEquivalent: "")
                    item.target = self
                    item.representedObject = row
                    item.tag = logged ? 1 : 0
                }
                menu.popUp(positioning: nil, at: NSPoint(x: 0, y: sender.bounds.minY), in: sender)
            } catch { accountNotice(error) }
        }
    }

    private func accountNotice(_ error: Error) {
        let message = (error as? ShelfError)?.message ?? "无法读取账号信息"
        if loginView.isHidden { status.stringValue = message } else { notice.stringValue = message }
    }

    @objc private func changeLAN(_ sender: NSMenuItem) {
        let address = site.stringValue
        let n = sender.tag == 1 ? 0 : confirmLAN(address)
        guard n > 0 || sender.tag == 1 else { return }
        lanConsent = n > 0 ? (address, n) : nil
        Task {
            do {
                _ = try await shelf.panel("network", arg: Int64(n))
                if n > 0 { load(0) } else { status.stringValue = "已暂停局域网连接，本机下载仍可收听" }
            } catch { accountNotice(error) }
        }
    }

    @objc private func useAccount(_ sender: NSMenuItem) {
        guard let row = sender.representedObject as? PanelEntry else { return }
        let dialog = NSAlert()
        dialog.messageText = row.title
        dialog.informativeText = row.info + "\n移除仅清除本机账号记录和自动登录凭据，保留设备、下载与待同步进度。移除当前账号会停止播放并退出。"
        dialog.addButton(withTitle: sender.tag == 0 ? "填入登录页" : "返回")
        dialog.addButton(withTitle: "移除记录").hasDestructiveAction = true
        if sender.tag == 0 { dialog.addButton(withTitle: "取消") }
        let answer = dialog.runModal()
        if sender.tag == 0 && answer == .alertFirstButtonReturn {
            user.stringValue = row.title
            site.stringValue = row.info
            password.stringValue = ""
            remember.state = .off
            saveAccount.state = .on
            window.makeFirstResponder(password)
        } else if answer == .alertSecondButtonReturn {
            Task {
                do {
                    let result = try await shelf.panel("accounts.remove", key: row.key)
                    if result.flags == 1 { showLogin() }
                    if loginView.isHidden { status.stringValue = "账号记录已移除" }
                    else { user.stringValue = ""; site.stringValue = ""; password.stringValue = ""; notice.stringValue = "账号记录已移除" }
                } catch { accountNotice(error) }
            }
        }
    }
}

extension ShelfWindow {
    @objc private func openGuide() {
        guard !transitioning, window.attachedSheet == nil, loginView.isHidden || signIn.isEnabled else { return }
        if miniWindow?.isKeyWindow == true { showMain() }
        libraryTools.show(window, action: demo || !loginView.isHidden ? "about.start" : "about.help")
    }
    @objc private func checkUpdates() { updates.show() }
    @objc private func openDiscover() {
        guard !demo, !offline, loginView.isHidden, !transitioning || panel != nil else { return }
        if panel != nil { returnToShelf(nil) }
        discoverTab = 0
        currentSection = 5
        changeSection()
    }
    @objc private func shufflePicks() {
        guard discovering, discoverTab == 0, !transitioning, retry.isEnabled else { return }
        if forward.isEnabled { next() } else { load(0, fresh:true) }
    }
    @objc private func openLibrary() {
        libraryTools.show(window, action: "tools")
    }
    @objc private func openInbox() {
        libraryTools.show(window, action: announcementFirst ? "inbox.announcement" : "inbox")
    }
    private func showIdentity(_ name: String, _ picture: Data?) {
        guard !demo, !offline, loginView.isHidden else { return }
        identityLoaded = true
        if !name.isEmpty { profileButton.title = name }
        profileButton.setAccessibilityLabel("账号中心 · " + profileButton.title)
        profileButton.toolTip = profileButton.iconOnly ? "账号中心":nil
        profileButton.portrait = picture.flatMap { NSImage(data:$0) }
    }

    private func readIdentity() {
        guard !identityLoaded, accountRead == nil, !demo, !offline, loginView.isHidden else { return }
        accountRead = Task { [weak self, shelf] in
            do {
                let badge = try await shelf.accountIdentity()
                guard let self, !Task.isCancelled else { return }
                accountRead = nil
                if let (name,picture) = badge { showIdentity(name,picture) }
                if rememberTest || restoreTest {
                    guard profileButton.title == "示例读者", profileButton.portrait != nil else { exit(69) }
                    if rememberTest { NSApp.terminate(nil) } else { logout() }
                }
            } catch {
                guard let self, !Task.isCancelled else { return }
                accountRead = nil
                if (error as? ShelfError)?.signedOut == true { handleError(error) }
            }
        }
    }

    private func monitorPresence() {
        presenceTask?.cancel()
        guard !demo, !offline, loginView.isHidden else { return }
        presenceTask = Task { [weak self, shelf] in
            while !Task.isCancelled {
                guard let self else { return }
                let windows: [NSWindow?] = [window, miniWindow]
                let visible = !NSApp.isHidden && windows.contains { candidate in
                    guard let candidate else { return false }
                    return candidate.isVisible && !candidate.isMiniaturized && candidate.occlusionState.contains(.visible)
                }
                await shelf.presence(visible: visible)
                try? await Task.sleep(nanoseconds: 1_000_000_000)
            }
        }
    }

    private func monitorBadge() {
        notifications?.cancel()
        guard !demo, !offline, loginView.isHidden else { return }
        notifications = Task { [weak self, shelf] in
            var reload: Int64 = 0
            while !Task.isCancelled {
                if let data = try? await shelf.panel("badge.poll", arg: reload),
                   !Task.isCancelled, let self {
                    if data.value < 0 {
                        try? await Task.sleep(nanoseconds: 120_000_000)
                        continue
                    }
                    bell.title = data.value > 0 ? data.title : (data.flags != 0 ? "新公告" : "消息")
                    bell.contentTintColor = (data.value > 0 || data.flags != 0) ? .systemRed : nil
                    bell.image = NSImage(systemSymbolName: (data.value > 0 || data.flags != 0) ? "bell.badge.fill" : "bell", accessibilityDescription: "消息中心")
                    announcementFirst = data.flags != 0 && data.value == 0
                }
                reload = 1
                try? await Task.sleep(nanoseconds: 120_000_000_000)
            }
        }
    }
}
