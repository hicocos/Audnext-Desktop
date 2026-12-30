import Foundation

struct Book: Sendable {
    let id: String
    let title: String
    let subtitle: String
    var favorite: Bool?
    let progress: Int32
    let quickPlay: Bool
    let group: UInt32
    let duration: Int64
    let portrait, completed: Bool
    let titleMatches, creditMatches, bylineMatches: [NSRange]
    let byline: String?
    var local = AudLocalCard()

    var localHeading: String {
        if local.due != 0 { return "离线收听  ·  许可即将到期" }
        return progress > 0 ? "本机接着听" : "离线随身听"
    }
    var localDetail: String {
        let at = max(0,Double(progress)/10000)
        let left = Int64(Double(max(0,duration))*(1-at))
        let time = progress > 0 ? "已听 \(progress/100)%  ·  还剩 \(timestamp(left))" : "全长 \(timestamp(duration))"
        return time + (local.local_only != 0 ? "  ·  进度仅存本机" : "  ·  已下载")
    }
    var localBadge: String? {
        switch local.state {
        case 0: return nil
        case 1: return "排队中"
        case 2: return local.bytes_fraction < 0 ? "下载中" : "下载 \(local.bytes_fraction/100)%"
        case 3: return "已暂停"
        case 4: return local.due != 0 ? "即将到期" : progress == 10000 ? "已播完" : "可离线"
        case 5: return "下载失败"
        case 6: return "授权失效"
        default: return "许可过期"
        }
    }
    var shelfFraction: Int32 {
        (1...3).contains(local.state) ? local.bytes_fraction : progress
    }
}

struct SearchOrigin: Sendable {
    let section: Int
    let page: UInt32
    let book, feature: String?
    let series: Bool
    let mode, progress, local: UInt32
    struct Anchor: Sendable {
        let item: String
        let fraction: CGFloat
    }
    var viewport: Anchor?
}

struct CatalogContributor: Sendable {
    let id, name, query: String
    let mode: UInt32
    let directory: SearchOrigin
    var works: SearchOrigin?
}

struct BookPage: Sendable {
    let style: AudDisplay
    let miniOptions: UInt32
    let timerOptions: AudTimerOptions
    let books: [Book]
    let retainedCovers: Set<String>
    let hasNext: Bool
    let scope, counts: String
    let recentSort, supportsTracks, grid: Bool
    let index, order, people: UInt32
    let token: UInt64
}

struct ShelfError: Error {
    let message: String
    var signedOut = false
}

// Only the one-shot atomic cancellation flag crosses the actor boundary.
// The cancellation handler retains it until the synchronous Rust call ends.
private final class PageRequest: @unchecked Sendable {
    let raw = aud_page_request_new()
    func cancel() { aud_page_request_cancel(raw) }
    deinit { aud_page_request_free(raw) }
}

