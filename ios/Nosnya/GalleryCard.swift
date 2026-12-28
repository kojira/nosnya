import SwiftUI

/// Song version opened from the creative gallery.
struct StudioRoute: Hashable { let id: String }

/// Token prefix of songs played from gallery cards, so leaving the tab stops only these.
let galleryPlayPrefix = "gallery:"

/// One work of the creative gallery as a full-width card. The card itself is the button
/// that opens the work; only the play button, the author's name (its text, not a
/// 44 pt area) and the reaction chips and ＋ sit above it and do something else.
struct GalleryCard: View {
    let row: GalleryWork
    let onOpen: () -> Void

    /// The work the card opens: the drawing when the row is a drawing, else the song.
    private var opensDrawing: Bool { row.drawing.map { $0.id == row.id } ?? false }
    private var title: String {
        let text = opensDrawing ? row.drawing?.title : row.music?.title
        return (text ?? "").isEmpty ? L("無題") : text ?? ""
    }
    private var author: (name: String, pubkey: String, picture: String?) {
        if opensDrawing, let d = row.drawing { return (d.author, d.pubkey, d.picture) }
        if let m = row.music { return (m.author, m.owner, row.musicPicture) }
        return ("", "", nil)
    }

    /// The version reactions go to: the work the card opens.
    private var reactionTarget: (id: String, author: String) {
        if opensDrawing, let d = row.drawing { return (d.id, d.pubkey) }
        if let m = row.music { return (m.id, m.owner) }
        return (row.id, "")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let drawing = row.drawing {
                DrawingThumb(content: drawing.content, side: 720)
                    .overlay(alignment: .topTrailing) {
                        if row.scenes > 1 {
                            Label(String(row.scenes), systemImage: "photo.stack").font(.caption2.bold())
                                .padding(.horizontal, 6).padding(.vertical, 3)
                                .background(.ultraThinMaterial, in: Capsule()).padding(6)
                                .accessibilityLabel(L("シーン %@ 枚", row.scenes))
                        }
                    }
                    .allowsHitTesting(false)
            }
            HStack(spacing: 12) {
                if let music = row.music { GalleryPlayButton(workID: row.id, song: music) }
                VStack(alignment: .leading, spacing: 6) {
                    HStack(spacing: 4) {
                        Text(title).font(.headline).lineLimit(2).fixedSize(horizontal: false, vertical: true)
                            .foregroundStyle(title == L("無題") ? .secondary : .primary)
                        if row.drawing?.collab ?? "none" != "none" {
                            Image(systemName: "person.2.fill").font(.caption2).foregroundStyle(Theme.accent)
                        }
                    }.allowsHitTesting(false)
                    AuthorLine(name: author.name, pubkey: author.pubkey, picture: author.picture, tightTapArea: true)
                        .font(.caption).foregroundStyle(.secondary)
                    // a drawing set to someone else's song also names the song's author
                    if opensDrawing, let music = row.music, music.owner != author.pubkey {
                        AuthorLine(name: music.author, pubkey: music.owner, picture: row.musicPicture, tightTapArea: true)
                            .font(.caption).foregroundStyle(.secondary)
                    }
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.right").font(.footnote.weight(.semibold)).foregroundStyle(.tertiary)
                    .allowsHitTesting(false)
            }
            // only the chips and ＋ react; the rest of the row still opens the work
            WorkReactions(id: reactionTarget.id, author: reactionTarget.author, compact: true)
        }
        .showsPosts([row.drawing?.id, row.music?.id].compactMap { $0 })
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background {
            Button(action: onOpen) { RoundedRectangle(cornerRadius: 14).fill(Theme.bubble) }
                .buttonStyle(.plain)
                .accessibilityLabel(L("%@、%@、詳細を開く", title, author.name))
        }
    }
}

/// Plays the work's song at once, with forks layered from the root as on the detail screen.
private struct GalleryPlayButton: View {
    let workID: String
    let song: StudioVersion
    @EnvironmentObject private var model: AppModel
    @ObservedObject private var player = SongPlayer.shared
    @State private var loading = false

    private var token: String { galleryPlayPrefix + workID }
    private var playing: Bool { player.owner == token }

    var body: some View {
        Button(action: toggle) {
            ZStack {
                if loading { ProgressView() } else {
                    Image(systemName: playing ? "stop.circle.fill" : "play.circle.fill")
                        .font(.system(size: 40)).foregroundStyle(Theme.accent)
                }
            }.frame(width: 44, height: 44).contentShape(Circle())
        }
        .buttonStyle(.plain)
        .disabled(loading)
        .accessibilityLabel(playing ? L("曲を停止") : L("曲を再生"))
    }

    private func toggle() {
        if playing { player.stop(); return }
        loading = true
        // the version's score already layers every track from the root (JP-04), as on the detail screen
        let score = song.score
        Task {
            let audio = await Task.detached { auditionScore(score: score) }.value
            loading = false
            guard let audio else { model.toast = L("曲を読めませんでした"); return }
            do { try player.play(audio, token: token) }
            catch { model.toast = L("曲を再生できません：%@", error.localizedDescription) }
        }
    }
}
