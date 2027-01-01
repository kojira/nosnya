import AVFAudio
import MediaPlayer
import SwiftUI

/// What the ♪ button found. iOS tells apps only about the Music app's songs.
enum NowPlaying {
    case song(NowPlayingSong, MPMediaItem)
    case noAccess
    case nothingPlaying
    /// something plays, but not in Music, or Music does not say what
    case unreadable

    /// Asks the Music app once. The first time, iOS asks the user for permission.
    @MainActor
    static func read() async -> NowPlaying {
        guard await allowed() else { return .noAccess }
        let music = MPMusicPlayerController.systemMusicPlayer
        let playing = music.playbackState == .playing || music.currentPlaybackRate > 0
        // the last song of Music stays there while another app plays
        if !playing, AVAudioSession.sharedInstance().isOtherAudioPlaying { return .unreadable }
        guard playing || music.playbackState == .paused, let item = music.nowPlayingItem else { return playing ? .unreadable : .nothingPlaying }
        guard let song = NowPlayingSong(item) else { return .unreadable }
        return .song(song, item)
    }

    nonisolated static func allowed() async -> Bool {
        guard MPMediaLibrary.authorizationStatus() == .notDetermined else { return MPMediaLibrary.authorizationStatus() == .authorized }
        return await withCheckedContinuation { done in
            MPMediaLibrary.requestAuthorization { done.resume(returning: $0 == .authorized) }
        }
    }

    var problem: (title: String, text: String)? {
        switch self {
        case .song: nil
        case .noAccess: (L("曲を読む許可が必要です"), L("設定で「メディアと Apple Music」をオンにして、もう一度試してください。"))
        case .nothingPlaying: (L("再生中の曲がありません"), L("「ミュージック」アプリで曲を再生してから、♪ を押してください。"))
        case .unreadable: (L("この曲は読めません"), L("iOS で読めるのは「ミュージック」アプリの曲だけです。"))
        }
    }
}

extension Settings {
    /// The user's format, or the first one in the display language.
    var shownNowPlayingFormat: String {
        nowPlayingFormat.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? Self.firstNowPlayingFormat : nowPlayingFormat
    }
    static var firstNowPlayingFormat: String { L("♪ {title} / {artist} #なうぷれ") }
}

/// ♪: puts the song being listened to into the post being written, at the cursor.
/// Music is asked only when it is tapped. The addresses of its page and cover follow at the
/// end of the text, if the user wants them; the picture itself is never uploaded.
struct NowPlayingButton: View {
    let cursor: TextCursor
    @ObservedObject var tray: AttachmentTray
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.openURL) private var openURL
    @State private var reading = false
    @State private var problem: NowPlaying?

    var body: some View {
        if settings.nowPlayingButton, model.npub != nil, model.engine.signerKind() != "readonly" {
            Button { insert() } label: {
                Image(systemName: "music.note").font(.system(size: 18)).foregroundStyle(.secondary)
                    .frame(width: 34, height: 38).contentShape(Rectangle())
            }
            .disabled(reading || tray.sending)
            .accessibilityLabel(L("聴いている曲を入れる"))
            .onChange(of: model.npub) { _, _ in tray.forgetLinks() }   // also when it comes back to this account
            .alert(problem?.problem?.title ?? "", isPresented: Binding(get: { problem != nil }, set: { if !$0 { problem = nil } }), presenting: problem) { p in
                if case .noAccess = p {
                    Button("設定を開く") { if let u = URL(string: UIApplication.openSettingsURLString) { openURL(u) } }
                    Button("キャンセル", role: .cancel) {}
                } else {
                    Button("閉じる", role: .cancel) {}
                }
            } message: { Text($0.problem?.text ?? "") }
        }
    }

    private func insert() {
        reading = true
        Task {
            let found = await NowPlaying.read()
            reading = false
            guard case let .song(song, item) = found else { problem = found; return }
            guard !tray.sending else { return }   // the post went on its way meanwhile
            let piece = nowPlayingText(format: settings.shownNowPlayingFormat, song: song)
            cursor.insert { nowPlayingInsertion(piece: piece, before: $0, after: $1) }
            tray.forgetLinks()   // of the song before
            let (page, cover) = (settings.nowPlayingLink, settings.nowPlayingCover)
            guard page || cover, !piece.isEmpty else { return }
            tray.findLinks(page: page, cover: cover, of: song, from: SongSource(item), put: piece, at: cursor, engine: model.engine)
        }
    }
}

/// Settings → なうプレ: the ♪ button, its text, link and cover, and the songs on the profile.
struct NowPlayingSettingsView: View {
    @EnvironmentObject var settings: Settings
    @State private var format = ""
    @State private var focused = false
    @State private var cursor = TextCursor()