// Both Rust handles stay on this actor. Copy every borrowed string before
// releasing the page or starting the next network operation.
actor Shelf {
    static let pageSize: UInt32 = 100
    static let bookCount: UInt32 = 100_000
    private var demo: OpaquePointer?
    private var reader: OpaquePointer?
    private var selection: UUID?

    deinit {
        aud_shelf_free(demo)
        aud_reader_free(reader)
    }

    private func failure() -> ShelfError {
        ShelfError(message: String(cString: aud_reader_error(reader)), signedOut: aud_reader_active(reader) == 0)
    }

    private func loginResult(_ step: Int32) throws -> Verification? {
        switch step {
        case 1: return nil
        case 2,3: return Verification(step: step, prompt: String(cString: aud_reader_login_prompt(reader)))
        default: throw failure()
        }
    }
    func cancelLogin() { aud_reader_cancel_login(reader) }
    func presence(visible: Bool) {
        guard !Task.isCancelled else { return }
        aud_reader_presence(reader, AUD_PLATFORM_MACOS, visible ? 1 : 0)
    }
    func verifyLogin(_ step: Int32, _ answer: String) throws -> Verification? {
        try Task.checkCancellation()
        guard !answer.utf8.contains(0) else { throw ShelfError(message: "验证输入无效") }
        return try loginResult(aud_reader_verify_login(reader,step,answer))
    }
    func login(_ site: String, _ user: String, _ password: String, remember: Bool, recent: Bool = false, network: UInt64 = 0) throws -> Verification? {
        guard ![site, user, password].contains(where: { $0.utf8.contains(0) }) else {
            throw ShelfError(message: "输入包含无效字符", signedOut: true)
        }
        if reader == nil { reader = aud_reader_new() }
        guard let reader else { throw ShelfError(message: "无法初始化登录") }
        return try loginResult(aud_reader_begin_login(reader, site, user, password, remember ? 1 : 0, recent ? 1 : 0, network))
    }

    func panel(_ action: String, key: String = "", value: String = "", arg: Int64 = 0, image: URL? = nil, scroll: Int64? = nil, retained: [String:Data] = [:]) throws -> PanelData {
        try Task.checkCancellation()
        guard ![action, key, value].contains(where: { $0.utf8.contains(0) }) else {
            throw ShelfError(message: "输入含有无效字符")
        }
        if reader == nil && (action == "accounts" || action == "about.start" || action == "access.open") { reader = aud_reader_new() }
        let raw: UnsafePointer<CChar>?
        if let image, action == "avatar.choose" {
            guard image.isFileURL, let input = try? FileHandle(forReadingFrom: image) else {
                throw ShelfError(message:"无法读取图片")
            }
            defer { try? input.close() }
            let bytes = try input.read(upToCount: 16 * 1024 * 1024 + 1) ?? Data()
            try Task.checkCancellation()
            raw = bytes.withUnsafeBytes { buffer in
                aud_reader_avatar_preview(reader, key, buffer.bindMemory(to: UInt8.self).baseAddress, UInt32(buffer.count))
            }
        } else {
            if let scroll {
                raw = aud_reader_visit_panel(reader, action, key, value, arg, scroll)
            } else {
                raw = aud_reader_panel(reader, action, key, value, arg)
            }
        }
        guard let data = raw else {
            let problem = failure()
            if action.hasPrefix("access.") { throw ShelfError(message: problem.message) }
            throw problem
        }
        var panel = try JSONDecoder().decode(PanelData.self, from: Data(String(cString: data).utf8))
        if (panel.flags == 21 || panel.flags == 22), let photo = aud_reader_avatar(reader) {
            panel.picture = copyImage(photo)
            aud_image_free(photo)
        }
        if panel.reading != nil {
            var covers: [String: Data] = [:]
            for i in panel.rows.indices {
                try Task.checkCancellation()
                guard let key = panel.rows[i].paper?.cover, !key.isEmpty, !key.hasPrefix("reading/") else { continue }
                if covers[key] == nil, let image = aud_reader_transfer_cover(reader, key) {
                    covers[key] = copyImage(image)
                    aud_image_free(image)
                }
                panel.rows[i].cover = covers[key]
            }
        }
        if panel.transfers != nil || panel.flags == 75 {
            for i in panel.rows.indices where panel.rows[i].transfer != nil {
                try Task.checkCancellation()
                let row = panel.rows[i]
                if (row.meter?.state ?? 0) >= 6 { continue }
                if action == "transfers.monitor", let bytes = retained[row.key] {
                    panel.rows[i].cover = bytes
                } else if let photo = aud_reader_transfer_cover(reader,row.key) {
                    panel.rows[i].cover = copyImage(photo)
                    aud_image_free(photo)
                }
            }
        }
        return panel
    }

    func restore() throws -> String {
        if reader == nil { reader = aud_reader_new() }
        guard let reader, let origin = aud_reader_restore(reader) else { throw failure() }
        return String(cString: origin)
    }

    func accountIdentity() async throws -> (String,Data?)? {
        while !Task.isCancelled {
            var pending: Int32 = 0
            if let raw = aud_reader_poll_identity(reader, &pending) {
                let name = String(cString:raw)
                guard let image = aud_reader_account_picture(reader) else { return (name,nil) }
                defer { aud_image_free(image) }
                return (name,copyImage(image))
            }
            if pending == 0 {
                if aud_reader_active(reader) == 0 { throw failure() }
                return nil
            }
            try await Task.sleep(nanoseconds: 30_000_000)
        }
        throw CancellationError()
    }

    func forget() throws {
        if reader == nil { reader = aud_reader_new() }
        guard aud_reader_forget(reader) == 1 else { throw failure() }
    }

    func logout() throws {
        selection = nil
        aud_shelf_free(demo)
        demo = nil
        guard let client = reader else { return }
        defer {
            aud_reader_free(client)
            reader = nil
        }
        if aud_reader_logout(client) == 0 { throw failure() }
    }

    func disconnect() {
        aud_reader_free(reader)
        reader = nil
    }

    func openOffline() throws {
        if reader == nil { reader = aud_reader_new() }
        guard let reader, aud_reader_offline(reader) == 1 else { throw failure() }
    }

    func download(_ action: Int32 = 0) throws -> DownloadSnapshot {
        if action != 0 && aud_reader_download(reader, action) == 0 { throw failure() }
        let value = aud_reader_download_state(reader)
        guard value.state >= 0, aud_reader_active(reader) == 1 else { throw failure() }
        return DownloadSnapshot(state: value.state, allowed: value.allowed != 0, local: value.local != 0,
            canStream: aud_reader_can_stream(reader) != 0, pending: value.pending, bytes: value.bytes, total: value.total,
            text: String(cString: aud_reader_download_text(reader)),
            heading: String(cString:aud_reader_download_line(reader,0)),
            caption: String(cString:aud_reader_download_line(reader,1)), until:value.until)
    }

    func favorite(_ id: String, enabled: Bool) throws {
        guard aud_reader_favorite(reader, id, enabled ? 1 : 0) == 1 else { throw failure() }
    }

    func page(_ query: String, index: UInt32 = 0, section: UInt32? = nil, options: UInt32 = 0,
              contributor: CatalogContributor? = nil) async throws -> BookPage {
        let request = PageRequest()
        return try await withTaskCancellationHandler {
            try readPage(query, index, section, options, contributor, request)
        } onCancel: {
            request.cancel()
        }
    }

    private func readPage(_ query: String, _ index: UInt32, _ section: UInt32?, _ options: UInt32,
                          _ contributor: CatalogContributor?, _ request: PageRequest) throws -> BookPage {
        try Task.checkCancellation()
        guard !query.utf8.contains(0) else { throw ShelfError(message: "搜索文字包含无效字符") }
        let page: OpaquePointer
        if let section {
            selection = nil
            let loaded: OpaquePointer?
            if let contributor, section == 2 {
                loaded = aud_reader_query(reader, section, query, index, options, contributor.mode, contributor.id, request.raw)
            } else {
                loaded = aud_reader_query(reader, section, query, index, options, 0, nil, request.raw)
            }
            guard let result = loaded else {
                try Task.checkCancellation()
                throw failure()
            }
            page = result
        } else {
            if demo == nil { demo = aud_shelf_demo(Self.bookCount) }
            try Task.checkCancellation()
            guard let demo, let result = aud_search(demo, query, index * Self.pageSize, Self.pageSize + 1)
            else { throw ShelfError(message: "无法读取示例书架") }
            page = result
        }
        defer { aud_page_free(page) }
        try Task.checkCancellation()
        let count = aud_page_len(page)
        let books = try (0..<min(count, Self.pageSize)).map { row -> Book in
            guard let title = aud_page_title(page, row), let author = aud_page_author(page, row)
            else { throw ShelfError(message: "书目信息不完整") }
            let id: String
            if let uuid = aud_page_item_id(page, row) {
                id = String(cString: uuid)
            } else {
                guard section == nil else { throw ShelfError(message: "书目编号无效") }
                id = String(aud_page_id(page, row))
            }
            func matches(_ field: UInt32) -> [NSRange] {
                var ranges: [NSRange] = []
                for i in 0..<UInt32(16) {
                    let span = aud_page_match(page, row, field, i)
                    if span.length == 0 { break }
                    ranges.append(NSRange(location: Int(span.start), length: Int(span.length)))
                }
                return ranges
            }
            let state = aud_page_favorite(page, row)
            return Book(id: id, title: String(cString: title), subtitle: String(cString: author),
                        favorite: state < 0 ? nil : state == 1, progress: aud_page_progress(page, row),
                        quickPlay: aud_page_quick_play(page, row) == 1, group: aud_page_home_group(page,row),
                        duration: aud_page_duration(page, row), portrait: aud_page_portrait(page,row) != 0,
                        completed: aud_page_completed(page,row) == 1,
                        titleMatches: matches(0), creditMatches: matches(1), bylineMatches: matches(2),
                        byline: aud_page_byline(page,row).map { String(cString:$0) }, local:aud_page_local(page,row))
        }
        let more = section == nil ? count > Self.pageSize : aud_page_has_next(page) == 1
        var retainedCovers = Set<String>()
        if section == 4 {
            for (index, book) in books.enumerated() where aud_reader_home_cover_retained(reader, UInt32(index)) == 1 {
                retainedCovers.insert(book.id)
            }
        }
        return BookPage(style: aud_reader_display(reader), miniOptions: aud_reader_mini_options(reader), timerOptions: aud_reader_timer_options(reader), books: books, retainedCovers: retainedCovers, hasNext: more, scope: String(cString: aud_page_library(page)),
                        counts: String(cString: aud_page_counts(page)), recentSort: aud_page_recent_sort(page) != 0,
                        supportsTracks: section != nil && aud_reader_track_support(reader) == 1,
                        grid: aud_page_grid(page) != 0, index: section == nil ? index : aud_page_index(page),
                        order: aud_page_order(page), people: aud_page_people(page), token: aud_page_token(page))
    }
}

