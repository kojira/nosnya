import SwiftUI

struct ReportTarget: Identifiable {
    let pubkey: String
    let name: String
    /// nil = report the person
    let noteId: String?
    var id: String { pubkey + (noteId ?? "") }
}

/// NIP-56 report: choose a reason, optional comment. Offers to mute too.
struct ReportSheet: View {
    let target: ReportTarget
    @EnvironmentObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var type = "spam"
    @State private var comment = ""
    @State private var alsoMute = true
    @State private var error: String?
    @State private var done = false

    static let types: [(String, String)] = [
        ("spam", "スパム・宣伝"),
        ("profanity", "嫌がらせ・差別・暴言"),
        ("nudity", "性的な内容"),
        ("illegal", "違法な内容"),
        ("impersonation", "なりすまし"),
        ("malware", "詐欺・マルウェア"),
        ("other", "その他"),
    ]

    var body: some View {
        NavigationStack {
            Form {
                if done {
                    VStack(spacing: 10) {
                        Image(systemName: "checkmark.circle.fill").font(.system(size: 44)).foregroundStyle(Theme.ok)
                        Text("通報しました").font(.headline)
                        Text("通報は Nostr の通報イベント（NIP-56）として送られ、リレーの運営者やほかのアプリが見られます。違法な内容はキュレーターが確認します。").font(.footnote).foregroundStyle(.secondary).multilineTextAlignment(.center)
                    }
                    .frame(maxWidth: .infinity).padding(.vertical, 12)
                } else {
                    Section("理由") {
                        Picker("", selection: $type) {
                            ForEach(Self.types, id: \.0) { Text($0.1).tag($0.0) }
                        }
                        .pickerStyle(.inline).labelsHidden()
                    }
                    Section("くわしく（なくてもよい）") {
                        TextField("", text: $comment, axis: .vertical).lineLimit(2...5)
                    }
                    Section {
                        Toggle("\(target.name) さんをミュートする", isOn: $alsoMute)
                    } footer: {
                        Text("ミュートすると、この人の投稿・メッセージ・通知が見えなくなります。⚙️ →「ミュート」で戻せます。")
                    }
                    if let error { Text(error).font(.footnote).foregroundStyle(.red) }
                }
            }
            .navigationTitle(target.noteId == nil ? "\(target.name) さんを通報" : "投稿を通報")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(done ? "閉じる" : "やめる") { dismiss() } }
                if !done { ToolbarItem(placement: .confirmationAction) { Button("送る", action: send) } }
            }
        }
        .presentationDetents([.large])
    }

    private func send() {
        do {
            if let n = target.noteId {
                _ = try model.engine.reportNote(noteId: n, author: target.pubkey, reportType: type, comment: comment)
            } else {
                _ = try model.engine.reportUser(pubkey: target.pubkey, reportType: type, comment: comment)
            }
            if alsoMute { _ = try? model.engine.setMuted(pubkey: target.pubkey, mute: true) }
            done = true
        } catch {
            self.error = "\(error)"
        }
    }
}

/// ⋯ menu on posts / messages: mute, report, copy.
struct ModerationMenu: View {
    let pubkey: String
    let name: String
    let noteId: String?
    var text: String = ""
    @EnvironmentObject var model: AppModel

    var body: some View {
        Menu {
            if !text.isEmpty {
                Button { UIPasteboard.general.string = text } label: { Label("テキストをコピー", systemImage: "doc.on.doc") }
            }
            if canAct {
                Button { _ = try? model.engine.setMuted(pubkey: pubkey, mute: true) } label: { Label("\(name) さんをミュート", systemImage: "speaker.slash") }
                Button(role: .destructive) { model.reportTarget = ReportTarget(pubkey: pubkey, name: name, noteId: noteId) } label: {
                    Label(noteId == nil ? "この人を通報" : "この投稿を通報", systemImage: "exclamationmark.bubble")
                }
            }
        } label: {
            Image(systemName: "ellipsis").frame(width: 24, height: 20).contentShape(Rectangle())
        }
        .accessibilityLabel("その他")
    }

    private var canAct: Bool {
        model.npub != nil && model.engine.signerKind() != "readonly" && pubkey != model.engine.myPubkey()
    }
}

/// Settings → ミュート
struct MuteSettingsView: View {
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var list = MuteList(people: [], words: [])
    @State private var word = ""