    var body: some View {
        List {
            Section {
                Toggle("♪ ボタンを出す", isOn: $settings.nowPlayingButton)
                Toggle("再生リンクを付ける", isOn: $settings.nowPlayingLink)
                Toggle("ジャケット画像を付ける", isOn: $settings.nowPlayingCover)
            } footer: {
                Text("♪ を押すと、「ミュージック」アプリで聴いている曲を投稿欄に入れます。自動では投稿しません。\n\n再生リンクは Apple Music の曲のページ、ジャケット画像は Apple にある画像の URL です。オンにすると、文の最後に入れます。画像はアップロードしません。URL は、曲の番号か、曲名とアーティストを Apple に送って探します。\n\n投稿を見る人の端末は、画像やリンクのプレビューを Apple から取得します。そのとき、IP アドレスが Apple に伝わります。")
            }
            MusicStatusSection()
            Section("文の形") {
                ImagePasteField(placeholder: Settings.firstNowPlayingFormat, text: $format, focused: $focused, lines: 1...5, tint: UIColor(Theme.accent),
                                takesImages: false, cursor: cursor) { _ in }
                FlowLayout(spacing: 8) {
                    field("曲名", "{title}")
                    field("アーティスト", "{artist}")
                    field("アルバム", "{album}")
                }
                .buttonStyle(.bordered)
                Button("初期値に戻す") { format = Settings.firstNowPlayingFormat }
                    .disabled(settings.nowPlayingFormat.isEmpty)
            }
            Section("プレビュー") {
                Text(nowPlayingText(format: settings.shownNowPlayingFormat, song: NowPlayingSong(title: L("ねこのワルツ"), artist: L("のすにゃ楽団"), album: L("月夜"))))
            }
        }
        .navigationTitle("なうプレ")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear { if format.isEmpty { format = settings.shownNowPlayingFormat } }
        // the first format is not stored: it follows the display language
        .onChange(of: format) { _, new in settings.nowPlayingFormat = new == Settings.firstNowPlayingFormat ? "" : new }
    }

    private func field(_ label: LocalizedStringKey, _ name: String) -> some View {
        Button(label) { cursor.insert(replacing: true) { before, _ in nowPlayingField(field: name, before: before) } }
    }
}

/// Whether the profile of this account shows the song being listened to (NIP-38).
private struct MusicStatusSection: View {
    @EnvironmentObject var model: AppModel
    @Environment(\.openURL) private var openURL
    @State private var status = MusicStatus(on: false, error: nil)
    @State private var asking = false
    @State private var refused = false

    var body: some View {
        Section {
            Toggle("聴いている曲をプロフィールに出す", isOn: Binding(get: { status.on }, set: { if $0 { asking = true } else { set(false) } }))
                .disabled(model.npub == nil || model.engine.signerKind() == "readonly")
            if let error = status.error {
                Label(L("止まりました：%@", AppLanguage.coreMessage(error)), systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.secondary)
            } else if status.on, !MusicWatcher.allowed {
                Label("曲を読む許可が必要です", systemImage: "exclamationmark.triangle").font(.footnote).foregroundStyle(.secondary)
            }
        } footer: {
            Text("曲名とアーティストが出ます。分かるときは、ジャケットも出ます。だれでも見られます。\n\nジャケットは、曲の番号か、曲名とアーティストを Apple に送って調べます。のすにゃを開いている間だけ動きます。")
        }
        .onAppear { status = model.engine.musicStatus() }
        .onCoreChange { status = model.engine.musicStatus() }
        .alert("聴いている曲を公開しますか？", isPresented: $asking) {
            Button("オンにする") { turnOn() }
            Button("キャンセル", role: .cancel) {}
        } message: {
            Text("曲が変わるたびに、曲名とアーティスト、分かるときはジャケットと曲のページを、プロフィールに公開します。だれでも見られます。\n\n動くのは、のすにゃを開いている間だけです。\n\n署名アプリでログインしていると、曲ごとに承認を求められることがあります。")
        }
        .alert(NowPlaying.noAccess.problem?.title ?? "", isPresented: $refused) {
            Button("設定を開く") { if let u = URL(string: UIApplication.openSettingsURLString) { openURL(u) } }
            Button("キャンセル", role: .cancel) {}
        } message: { Text(NowPlaying.noAccess.problem?.text ?? "") }
    }

    private func turnOn() {
        let account = model.npub
        Task {
            guard await NowPlaying.allowed() else { refused = true; return }
            if model.npub == account { set(true) }
        }
    }

    private func set(_ on: Bool) {
        model.engine.setMusicStatus(on: on)
        status = model.engine.musicStatus()
        model.music.update()
    }
}