func smokeTest() async throws {
    let shelf = Shelf()
    let first = try await shelf.page("")
    let second = try await shelf.page("", index: 1)
    let last = try await shelf.page("", index: Shelf.bookCount / Shelf.pageSize - 1)
    let missing = try await shelf.page("zzzznevermatcheszzzz")
    let found = try await shelf.page("森林")
    guard first.hasNext, first.books.count == Int(Shelf.pageSize),
          let book = first.books.first, !book.title.isEmpty, !book.subtitle.isEmpty,
          let next = second.books.first, next.id != book.id,
          !last.hasNext, last.books.count == Int(Shelf.pageSize),
          missing.books.isEmpty, !missing.hasNext,
          found.books.contains(where: { $0.id == book.id }) else {
        throw ShelfError(message: "示例分页或检索失败")
    }
    print("Swift → Rust shelf smoke passed (100,000 records)")
}

struct Chapter: Sendable {
    let name: String
    let offset: Int64
    let end: Int64
}

struct DownloadSnapshot: Sendable {
    let state: Int32
    let allowed: Bool
    let local: Bool
    let canStream: Bool
    let pending: UInt32
    let bytes: Int64
    let total: Int64
    let text: String
    let heading, caption: String
    let until: Int64
    var busy: Bool { state == 1 || state == 2 }
}

