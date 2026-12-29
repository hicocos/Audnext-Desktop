import MediaPlayer
import AppKit

/// System transport is active only during playback. Metadata is opt-in.
@MainActor
final class MediaKeys {
    private var handlers: [(MPRemoteCommand, Any)] = []
    private var previousState: Int32 = 0
    private var previousSecond: Int64 = -1
    private var previousVisible = false
    private var previousToken: UUID?
    private var previousJacket: UInt64 = 0
    private var artwork: MPMediaItemArtwork?
    private var seekHandler: Any?
    private var seekStart: Int64 = -1
    private var seekEnd: Int64 = -1
    private var previousSpeed: UInt32 = 0
    private var previousJump: UInt32 = 0

    private func on(_ command: MPRemoteCommand, action: @escaping @MainActor () -> Void) {
        command.isEnabled = true
        let token = command.addTarget { _ in
            DispatchQueue.main.async { action() }
            return .success
        }
        handlers.append((command, token))
    }

    // Bind a system drag to the item and episode that produced its timeline.
    private func bindSeek(_ player: PlaybackController, start: Int64, end: Int64) {
        let command = MPRemoteCommandCenter.shared().changePlaybackPositionCommand
        if let seekHandler { command.removeTarget(seekHandler) }
        seekStart = start
        seekEnd = end
        let token = player.album?.token
        command.isEnabled = true
        seekHandler = command.addTarget { [weak player] event in
            guard let seek = event as? MPChangePlaybackPositionCommandEvent else { return .commandFailed }
            let ms = seek.positionTime * 1000
            guard ms.isFinite, ms >= 0, ms <= Double(end-start) + 1 else { return .commandFailed }
            let target = start + min(end-start-1,Int64(ms))
            DispatchQueue.main.async {
                guard let player, player.active, player.album?.token == token,
                      player.transportStart == start, player.transportEnd == end else { return }
                player.seek(target)
            }
            return .success
        }
    }

    func update(_ player: PlaybackController) {
        guard player.active else { clear(); return }
        if handlers.isEmpty {
            let center = MPRemoteCommandCenter.shared()
            on(center.playCommand) { [weak player] in player?.resume() }
            on(center.pauseCommand) { [weak player] in player?.pause() }
            on(center.togglePlayPauseCommand) { [weak player] in player?.toggle() }
            on(center.likeCommand) { [weak player] in player?.likeCurrent(true) }
            center.likeCommand.localizedTitle = "收藏音频"
            on(center.stopCommand) { [weak player] in player?.command(0) }
            on(center.previousTrackCommand) { [weak player] in player?.command(4) }
            on(center.nextTrackCommand) { [weak player] in player?.command(5) }
            previousJump = 0
            on(center.skipForwardCommand) { [weak player] in
                if let player { player.skipSeconds(1) }
            }
            on(center.skipBackwardCommand) { [weak player] in
                if let player { player.skipSeconds(-1) }
            }
        }
        if player.jump != previousJump {
            let center = MPRemoteCommandCenter.shared()
            center.skipForwardCommand.preferredIntervals = [NSNumber(value: player.jump)]
            center.skipBackwardCommand.preferredIntervals = [NSNumber(value: player.jump)]
            previousJump = player.jump
        }
        let like = MPRemoteCommandCenter.shared().likeCommand
        like.isEnabled = player.heart.token != 0
        like.isActive = player.heart.state == 1
        let s = player.status
        let start = player.transportStart, end = player.transportEnd
        let at = player.transportPosition
        let seekChanged = seekHandler == nil || previousToken != player.album?.token || seekStart != start || seekEnd != end
        if seekChanged { bindSeek(player, start: start, end: end) }
        if !seekChanged && previousSecond == at / 1000 && previousState == s.state && previousSpeed == player.speed &&
            previousVisible == player.mediaPublic && previousToken == player.album?.token && previousJacket == player.jacketRevision { return }
        if previousToken != player.album?.token || previousVisible != player.mediaPublic || previousJacket != player.jacketRevision {
            previousJacket = player.jacketRevision
            previousVisible = player.mediaPublic
            previousToken = player.album?.token
            artwork = nil
            if player.mediaPublic, let image = player.artwork {
                artwork = MPMediaItemArtwork(boundsSize: image.size, requestHandler: { _ in image })
            }
        }
        previousSecond = at / 1000
        previousState = s.state
        previousSpeed = player.speed
        let info = MPNowPlayingInfoCenter.default()
        var data: [String: Any] = [
            MPMediaItemPropertyTitle: "Audnext",
            MPMediaItemPropertyPlaybackDuration: Double(end-start) / 1000,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: Double(at-start) / 1000,
            MPNowPlayingInfoPropertyPlaybackRate: s.state == 2 ? Double(player.speed) / 100 : 0.0
        ]
        if player.mediaPublic, let book = player.album {
            data[MPMediaItemPropertyTitle] = book.chapterIndex(at: at).map { book.chapters[$0].name } ?? book.title
            data[MPMediaItemPropertyAlbumTitle] = book.title
            data[MPMediaItemPropertyArtist] = book.credits.replacingOccurrences(of: "\n", with: " · ")
            if let artwork { data[MPMediaItemPropertyArtwork] = artwork }
        }
        info.nowPlayingInfo = data
        info.playbackState = s.state == 3 ? .paused : .playing
    }

    func clear() {
        if let token = seekHandler {
            let command = MPRemoteCommandCenter.shared().changePlaybackPositionCommand
            command.removeTarget(token)
            command.isEnabled = false
            seekHandler = nil
        }
        guard !handlers.isEmpty else { return }
        for (command, token) in handlers {
            command.removeTarget(token)
            command.isEnabled = false
        }
        handlers.removeAll()
        previousState = 0
        previousToken = nil
        artwork = nil
        MPNowPlayingInfoCenter.default().playbackState = .stopped
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
    }
}