    var body: some View {
        Form {
            Section {
                Toggle("フォロー外からのリンク付きリプライを隠す", isOn: $settings.hideStrangerLinks)
                    .onChange(of: settings.hideStrangerLinks) { _, v in model.engine.setHideStrangerLinks(on: v) }
            } footer: {
                Text("フォローしていない人からの返信・メンションで、URL が入っているものを、通知・スレッド・タイムラインに出しません。捨て鍵のスパム（エアドロップの偽ページなど）よけです。")
            }
            Section {
                ForEach(list.people, id: \.pubkey) { p in
                    HStack {
                        RemoteImage(url: p.picture, size: 32) { Theme.color(for: p.pubkey) }.clipShape(Circle())
                        Text(p.name).lineLimit(1)
                        Spacer()
                        Button("解除") { _ = try? model.engine.setMuted(pubkey: p.pubkey, mute: false); reload() }
                            .buttonStyle(.bordered)
                    }
                }
                if list.people.isEmpty { Text("ミュートしている人はいません").foregroundStyle(.secondary) }
            } header: {
                Text("人")
            }
            Section {
                ForEach(list.words, id: \.self) { w in
                    HStack {
                        Text(w)
                        Spacer()
                        Button("解除") { _ = try? model.engine.setMutedWord(word: w, mute: false); reload() }.buttonStyle(.bordered)
                    }
                }
                HStack {
                    TextField("ミュートする言葉", text: $word).textInputAutocapitalization(.never)
                    Button("追加") {
                        _ = try? model.engine.setMutedWord(word: word, mute: true)
                        word = ""
                        reload()
                    }
                    .disabled(word.trimmingCharacters(in: .whitespaces).isEmpty)
                }
            } header: {
                Text("言葉")
            } footer: {
                Text("ミュートの一覧は Nostr のミュートリスト（NIP-51）として保存されます。ほかの Nostr アプリと共通です。")
            }
        }
        .navigationTitle("ミュート")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear(perform: reload)
    }

    private func reload() { list = model.engine.muteList() }
}

/// 利用規約とプライバシー（アプリ内）
struct TermsView: View {
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                Text(Terms.text).font(.callout)
                Link("問い合わせ: GitHub Issues", destination: URL(string: "https://github.com/kojira/nosnya/issues")!)
            }
            .padding()
        }
        .navigationTitle("利用規約とプライバシー")
        .navigationBarTitleDisplayMode(.inline)
    }
}

enum Terms {
    static let version = 1
    static let text = """
    のすにゃ 利用規約

    のすにゃは、分散型のネットワーク Nostr を読み書きするためのアプリです。投稿はあなたの鍵で署名され、あなたが選んだリレー（Nostr のサーバー）に送られます。のすにゃの開発者は、投稿を保存したり、消したりする立場にはありません。

    禁止事項
    のすにゃを使って、次のことをしてはいけません。不適切な内容や迷惑行為は許容されません（zero tolerance）。
    ・児童の性的な搾取にあたる内容、違法な内容の投稿や共有
    ・他人への嫌がらせ、脅迫、差別、暴力をあおる内容
    ・スパム、詐欺、マルウェアの配布
    ・他人へのなりすまし

    見たくないものへの対処
    ・投稿やメッセージの「⋯」、またはプロフィールから、相手をミュート（ブロック）できます。ミュートした人の投稿、メッセージ、通知は表示されません。
    ・同じメニューから通報できます。通報は Nostr の通報（NIP-56）として送られます。違法な内容の通報はキュレーターが 24 時間以内を目安に確認し、該当するものはアプリ上で表示されなくします。
    ・成人向けのチャンネルは、設定でオンにしない限り表示されません。

    プライバシー
    ・のすにゃは、あなたの秘密鍵を端末のキーチェーンにだけ保存し、外に送りません。
    ・のすにゃの開発者は、利用状況の収集や広告のための追跡をしていません。
    ・投稿、リアクション、フォロー、ミュートの一覧などは、Nostr の公開イベントとしてリレーに送られ、誰でも読めます。
    ・画像は、あなたが選んだ Blossom サーバーにアップロードされます。

    問い合わせ
    下のリンク（GitHub Issues）からお知らせください。
    """
}

/// First launch: agree to the terms before using the app.
struct TermsGate: ViewModifier {
    @AppStorage("termsAccepted") private var accepted = 0

    func body(content: Content) -> some View {
        content.fullScreenCover(isPresented: Binding(get: { accepted < Terms.version }, set: { _ in })) {
            NavigationStack {
                VStack(spacing: 0) {
                    ScrollView { Text(Terms.text).font(.callout).padding() }
                    Button { accepted = Terms.version } label: {
                        Text("同意してはじめる").font(.headline).frame(maxWidth: .infinity).padding(.vertical, 6)
                    }
                    .buttonStyle(.borderedProminent).tint(Theme.accent).padding()
                }
                .navigationTitle("利用規約").navigationBarTitleDisplayMode(.inline)
                .background(Color(.systemBackground))
            }
            .presentationBackground(Color(.systemBackground))
            .interactiveDismissDisabled()
        }
    }
}