enum SkipTarget: Equatable, Sendable {
    case selected(UUID)
    case playing(UInt64)
}

struct AlbumUpdate: Sendable {
    let artwork: Data?
    let backdrop: Data?
    let tint: UInt32
    let rule: AudSkip
}

struct Album: Sendable {
    let token: UUID
    let key: String
    let sharedTarget: Int64
    let title: String
    let credits: String
    let summary: String
    let restriction: String
    let chapters: [Chapter]
    let duration: Int64
    var artwork: Data?
    var backdrop: Data?
    var tint: UInt32
    let download: DownloadSnapshot
    let current: Bool
    let rule: AudSkip

    /// The core supplies chapters ordered by their absolute start offsets.
    /// Scrubbing long recordings must not scan the whole directory on each move.
    func chapterIndex(at position: Int64) -> Int? {
        var low = 0, high = chapters.count
        while low < high {
            let i = low + (high - low) / 2
            if chapters[i].offset <= position { low = i + 1 }
            else { high = i }
        }
        return low == 0 ? nil : low - 1
    }
}

extension Shelf {
    private func copyImage(_ image: OpaquePointer?) -> Data? {
        guard let image, let ptr = aud_image_bytes(image) else { return nil }
        return Data(bytes: ptr, count: Int(aud_image_size(image)))
    }

