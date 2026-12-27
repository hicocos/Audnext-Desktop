import AppKit

/// The settings sheet borrows the current player and artwork. It never
/// starts another poll or opens a file, and cannot follow a stale command
/// to the next book if the queue advances while the sheet is open.
@MainActor
final class PlayingSettings: NSView, SettingsSurface {
    private let lens = GlassLens()
    private let cover = CoverArt()
    private let title = NSTextField(labelWithString:"")
    private let chapter = NSTextField(labelWithString:"")
    private let clock = NSTextField(labelWithString:"")
    private let progress = DownloadMeter()
    private final class PlayKey: DeskButton, SettingsSurface {}
    private let play = PlayKey(title:"",target:nil,action:nil,kind:.main,height:46)
    private weak var player: PlaybackController?
    private let token: UInt64
    var available: () -> Bool = { true }
    override var isFlipped: Bool { true }

    init(player: PlaybackController, token: UInt64) {
        self.player = player
        self.token = token
        super.init(frame:.zero)
        widthAnchor.constraint(equalToConstant:434).isActive = true
        heightAnchor.constraint(equalToConstant:112).isActive = true
        cover.corner = 9
        cover.border = true
        title.font = .systemFont(ofSize:17, weight:.semibold)
        title.textColor = Palette.ink
        chapter.font = .systemFont(ofSize:13)
        chapter.textColor = Palette.secondary
        clock.font = .monospacedDigitSystemFont(ofSize:12,weight:.medium)
        clock.textColor = Palette.secondary
        for field in [title,chapter,clock] {
            field.lineBreakMode = .byTruncatingTail
            field.maximumNumberOfLines = 1
        }
        play.iconSize = 21
        play.target = self
        play.action = #selector(toggle)
        progress.setAccessibilityLabel("当前播放进度")
        for item in [cover,title,chapter,clock,progress,play] as [NSView] { addSubview(item) }
        refresh()
    }
    required init?(coder: NSCoder) { return nil }
    override func layout() {
        super.layout()
        cover.frame = NSRect(x:16,y:16,width:64,height:80)
        let width = max(4, bounds.width - 176)
        title.frame = NSRect(x:93,y:15,width:width,height:23)
        chapter.frame = NSRect(x:93,y:41,width:width,height:19)
        clock.frame = NSRect(x:93,y:64,width:width,height:18)
        progress.frame = NSRect(x:95,y:88,width:width-3,height:4)
        play.frame = NSRect(x:bounds.width-65,y:33,width:46,height:46)
    }
    override func draw(_ dirtyRect: NSRect) {
        if !Glass.clear || !lens.draw(self,as:.settingsCard,radius:20,inset:2) { Glass.card(self) }
    }

    @objc private func toggle() {
        guard let player, available(), player.active, token != 0, token == player.transportRate.token else { return }
        player.toggle()
    }

    func refresh() {
        guard let player, player.active, token != 0, token == player.transportRate.token,
              let album = player.album else {
            if play.isEnabled {
                play.isEnabled = false
                play.showPlayback(0)
                play.toolTip = "播放内容已变化"
                play.setAccessibilityLabel(play.toolTip)
                cover.image = nil
                title.stringValue = "播放内容已变化"
                title.toolTip = nil
                chapter.stringValue = "重新打开“我的收听”查看当前播放"
                chapter.toolTip = nil
                clock.stringValue = ""
                progress.fraction = 0
            }
            return
        }
        if !play.isEnabled { play.isEnabled = true }
        if title.stringValue != album.title {
            title.stringValue = album.title
            title.toolTip = album.title
        }
        if player.artwork !== cover.image { cover.image = player.artwork }
        let position = player.transportPosition
        let state = player.status.state
        let label = state == 3 ? "已暂停":state == 1 ? "缓冲中":"正在播放"
        let part = album.chapterIndex(at:position).map { album.chapters[$0].name } ?? ""
        let caption = part.isEmpty ? label : label + " · " + part
        if caption != chapter.stringValue { chapter.stringValue = caption; chapter.toolTip = caption }
        let elapsed = position - player.transportStart
        let duration = max(1,player.transportEnd-player.transportStart)
        let times = timestamp(elapsed) + " / " + timestamp(duration)
        if times != clock.stringValue { clock.stringValue = times }
        let value = CGFloat(elapsed)/CGFloat(duration)
        if progress.fraction != value { progress.fraction = value }
        let action = state == 3 ? "继续播放":"暂停"
        if play.toolTip != action { play.toolTip = action; play.setAccessibilityLabel(action) }
        play.showPlayback(state)
    }
}

/// Fixed pairs match the folded tool palette. Filtered results revert to
/// a single column in the same tab order as all other settings.
@MainActor
final class PlayingGrid: NSView {
    private lazy var height = heightAnchor.constraint(equalToConstant:0)
    private(set) var columns = 2
    override var isFlipped: Bool { true }
    override init(frame: NSRect) {
        super.init(frame:frame)
        widthAnchor.constraint(equalToConstant:434).isActive = true
        height.isActive = true
    }
    required init?(coder: NSCoder) { return nil }
    func arrange(search: Bool) {
        let n = subviews.filter { !$0.isHidden }.count
        columns = search || n <= 1 ? 1 : 2
        let rows = (n+columns-1)/columns
        height.constant = CGFloat(max(0,rows*80-8))
        needsLayout = true
    }
    override func layout() {
        super.layout()
        let width = max(0, (bounds.width + 8)/CGFloat(columns) - 8)
        let keys = subviews.filter { !$0.isHidden }
        for (index,key) in keys.enumerated() {
            key.frame = NSRect(x:CGFloat(index%columns)*(width+8),y:CGFloat(index/columns)*80,width:width,height:72)
        }
    }
}
