import MediaPlayer

/// Tells the core what the Music app plays, for a profile that shows its songs. Only
/// while the app is in front and the account wants it; iOS announces the changes.
@MainActor
final class MusicWatcher {
    private let engine: Engine
    private var inFront = false
    private var observers: [NSObjectProtocol] = []

    init(engine: Engine) { self.engine = engine }

    static var allowed: Bool { MPMediaLibrary.authorizationStatus() == .authorized }

    func appeared() {
        inFront = true
        update()
    }

    func left() {
        inFront = false
        stop()
    }

    /// The account, its setting or the permission may have changed.
    func update() {
        guard inFront, Self.allowed, engine.musicStatus().on else { return stop() }
        if observers.isEmpty {
            let music = MPMusicPlayerController.systemMusicPlayer
            music.beginGeneratingPlaybackNotifications()
            observers = [Notification.Name.MPMusicPlayerControllerNowPlayingItemDidChange, .MPMusicPlayerControllerPlaybackStateDidChange].map {
                NotificationCenter.default.addObserver(forName: $0, object: music, queue: .main) { [weak self] _ in
                    MainActor.assumeIsolated { self?.update() }
                }
            }
        }
        tell()
    }

    private func tell() {
        let music = MPMusicPlayerController.systemMusicPlayer
        guard music.playbackState == .playing, let item = music.nowPlayingItem, let song = NowPlayingSong(item) else {
            return engine.musicPlaying(song: nil, source: nil, left: nil)
        }
        let left = item.playbackDuration - music.currentPlaybackTime
        // the core asks Apple about the number, and only for a song it sends
        engine.musicPlaying(song: song, source: SongSource(item), left: item.playbackDuration > 0 && left.isFinite ? UInt32(min(max(left, 0), 86_400)) : nil)
    }

    private func stop() {
        guard !observers.isEmpty else { return }
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = []
        MPMusicPlayerController.systemMusicPlayer.endGeneratingPlaybackNotifications()
        engine.musicAway()
    }
}

extension SongSource {
    init(_ item: MPMediaItem) { self = .store(id: item.playbackStoreID, country: Locale.current.region?.identifier ?? "") }
}

extension NowPlayingSong {
    /// nil when Music does not give the title
    init?(_ item: MPMediaItem) {
        guard let title = item.title, !title.isEmpty else { return nil }
        self.init(title: title, artist: item.artist ?? item.albumArtist ?? "", album: item.albumTitle ?? "")
    }
}