    func displayStyle() -> AudDisplay { aud_reader_display(reader) }
    func miniOptions() -> UInt32 { aud_reader_mini_options(reader) }
    func timerOptions() -> AudTimerOptions { aud_reader_timer_options(reader) }

    func setNight(_ enabled: Bool) throws -> AudTimerOptions {
        try rememberDisplay(2, enabled ? 1 : 0)
        return timerOptions()
    }

    func rememberDisplay(_ kind: Int32, _ value: UInt32) throws {
        guard aud_reader_remember_display(reader, kind, value) == 1 else { throw failure() }
    }

    func homeStatus() -> Int32 { aud_reader_home_status(reader) }

    func warmHome() {
        if !Task.isCancelled { aud_reader_warm_home(reader) }
    }

    func thumbnail(_ id: String) async throws -> Data? {
        try Task.checkCancellation()
        let token = aud_reader_request_thumbnail(reader, id)
        while token != 0 {
            var pending: Int32 = 0
            if let image = aud_reader_poll_thumbnail(reader, token, &pending) {
                defer { aud_image_free(image) }
                return copyImage(image)
            }
            if pending == 0 { break }
            // The reader actor remains available to pause, seek, or change the page.
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        if aud_reader_active(reader) == 0 { throw failure() }
        return nil
    }

    func nextAlbum(_ advance: Bool) throws -> Album? {
        if advance {
            let result = aud_reader_advance(reader)
            if result < 0 { throw failure() }
            if result == 0 { return nil }
        }
        return try album(nil, snapshot: true)
    }
    func startOnShelf(_ id: String, probe: Bool) throws -> (Album, AudStatus) {
        let started = try album(id, quick: true, probe: probe)
        return (started, try playback())
    }
    func album(_ id: String?, snapshot: Bool = false, quick: Bool = false, probe: Bool = false) throws -> Album {
        try Task.checkCancellation()
        let token = UUID()
        if !snapshot { selection = quick ? nil : token }
        let value: OpaquePointer?
        if quick, let id { value = aud_reader_play_shelf(reader, id, probe ? 1 : 0) }
        else if snapshot { value = aud_reader_playing(reader) }
        else if let id { value = aud_reader_album(reader, id) } else { value = aud_reader_reopen(reader) }
        guard let a = value else { throw failure() }
        defer { aud_album_free(a) }
        let chapters = (0..<aud_album_count(a)).map { index in
            Chapter(name: String(cString: aud_album_chapter(a, index)), offset: aud_album_offset(a, index), end: aud_album_chapter_end(a,index))
        }
        return Album(token: token, key: String(cString: aud_album_text(a,4)), sharedTarget: aud_album_target(a), title: String(cString: aud_album_text(a, 0)),
                     credits: String(cString: aud_album_text(a, 1)),
                     summary: String(cString: aud_album_text(a, 2)),
                     restriction: String(cString: aud_album_text(a, 3)),
                     chapters: chapters, duration: aud_album_duration(a), artwork: copyImage(aud_album_jacket(a)),
                     backdrop: copyImage(aud_album_backdrop(a)), tint: aud_album_tint(a), download: try download(), current: aud_reader_is_current(reader) == 1, rule: aud_reader_skip(reader))
    }

    func pollAlbum(_ token: UUID, key: String) throws -> (AlbumUpdate?, Bool) {
        guard selection == token, !Task.isCancelled else { return (nil, false) }
        var pending: Int32 = 0
        guard let a = aud_reader_poll_album(reader, &pending) else {
            if aud_reader_active(reader) == 0 { throw failure() }
            return (nil, pending != 0)
        }
        defer { aud_album_free(a) }
        guard String(cString: aud_album_text(a, 4)) == key else { return (nil, false) }
        return (AlbumUpdate(artwork: copyImage(aud_album_jacket(a)),
                            backdrop: copyImage(aud_album_backdrop(a)),
                            tint: aud_album_tint(a), rule: aud_reader_skip(reader)), pending != 0)
    }

    func play(_ at: Int64, probe: Bool) throws {
        guard aud_reader_play(reader, at, probe ? 1 : 0) == 1 else { throw failure() }
    }

    func chapter(_ at: Int64, probe: Bool) throws {
        guard aud_reader_chapter(reader, at, probe ? 1 : 0) == 1 else { throw failure() }
    }

    func captions(_ album: UUID, key: String, operation: Int32, arg: Int64, file: URL?, fixture: Data? = nil) throws -> Transcript {
        try Task.checkCancellation()
        guard selection == album else { throw ShelfError(message: "专辑已切换") }
        var bytes = fixture ?? Data()
        if let file {
            // Read on this actor, not the UI thread. Do not retain a bookmark
            // or load additional content based on anything inside the file.
            guard file.isFileURL, (try? file.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile) == true,
                  let input = try? FileHandle(forReadingFrom: file) else {
                throw ShelfError(message: "无法打开所选文件")
            }
            defer { try? input.close() }
            bytes = try input.read(upToCount: 4 * 1024 * 1024 + 1) ?? Data()
            try Task.checkCancellation()
        }
        let filename = file?.lastPathComponent ?? (fixture == nil ? "" : "示例字幕.srt")
        let snapshot = bytes.withUnsafeBytes { raw in
            aud_reader_captions(reader, key, operation, arg, filename, raw.bindMemory(to: UInt8.self).baseAddress, UInt32(raw.count))
        }
        guard let snapshot else { throw failure() }
        defer { aud_captions_free(snapshot) }
        let info = aud_captions_meta(snapshot)
        let lines = (0..<info.count).map { i -> Transcript.Cue in
            let value = aud_captions_cue(snapshot,i)
            return Transcript.Cue(text: String(cString: value.text), index: Int64(value.index), start: value.start, end: value.end)
        }
        return Transcript(token: String(cString: info.token), filename: String(cString: info.filename),
                          origin: info.origin, limit: info.limit, shift: info.shift, track: info.track, tracks: info.tracks,
                          preview: info.preview == 1, lines: lines)
    }

    func volume() -> AudVolume { aud_reader_volume(reader) }
    func changeVolume(_ percent: UInt32, muted: Bool) throws -> AudVolume {
        guard aud_reader_set_volume(reader, percent, muted ? 1 : 0) == 1 else { throw failure() }
        return volume()
    }
    func segment() -> AudRepeat { aud_reader_repeat(reader) }
    func repeatAudio(_ start: Int64, _ end: Int64, _ count: UInt32) throws -> AudRepeat {
        guard aud_reader_set_repeat(reader, start, end, count) == 1 else { throw failure() }
        return segment()
    }
    struct ToolState: Equatable, Sendable {
        var effect = ""
        var fast = false
        var intro: UInt32 = 0
        var outro: UInt32 = 0
    }
    func listeningTools() -> ToolState {
        let value = aud_reader_listening_tools(reader)
        return ToolState(effect: value.effect.map { String(cString: $0) } ?? "", fast: value.fast != 0,
                         intro: value.intro, outro: value.outro)
    }
    func playingBookmarks() -> [Int64] {
        let view = aud_reader_bookmark_times(reader)
        guard let times = view.times, (1...512).contains(view.count) else { return [] }
        return Array(UnsafeBufferPointer(start:times,count:Int(view.count)))
    }
    struct Controls: Sendable {
        let pins: [Int64]
        let listening: ToolState
        let timer: AudSleep
        let heart: AudHeart
        let mediaPublic: Bool
        let volume: AudVolume
        let segment: AudRepeat
        let queue: AudQueue
        let queueHasMore: Bool
        let jump: UInt32
        let substituted: Bool
        let delivery: AudDelivery
        let transportRate, selectionRate: AudRate
    }
    func playerControls() -> Controls {
        Controls(pins: playingBookmarks(), listening: listeningTools(), timer: sleepInfo(), heart: heart(), mediaPublic: mediaPublic(), volume: volume(),
                 segment: segment(), queue: aud_reader_queue(reader), queueHasMore: aud_reader_queue_has_more(reader) != 0, jump: aud_reader_jump_seconds(reader),
                 substituted: aud_reader_substituted(reader) == 1, delivery: aud_reader_delivery(reader),
                 transportRate: aud_reader_rate(reader, 1), selectionRate: aud_reader_rate(reader, 0))
    }
    func heart() -> AudHeart { aud_reader_heart(reader) }
    func like(_ token: UInt64, save: Bool) throws -> AudHeart {
        guard aud_reader_like(reader, token, save ? 1 : 0) == 1 else { throw failure() }
        return aud_reader_heart(reader)
    }
    func mediaPublic() -> Bool { aud_reader_media_public(reader) == 1 }
    func sleepInfo() -> AudSleep { aud_reader_sleep(reader) }
    func setSleep(_ mode: Int32, value: UInt32, finish: Bool, fade: UInt32) throws -> (AudSleep, AudTimerOptions) {
        guard aud_reader_set_sleep(reader, mode, value, finish ? 1 : 0, fade) == 1 else { throw failure() }
        return (sleepInfo(), timerOptions())
    }

    func currentRule(_ target: SkipTarget) -> AudSkip? {
        switch target {
        case let .selected(token):
            guard selection == token else { return nil }
            return aud_reader_skip(reader)
        case let .playing(token):
            let rule = aud_reader_playing_skip(reader, token)
            return rule.state < 0 ? nil : rule
        }
    }

    func setRule(_ target: SkipTarget, revision: Int64, intro: UInt32, outro: UInt32) throws -> AudSkip {
        try Task.checkCancellation()
        let saved: Int32
        switch target {
        case let .selected(token):
            guard selection == token else { throw ShelfError(message: "请重新打开专辑后再设置") }
            saved = aud_reader_set_skip(reader, revision, intro, outro)
        case let .playing(token):
            saved = aud_reader_set_playing_skip(reader, token, revision, intro, outro)
        }
        let error = saved == 0 ? failure() : nil
        guard var rule = currentRule(target) else {
            throw error ?? ShelfError(message: "播放内容已变化，请重新打开片头片尾设置")
        }
        if let error {
            guard rule.state >= 0, !error.signedOut,
                  rule.revision != revision || rule.state == 2 else { throw error }
            rule.state = 2
        }
        return rule
    }

    func seekPlayingChapter(_ key: String, _ index: UInt32) throws {
        try Task.checkCancellation()
        guard aud_reader_seek_playing_chapter(reader, key, index) == 1 else { throw failure() }
    }

    func control(_ action: Int32, _ at: Int64 = 0) throws {
        guard aud_reader_control(reader, action, at) == 1 else { throw failure() }
    }

    func playback() throws -> AudStatus { try playbackSnapshot().status }

    func playbackSnapshot() throws -> (status: AudStatus, levels: UInt64, jacket: UInt64) {
        var levels: UInt64 = 0
        let status = aud_reader_status_levels(reader,&levels)
        guard status.state >= 0, aud_reader_active(reader) == 1 else { throw failure() }
        return (status, levels, aud_reader_jacket_revision(reader))
    }
}

struct ProgressSnapshot: Sendable {
    let state: Int32
    let text: String
    let speed: UInt32
    let local: Int64
    let remote: Int64
    let token: UInt64
}

extension Shelf {
    func progress(global: Bool) throws -> ProgressSnapshot {
        let value = aud_reader_progress(reader, global ? 1 : 0)
        guard value.state >= 0 else { throw failure() }
        return ProgressSnapshot(state: value.state, text: String(cString: aud_reader_progress_text(reader)),
            speed: value.speed, local: value.local_ms, remote: value.remote_ms, token: value.token)
    }

    func sync(_ choice: Int32, token: UInt64) throws {
        guard aud_reader_sync(reader, choice, token) == 1 else { throw failure() }
    }

    func changeRate(transport: Bool, token: UInt64, percent: UInt32, mode: Int32) throws -> Controls {
        try Task.checkCancellation()
        guard aud_reader_apply_rate(reader, transport ? 1 : 0, token, percent, mode) == 1 else { throw failure() }
        return playerControls()
    }
}
