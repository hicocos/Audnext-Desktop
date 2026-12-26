import MediaPlayer

/// Publish only the app name to the OS. Book and account details stay in the
/// app's own windows. Register remote controls only while playback is active.
@MainActor
final class MediaKeys {
    private var handlers: [(MPRemoteCommand, Any)] = []
    private var previousState: Int32 = 0
    private var previousSecond: Int64 = -1
    private var previousSpeed: UInt32 = 0

    private func on(_ command: MPRemoteCommand, action: @escaping @MainActor () -> Void) {
        command.isEnabled = true
        let token = command.addTarget { _ in
            DispatchQueue.main.async { action() }
            return .success
        }
        handlers.append((command, token))
    }

    func update(_ player: PlaybackController) {
        guard player.active else { clear(); return }
        if handlers.isEmpty {
            let center = MPRemoteCommandCenter.shared()
            on(center.playCommand) { [weak player] in player?.resume() }
            on(center.pauseCommand) { [weak player] in player?.pause() }
            on(center.togglePlayPauseCommand) { [weak player] in player?.toggle() }
            on(center.stopCommand) { [weak player] in player?.command(0) }
            center.skipForwardCommand.preferredIntervals = [15]
            center.skipBackwardCommand.preferredIntervals = [15]
            on(center.skipForwardCommand) { [weak player] in
                if let player { player.seek(player.status.position + 15_000) }
            }
            on(center.skipBackwardCommand) { [weak player] in
                if let player { player.seek(player.status.position - 15_000) }
            }
        }
        let s = player.status
        if previousSecond == s.position / 1000 && previousState == s.state && previousSpeed == player.speed { return }
        previousSecond = s.position / 1000
        previousState = s.state
        previousSpeed = player.speed
        let info = MPNowPlayingInfoCenter.default()
        info.nowPlayingInfo = [
            MPMediaItemPropertyTitle: "Audnext",
            MPMediaItemPropertyPlaybackDuration: Double(s.duration) / 1000,
            MPNowPlayingInfoPropertyElapsedPlaybackTime: Double(s.position) / 1000,
            MPNowPlayingInfoPropertyPlaybackRate: s.state == 2 ? Double(player.speed) / 100 : 0.0
        ]
        info.playbackState = s.state == 3 ? .paused : .playing
    }

    func clear() {
        guard !handlers.isEmpty else { return }
        for (command, token) in handlers {
            command.removeTarget(token)
            command.isEnabled = false
        }
        handlers.removeAll()
        previousState = 0
        MPNowPlayingInfoCenter.default().playbackState = .stopped
        MPNowPlayingInfoCenter.default().nowPlayingInfo = nil
    }
}
