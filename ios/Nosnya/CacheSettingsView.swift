import SwiftUI

/// Settings → Cache: what each on-device cache takes, cleared one at a time.
/// Sizes and deleting are in the core (shared with Android); the picture cache
/// folder is the app's own Caches/img.
struct CacheSettingsView: View {
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var images: UInt64?
    @State private var cards: UInt64?
    @State private var database: UInt64?
    @State private var resetPending = false
    @State private var confirmDatabase = false

    var body: some View {
        List {
            Section {
                row(L("画像"), icon: "photo", bytes: images) {
                    Task {
                        _ = await ImageLoader.shared.clearAll()
                        await measure()
                    }
                }
                row(L("リンクカード"), icon: "link", bytes: cards) {
                    let engine = model.engine
                    Task {
                        _ = await Task.detached { engine.clearLinkCardCache() }.value
                        await measure()
                    }
                }
            } footer: {
                Text("消しても、表示するときにまた読み込みます。")
            }
            Section {
                if resetPending {
                    HStack {
                        Label("投稿とプロフィール", systemImage: "tray.full")
                        Spacer()
                        Text("次の起動で空にします").foregroundStyle(.secondary)
                    }
                    .accessibilityElement(children: .combine)
                    Button("取り消す") {
                        model.engine.cancelDatabaseReset()
                        resetPending = model.engine.databaseResetPending()
                    }
                } else {
                    row(L("投稿とプロフィール"), icon: "tray.full", bytes: database) { confirmDatabase = true }
                }
            } footer: {
                Text("次にアプリを開いたとき、リレーから読み直します。鍵・設定・下書き・ミュートは消えません。")
            }
        }
        .navigationTitle("キャッシュ")
        .task { await measure() }
        .confirmationDialog("投稿とプロフィールを空にしますか？", isPresented: $confirmDatabase, titleVisibility: .visible) {
            Button("次の起動で空にする", role: .destructive) {
                do { try model.engine.resetDatabaseOnRestart() } catch { model.toast = L("削除できませんでした") }
                resetPending = model.engine.databaseResetPending()
            }
            Button("やめる", role: .cancel) {}
        } message: {
            Text("アプリを閉じて開き直すと、リレーから読み直します。")
        }
    }

    private func row(_ title: String, icon: String, bytes: UInt64?, clear: @escaping () -> Void) -> some View {
        let size = bytes.map(format) ?? "…"
        return HStack {
            Label(title, systemImage: icon)
            Spacer()
            Text(size).foregroundStyle(.secondary).monospacedDigit()
            Button(role: .destructive, action: clear) {
                Image(systemName: "trash")
            }
            .buttonStyle(.borderless)
            .disabled(bytes == nil || bytes == 0)
            .accessibilityLabel(L("%@を消す", title))
        }
        .accessibilityElement(children: .contain)
    }

    /// "48 MB" in the app's language (never spelled out as "Zero KB")
    private func format(_ bytes: UInt64) -> String {
        Int64(clamping: bytes).formatted(.byteCount(style: .file, spellsOutZero: false).locale(settings.language.locale))
    }

    private func measure() async {
        let engine = model.engine
        let imagePath = ImageLoader.shared.diskPath
        let r = await Task.detached { (cacheDirBytes(path: imagePath), engine.linkCardCacheBytes(), engine.databaseBytes()) }.value
        images = r.0
        cards = r.1
        database = r.2
        resetPending = engine.databaseResetPending()
    }
}
