import SwiftUI
import UniformTypeIdentifiers

/// First launch: what the app is, how Nostr works, how to start, then the promises
/// (the terms, agreed once per `Terms.version`). When the terms change, only the
/// promises are shown. Someone looking around without an account comes back to
/// "how to start" when they try to write (`AppModel.askToStart`).
struct OnboardingGate: ViewModifier {
    @ObservedObject var model: AppModel
    @AppStorage("termsAccepted") private var accepted = 0

    private var shown: Bool { accepted < Terms.version || model.askToStart }

    func body(content: Content) -> some View {
        content.fullScreenCover(isPresented: Binding(get: { shown }, set: { _ in })) {
            OnboardingView(mode: mode, finish: finish)
                .environmentObject(model)
                .environmentObject(Settings.shared)
                .environment(\.locale, Settings.shared.language.locale)
                .presentationBackground(Color(.systemBackground))
                .interactiveDismissDisabled()
        }
    }

    private var mode: OnboardingMode {
        if accepted >= Terms.version { return .startWriting }
        // agreed to an older version, or already has an account on this device (reinstall)
        if accepted > 0 || model.npub != nil { return .termsOnly }
        // UI test hook: -onboardingStep <step>
        if let s = UserDefaults.standard.string(forKey: "onboardingStep").flatMap(OnboardingStep.init(rawValue:)) { return .testStep(s) }
        return .full
    }

    private func finish(agreed: Bool) {
        if agreed { accepted = Terms.version }
        model.askToStart = false
    }
}

enum OnboardingMode: Equatable {
    /// first launch: everything
    case full
    /// the terms changed: only the promises
    case termsOnly
    /// looking around without an account, then tried to write: from "how to start", no promises
    case startWriting
    case testStep(OnboardingStep)
}

enum OnboardingStep: String, Hashable {
    case nostr, start, profile, newAccount, login, accountLogin, signer, channels, notify, rules
}

/// How the person started (decides what follows the channel screen).
enum OnboardingPath {
    case new, login, look
}

struct OnboardingView: View {
    /// fixed when the cover opens (signing in on the way must not change the flow)
    @State private var mode: OnboardingMode
    let finish: (Bool) -> Void

    init(mode: OnboardingMode, finish: @escaping (Bool) -> Void) {
        _mode = State(initialValue: mode)
        self.finish = finish
    }
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var stack: [OnboardingStep] = []
    @State private var chosen = OnboardingPath.look
    @State private var featured: FeaturedChannels?
    @State private var loadingFeatured = false
    @State private var picked: Set<String> = []
    // new account
    // UI test hook: -onboardingName <display name>
    @State private var displayName = UserDefaults.standard.string(forKey: "onboardingName") ?? ""
    @State private var icon: (Data, UTType?)?
    @State private var iconPreview: UIImage?

    var body: some View {
        NavigationStack(path: $stack) {
            root
                .navigationDestination(for: OnboardingStep.self) { screen($0) }
        }
        .tint(Theme.accent)
        .onAppear {
            if case .testStep(let s) = mode {
                // (channels: shown as after a login, so the join buttons are visible; -onboardingLook YES: as when looking around)
                chosen = s == .newAccount || s == .profile ? .new : ([.login, .accountLogin, .channels].contains(s) ? .login : .look)
                if UserDefaults.standard.bool(forKey: "onboardingLook") { chosen = .look }
                if s == .channels { withFeatured { _ in stack = [s] } } else { stack = [s] }
            }
            if mode == .startWriting { chosen = .new }
        }
    }

    @ViewBuilder private var root: some View {
        switch mode {
        case .termsOnly: OnboardingRules(updated: true) { finish(true) }
        case .startWriting: start.toolbar { ToolbarItem(placement: .cancellationAction) { closeButton } }
        default: OnboardingWelcome { stack.append(.nostr) }
        }
    }

    private var closeButton: some View {
        Button { finish(false) } label: { Image(systemName: "xmark") }.accessibilityLabel("閉じる")
    }

    @ViewBuilder private func screen(_ s: OnboardingStep) -> some View {
        switch s {
        case .nostr: OnboardingNostr { stack.append(.start) }
        case .start: start
        case .profile:
            OnboardingProfile(name: $displayName, preview: $iconPreview) { raw, type in icon = (raw, type) } next: { stack.append(.newAccount) }
        case .newAccount:
            OnboardingSecretForm(creating: true, displayName: displayName, icon: icon) { afterSignIn() }
        case .login:
            OnboardingLogin(byPassword: { stack.append(.accountLogin) }, bySigner: { stack.append(.signer) }, done: afterSignIn, lookOnly: { chosen = .look; afterLook() })
        case .accountLogin:
            OnboardingSecretForm(creating: false, displayName: "", icon: nil) { afterSignIn() }
        case .signer:
            RemoteLoginView(onDone: afterSignIn)
        case .channels:
            OnboardingChannels(featured: featured ?? FeaturedChannels(defaults: [], picks: []), canJoin: chosen != .look, picked: $picked) { channelsDone() }
        case .notify:
            OnboardingNotify { notifyDone() }
        case .rules:
            OnboardingRules(updated: false) { finish(true) }
        }
    }

    private var start: some View {
        OnboardingStart(
            new: { chosen = .new; stack.append(.profile) },
            login: { chosen = .login; stack.append(.login) },
            look: mode == .startWriting ? nil : { chosen = .look; afterLook() }
        )
        .task { loadFeatured() }
    }

    private func loadFeatured() {
        guard featured == nil, !loadingFeatured else { return }
        loadingFeatured = true
        let engine = model.engine
        let lang = settings.language.resolved(preferences: Locale.preferredLanguages) == .ja ? "ja" : "en"
        Task {
            let f = await Task.detached { engine.featuredChannels(language: lang) }.value
            featured = f
            loadingFeatured = false
        }
    }

    /// The channel screen is skipped while curators feature nothing.
    private func withFeatured(_ go: @escaping (Bool) -> Void) {
        loadFeatured()
        Task {
            var f = featured
            while f == nil { try? await Task.sleep(for: .milliseconds(200)); f = featured }
            go(!(f?.defaults.isEmpty ?? true && f?.picks.isEmpty ?? true))
        }
    }

    private var pastSignIn: Bool { stack.contains { [.channels, .notify, .rules].contains($0) } }

    private func afterSignIn() {
        guard model.npub != nil, !pastSignIn else { return }
        withFeatured { any in
            // signed in twice while the channels were loading: go on once
            guard !pastSignIn else { return }
            if any { stack.append(.channels) } else if PushNotifications.service != nil { stack.append(.notify) } else { notifyDone() }
        }
    }

    private func afterLook() {
        // read-only login after trying to write: nothing more to agree to
        if mode == .startWriting { finish(false); return }
        withFeatured { any in stack.append(any ? .channels : .rules) }
    }

    private func channelsDone() {
        if chosen != .look, let f = featured {
            let ids = f.defaults.map(\.id) + f.picks.map(\.id).filter { picked.contains($0) }
            let engine = model.engine
            Task.detached { _ = try? engine.joinChannels(channelIds: ids) }
        }
        if chosen == .look { stack.append(.rules) } else { PushNotifications.service != nil ? stack.append(.notify) : notifyDone() }
    }

    private func notifyDone() {
        // started writing after looking around: the promises were agreed already
        if mode == .startWriting { finish(false) } else { stack.append(.rules) }
    }
}

// MARK: - Screens

/// Big icon button used for "next" (icon first, the label is for VoiceOver).
private struct NextButton: View {
    var label = L("次へ")
    var icon = "arrow.right"
    var disabled = false
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            Image(systemName: icon).font(.title2.bold()).frame(width: 64, height: 64)
                .background(Circle().fill(disabled ? Color(.tertiarySystemFill) : Theme.accent))
                .foregroundStyle(.white)
        }
        .disabled(disabled)
        .accessibilityLabel(label)
        .frame(maxWidth: .infinity)
    }
}

/// Wide icon + text button for the final action of a screen.
private struct ActionButton: View {
    let title: String
    let icon: String
    var disabled = false
    var busy = false
    let action: () -> Void
    var body: some View {
        Button(action: action) {
            HStack(spacing: 8) {
                if busy { ProgressView().tint(.white) } else { Image(systemName: icon) }
                Text(title)
            }
            .font(.headline).frame(maxWidth: .infinity).padding(.vertical, 8)
        }
        .buttonStyle(.borderedProminent).tint(Theme.accent)
        .disabled(disabled || busy)
    }
}

private struct Feature: View {
    let icon: String
    let title: String
    let text: String
    var body: some View {
        HStack(alignment: .top, spacing: 14) {
            Image(systemName: icon).font(.title2).foregroundStyle(Theme.accent).frame(width: 34)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(title).font(.headline)
                Text(text).font(.subheadline).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            }
            Spacer(minLength: 0)
        }
        .padding(14)
        .background(RoundedRectangle(cornerRadius: 14).fill(Color(.secondarySystemBackground)))
        .accessibilityElement(children: .combine)
    }
}

private struct OnboardingPage<Content: View, Footer: View>: View {
    let title: String
    var subtitle: String? = nil
    @ViewBuilder var content: () -> Content
    @ViewBuilder var footer: () -> Footer
    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    Text(title).font(.largeTitle.bold()).fixedSize(horizontal: false, vertical: true)
                    if let subtitle { Text(subtitle).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true) }
                    content()
                }
                .padding(.horizontal, 22).padding(.top, 8).padding(.bottom, 16)
            }
            .scrollDismissesKeyboard(.interactively)
            VStack(spacing: 8) { footer() }.padding(.horizontal, 22).padding(.bottom, 12)
        }
        .navigationBarTitleDisplayMode(.inline)
    }
}

private struct OnboardingWelcome: View {
    let next: () -> Void
    var body: some View {
        OnboardingPage(title: L("のすにゃ"), subtitle: L("みんなでおしゃべりする、Nostr のアプリ")) {
            Image("AppIcon-f2-preview").resizable().frame(width: 96, height: 96)
                .clipShape(RoundedRectangle(cornerRadius: 22)).frame(maxWidth: .infinity).padding(.vertical, 6)
                .accessibilityHidden(true)
            Feature(icon: "bubble.left.and.bubble.right.fill", title: L("チャットが中心"), text: L("話題ごとのチャンネルに入って、気軽におしゃべり。タイムラインもあります。"))
            Feature(icon: "paintbrush.pointed.fill", title: L("描いて、作って、見せる"), text: L("お絵描きや作曲をアプリの中で。できたらそのまま投稿。"))
            Feature(icon: "key.fill", title: L("アカウントはあなたのもの"), text: L("運営会社がいないので、消されたり、閉じ込められたりしません。ほかの Nostr アプリでもそのまま使えます。"))
        } footer: {
            NextButton(label: L("はじめる"), action: next)
        }
        .toolbar(.hidden, for: .navigationBar)
    }
}

private struct OnboardingNostr: View {
    let next: () -> Void
    var body: some View {
        OnboardingPage(title: L("Nostr のしくみ"), subtitle: L("投稿は、世界中のいろいろな人が動かしている「リレー」というサーバーを通って、みんなに届きます。")) {
            HStack {
                node("person.fill", L("あなた"))
                Image(systemName: "arrow.right").foregroundStyle(Theme.accent)
                node("antenna.radiowaves.left.and.right", L("リレー（いくつも）"))
                Image(systemName: "arrow.right").foregroundStyle(Theme.accent)
                node("person.3.fill", L("みんな"))
            }
            .padding(.vertical, 18).padding(.horizontal, 8)
            .background(RoundedRectangle(cornerRadius: 16).fill(Color(.secondarySystemBackground)))
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(L("あなた → リレー（いくつも） → みんな"))
            Feature(icon: "key.fill", title: L("アカウントは、どのアプリでも同じ"), text: L("Nostr のアプリならどれでも、同じアカウントで使えます。"))
            Feature(icon: "antenna.radiowaves.left.and.right", title: L("リレーはおまかせで大丈夫"), text: L("よく使われるリレーを最初から選んであります。あとから設定で変えられます。"))
        } footer: {
            NextButton(action: next)
        }
    }

    private func node(_ icon: String, _ text: String) -> some View {
        VStack(spacing: 6) {
            Image(systemName: icon).font(.system(size: 28)).foregroundStyle(Theme.accent)
            Text(text).font(.caption).multilineTextAlignment(.center)
        }
        .frame(maxWidth: .infinity)
    }
}

private struct OnboardingStart: View {
    let new: () -> Void
    let login: () -> Void
    let look: (() -> Void)?
    var body: some View {
        OnboardingPage(title: L("どうやって始める？"), subtitle: L("あとから変えられます。")) {
            choice("sparkles", L("はじめて使う"), L("アカウント名とパスワードを決めます。1 分くらい。"), new)
            choice("key.fill", L("アカウントを持っている"), L("パスワード、署名アプリ、nsec でログイン"), login)
            if let look { choice("eyes", L("まずは見てみる"), L("ログインせずにのぞけます。書き込むときにアカウントを作れます。"), look) }
        } footer: { EmptyView() }
    }

    private func choice(_ icon: String, _ title: String, _ text: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 14) {
                Image(systemName: icon).font(.title2).foregroundStyle(Theme.accent).frame(width: 34)
                VStack(alignment: .leading, spacing: 3) {
                    Text(title).font(.headline).foregroundStyle(.primary)
                    Text(text).font(.subheadline).foregroundStyle(.secondary).multilineTextAlignment(.leading)
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.right").foregroundStyle(.tertiary)
            }
            .padding(16)
            .background(RoundedRectangle(cornerRadius: 14).fill(Color(.secondarySystemBackground)))
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
    }
}

private struct OnboardingProfile: View {
    @Binding var name: String
    @Binding var preview: UIImage?
    let picked: (Data, UTType?) -> Void
    let next: () -> Void
    var body: some View {
        OnboardingPage(title: L("名前を決めよう"), subtitle: L("みんなに見える名前です。あとで変えられます。")) {
            Button {
                PhotoPicker.pickImage { raw, type in
                    guard let raw, let thumb = AttachmentTray.thumbnail(raw, px: 240) else { return }
                    preview = thumb
                    picked(raw, type)
                }
            } label: {
                Group {
                    if let preview { Image(uiImage: preview).resizable().scaledToFill() } else {
                        Color(.secondarySystemFill).overlay(Image(systemName: "camera.fill").font(.title).foregroundStyle(Theme.accent))
                    }
                }
                .frame(width: 96, height: 96).clipShape(Circle())
            }
            .buttonStyle(.plain)
            .frame(maxWidth: .infinity)
            .accessibilityLabel(L("アイコンを選ぶ"))
            Text("アイコン（なくても進めます）").font(.footnote).foregroundStyle(.secondary).frame(maxWidth: .infinity)
            TextField(L("表示名"), text: $name)
                .padding(13).background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemBackground)))
        } footer: {
            NextButton(disabled: name.trimmingCharacters(in: .whitespaces).isEmpty, action: next)
        }
    }
}

/// Password strength: only a rough guide, without bits.
enum PasswordStrength: Int {
    case weak, fair, strong

    static let common: Set<String> = ["password", "password1", "12345678", "123456789", "1234567890", "qwertyui", "qwerty123", "11111111", "abcdefgh", "abcd1234", "iloveyou", "sunshine", "princess", "football", "baseball", "welcome1", "passw0rd", "letmein1", "nostrnostr", "asdfghjk", "zxcvbnm1", "00000000", "87654321", "aaaaaaaa"]

    static func of(_ p: String) -> PasswordStrength {
        let chars = Array(p)
        guard chars.count >= 8, Set(chars).count > 2, !common.contains(p.lowercased()) else { return .weak }
        // 12345678, abcdefgh: each character one after the last
        let scalars: [Int] = p.unicodeScalars.map { Int($0.value) }
        let steps: [Int] = zip(scalars.dropFirst(), scalars).map { (a: Int, b: Int) -> Int in a - b }
        if steps.allSatisfy({ (d: Int) -> Bool in abs(d) == 1 }) { return .weak }
        var kinds = 0
        if p.contains(where: \.isLowercase) { kinds += 1 }
        if p.contains(where: \.isUppercase) { kinds += 1 }
        if p.contains(where: \.isNumber) { kinds += 1 }
        if p.contains(where: { !$0.isLetter && !$0.isNumber }) { kinds += 1 }
        if p.unicodeScalars.contains(where: { $0.value > 0x7f }) { kinds += 1 }
        if kinds <= 1 && chars.count < 12 { return .weak }
        let strong: Bool = (chars.count >= 12 && kinds >= 2) || (kinds >= 3 && chars.count >= 10)
        return strong ? .strong : .fair
    }

    var label: String { [L("弱すぎます"), L("ふつう"), L("強い")][rawValue] }
    var color: Color { [Color.red, Color.orange, Theme.ok][rawValue] }
}

/// Account name, password and secret emoji: create an account (`creating`) or log in with them.
private struct OnboardingSecretForm: View {
    let creating: Bool
    let displayName: String
    let icon: (Data, UTType?)?
    let done: () -> Void
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var account = ""
    @State private var password = ""
    @State private var emoji: [String] = []
    @State private var noted = false
    @State private var stage: Int?
    @State private var error: String?

    private var strength: PasswordStrength { PasswordStrength.of(password) }
    private var ready: Bool {
        !account.trimmingCharacters(in: .whitespaces).isEmpty && password.count >= 8 && emoji.count >= 4
            && (!creating || (strength != .weak && noted))
    }
    private var stages: [String] { creating ? [L("アカウントを計算しています"), L("アイコンを送っています"), L("プロフィールを送っています")] : [L("アカウントを計算しています")] }

    // small pieces: one large body is too slow for the compiler to type-check
    @ViewBuilder private var inputs: some View {
        field(TextField(L("アカウント名"), text: $account).textInputAutocapitalization(.never).autocorrectionDisabled())
        field(SecureField(L("パスワード（8 文字以上）"), text: $password).textContentType(creating ? .newPassword : .password))
        if creating && !password.isEmpty {
            HStack(spacing: 8) {
                ProgressView(value: Double(strength.rawValue + 1), total: 3).tint(strength.color)
                Text(strength.label).font(.caption.bold()).foregroundStyle(strength.color)
            }
            .accessibilityElement(children: .combine)
            .accessibilityLabel(L("パスワードの強さ: %@", strength.label))
        }
        Text("ひみつの絵文字を 4 つ以上選んでね").font(.headline).padding(.top, 6)
        Text("パスワードといっしょに、あなただけのアカウントを作ります。順番も大事。").font(.footnote).foregroundStyle(.secondary)
        SecretEmojiPicker(picks: $emoji)
    }

    @ViewBuilder private var warning: some View {
        Feature(icon: "exclamationmark.triangle.fill", title: L("忘れたら、誰にも戻せません"), text: L("運営会社がいないので、パスワードを忘れるとアカウントに入れなくなります。あとから変えることもできません。メモして大切に保管してください。"))
        Toggle(isOn: $noted) { Text("パスワードとひみつの絵文字をメモした") }.toggleStyle(OnboardingCheck())
    }

    @ViewBuilder private var progress: some View {
        if let stage {
            VStack(alignment: .leading, spacing: 6) {
                ProgressView(value: Double(stage), total: Double(stages.count))
                Text(stages[min(stage, stages.count - 1)]).font(.footnote).foregroundStyle(.secondary)
            }
        }
    }

    var body: some View {
        OnboardingPage(title: creating ? L("ログイン情報を決めよう") : L("アカウント名とパスワードで"),
                       subtitle: creating ? L("メールアドレスは要りません。この 3 つを入れると、どのスマホからでも同じアカウントに入れます。") : nil) {
            inputs
            if creating { warning }
            progress
            if let error { Text(error).font(.footnote).foregroundStyle(.red) }
        } footer: {
            ActionButton(title: creating ? L("アカウントを作る") : L("ログイン"), icon: creating ? "person.crop.circle.badge.plus" : "arrow.right.circle", disabled: !ready, busy: stage != nil) { run() }
        }
        .onAppear {
            // UI test hook: -onboardingFill <account> fills the form with throwaway values
            if let a = UserDefaults.standard.string(forKey: "onboardingFill"), account.isEmpty {
                account = a; password = "neko-Test-2026"; emoji = ["🐱", "🍣", "🌸", "🎹"]; noted = true
                if UserDefaults.standard.bool(forKey: "onboardingAuto") { run() }
            }
        }
    }

    private func field(_ f: some View) -> some View {
        f.padding(13).background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemBackground)))
    }

    private func run() {
        guard ready, stage == nil else { return }
        error = nil
        stage = 0
        let (engine, account, password, extra) = (model.engine, account, password, emoji.joined())
        let (displayName, icon, settings) = (displayName.trimmingCharacters(in: .whitespacesAndNewlines), icon, settings)
        Task {
            do {
                // Argon2id: about a second and 64 MiB, never on the main thread
                let nsec = try await Task.detached(priority: .userInitiated) { try deriveLoginNsec(accountName: account, password: password, extraSecret: extra) }.value
                try model.login(nsec)
                if creating {
                    stage = 1
                    var picture = ""
                    if let (raw, type) = icon {
                        let level = Compression(rawValue: settings.imageCompression) ?? .medium
                        let server = settings.blossomServer
                        picture = (try? await Task.detached(priority: .userInitiated) { () throws -> String in
                            guard let (data, mime) = ImageCompressor.compress(raw, type: type, level: level) else { return "" }
                            return try engine.uploadMedia(data: data, mime: mime, server: server).url
                        }.value) ?? ""
                    }
                    stage = 2
                    if !displayName.isEmpty || !picture.isEmpty {
                        let p = EditableProfile(name: "", displayName: displayName, about: "", picture: picture, banner: "", website: "", nip05: "", lud16: "", birthYear: 0, birthMonth: 0, birthDay: 0)
                        _ = try? await Task.detached { try engine.updateProfile(p: p) }.value
                    }
                }
                stage = stages.count
                done()
            } catch {
                self.error = error.message
                stage = nil
            }
        }
    }
}

private struct OnboardingCheck: ToggleStyle {
    func makeBody(configuration: Configuration) -> some View {
        Button { configuration.isOn.toggle() } label: {
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: configuration.isOn ? "checkmark.square.fill" : "square").font(.title3)
                    .foregroundStyle(configuration.isOn ? Theme.accent : .secondary)
                configuration.label.foregroundStyle(.primary).multilineTextAlignment(.leading)
            }
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(configuration.isOn ? [.isButton, .isSelected] : .isButton)
    }
}

/// Secret emoji: 4 to 8, in order, from the same categories as the emoji picker.
struct SecretEmojiPicker: View {
    @Binding var picks: [String]
    @State private var category = 0
    static let maxCount = 8
    private let icons = ["face.smiling", "hand.wave", "pawprint", "fork.knife", "car", "soccerball", "lightbulb", "number", "flag"]
    private let cols = [GridItem(.adaptive(minimum: 40), spacing: 4)]

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                ForEach(0..<Self.maxCount, id: \.self) { i in
                    let e = i < picks.count ? picks[i] : nil
                    Button { if i < picks.count { picks.remove(at: i) } } label: {
                        Text(e ?? "").font(.system(size: 24)).frame(width: 36, height: 36)
                            .background(RoundedRectangle(cornerRadius: 9).strokeBorder(i < 4 ? Theme.accent.opacity(0.6) : Color(.separator), style: StrokeStyle(lineWidth: 1, dash: e == nil ? [3] : [])))
                    }
                    .buttonStyle(.plain)
                    .disabled(e == nil)
                    .accessibilityLabel(e.map { L("%@ 番目: %@。タップで外す", i + 1, $0) } ?? L("%@ 番目: まだ", i + 1))
                }
            }
            Text(picks.count < 4 ? L("あと %@ つ", 4 - picks.count) : L("OK（もっと選ぶと、もっと強くなります）"))
                .font(.caption).foregroundStyle(picks.count < 4 ? Color.secondary : Theme.ok)
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 2) {
                    ForEach(Array(EmojiCatalog.groups.enumerated()), id: \.offset) { i, g in
                        Button { category = i } label: {
                            Image(systemName: icons[min(i, icons.count - 1)]).font(.system(size: 17))
                                .foregroundStyle(category == i ? Theme.accent : .secondary)
                                .frame(width: 38, height: 34)
                                .background(RoundedRectangle(cornerRadius: 8).fill(category == i ? Theme.accentBg : .clear))
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(L(g.0))
                    }
                }
            }
            ScrollView {
                LazyVGrid(columns: cols, spacing: 4) {
                    ForEach(EmojiCatalog.groups[category].1, id: \.0) { e in
                        Button { if picks.count < Self.maxCount { picks.append(e.0) } } label: {
                            Text(e.0).font(.system(size: 28)).frame(width: 40, height: 40)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(e.0)
                    }
                }
                .padding(4)
            }
            .frame(height: 210)
            .background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemBackground)))
        }
    }
}

private struct OnboardingLogin: View {
    let byPassword: () -> Void
    let bySigner: () -> Void
    let done: () -> Void
    let lookOnly: () -> Void
    @EnvironmentObject var model: AppModel
    @State private var nsec = ""
    @State private var npub = ""
    @State private var error: String?

    var body: some View {
        OnboardingPage(title: L("ログイン")) {
            choice("lock.fill", L("アカウント名とパスワードで"), L("のすにゃで作ったアカウント"), byPassword)
            choice("checkmark.shield.fill", L("署名アプリで"), L("Amber、nsec.app など。鍵をのすにゃに渡しません。"), bySigner)
            Text("または nsec を貼り付け").font(.headline).padding(.top, 8)
            HStack {
                SecureField("nsec1…", text: $nsec).textInputAutocapitalization(.never).autocorrectionDisabled()
                Button { login() } label: { Image(systemName: "arrow.right.circle.fill").font(.title2) }
                    .disabled(nsec.isEmpty).accessibilityLabel(L("nsec でログイン"))
            }
            .padding(13).background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemBackground)))
            Text("鍵はこの端末の中にだけ保存します。").font(.caption).foregroundStyle(.secondary)
            Text("npub で見るだけにする").font(.headline).padding(.top, 8)
            HStack {
                TextField("npub1…", text: $npub).textInputAutocapitalization(.never).autocorrectionDisabled()
                Button { readonly() } label: { Image(systemName: "eye.circle.fill").font(.title2) }
                    .disabled(npub.isEmpty).accessibilityLabel(L("npub で見るだけにする"))
            }
            .padding(13).background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemBackground)))
            if let error { Text(error).font(.footnote).foregroundStyle(.red) }
        } footer: { EmptyView() }
    }

    private func login() {
        do { try model.login(nsec); nsec = ""; done() } catch { self.error = L("鍵を読めませんでした") }
    }

    private func readonly() {
        do { try model.loginReadonly(npub); lookOnly() } catch { self.error = L("npub を読めませんでした") }
    }

    private func choice(_ icon: String, _ title: String, _ text: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 14) {
                Image(systemName: icon).font(.title2).foregroundStyle(Theme.accent).frame(width: 34)
                VStack(alignment: .leading, spacing: 3) {
                    Text(title).font(.headline).foregroundStyle(.primary)
                    Text(text).font(.subheadline).foregroundStyle(.secondary).multilineTextAlignment(.leading)
                }
                Spacer(minLength: 0)
                Image(systemName: "chevron.right").foregroundStyle(.tertiary)
            }
            .padding(16)
            .background(RoundedRectangle(cornerRadius: 14).fill(Color(.secondarySystemBackground)))
        }
        .buttonStyle(.plain)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
    }
}

private struct OnboardingChannels: View {
    let featured: FeaturedChannels
    let canJoin: Bool
    @Binding var picked: Set<String>
    let next: () -> Void

    var body: some View {
        OnboardingPage(title: L("チャンネルに入ってみよう"), subtitle: canJoin ? L("にぎわっているチャンネルです。あとから探せます。") : L("あとからチャットタブで探せます。")) {
            ForEach(featured.defaults, id: \.id) { row($0, fixed: true) }
            ForEach(featured.picks, id: \.id) { row($0, fixed: false) }
        } footer: {
            NextButton(action: next)
        }
    }

    private func row(_ ch: ChannelRow, fixed: Bool) -> some View {
        let on = fixed || picked.contains(ch.id)
        return HStack(spacing: 12) {
            RemoteImage(url: ch.picture.isEmpty ? nil : ch.picture, size: 44) {
                Theme.color(for: ch.id).opacity(0.22)
                    .overlay(Text(String(ch.name.prefix(1))).font(.headline).foregroundStyle(Theme.color(for: ch.id)))
            }
            .frame(width: 44, height: 44).clipShape(RoundedRectangle(cornerRadius: 12))
            VStack(alignment: .leading, spacing: 2) {
                Text(ch.name).font(.headline).lineLimit(1)
                if !ch.about.isEmpty { Text(ch.about).font(.caption).foregroundStyle(.secondary).lineLimit(2) }
            }
            Spacer(minLength: 0)
            if canJoin {
                Button {
                    if picked.contains(ch.id) { picked.remove(ch.id) } else { picked.insert(ch.id) }
                } label: {
                    Image(systemName: on ? "checkmark.circle.fill" : "plus.circle").font(.title2)
                        .foregroundStyle(on ? Theme.accent : .secondary)
                }
                .buttonStyle(.plain)
                .disabled(fixed)
                .accessibilityLabel(on ? L("参加中") : L("参加"))
                .accessibilityValue(ch.name)
            }
        }
        .padding(12)
        .background(RoundedRectangle(cornerRadius: 12).fill(Color(.secondarySystemBackground)))
        .overlay(RoundedRectangle(cornerRadius: 12).stroke(fixed ? Theme.accent : .clear))
    }
}

private struct OnboardingNotify: View {
    let next: () -> Void
    var body: some View {
        OnboardingPage(title: L("通知を受け取る？"), subtitle: L("返信やリアクション、参加したチャンネルの新着をお知らせします。")) {
            Image(systemName: "bell.badge.fill").font(.system(size: 72)).foregroundStyle(Theme.accent)
                .frame(maxWidth: .infinity).padding(.vertical, 30).accessibilityHidden(true)
        } footer: {
            ActionButton(title: L("通知をオンにする"), icon: "bell.fill") { PushNotifications.shared.setEnabled(true); next() }
            Button { PushNotifications.shared.setEnabled(false); next() } label: { Text("あとで").frame(maxWidth: .infinity).padding(.vertical, 6) }
        }
    }
}

private struct OnboardingRules: View {
    /// the terms changed since they were agreed
    let updated: Bool
    let agree: () -> Void
    var body: some View {
        OnboardingPage(title: updated ? L("利用規約が新しくなりました") : L("さいごに、約束"), subtitle: L("みんなが気持ちよく使えるように。")) {
            VStack(alignment: .leading, spacing: 10) {
                promise(L("嫌がらせ、脅し、差別をしない"))
                promise(L("スパムや詐欺、なりすましをしない"))
                promise(L("児童を性的に扱うものや、違法なものを投稿しない"))
            }
            .padding(14).frame(maxWidth: .infinity, alignment: .leading)
            .background(RoundedRectangle(cornerRadius: 14).fill(Color(.secondarySystemBackground)))
            Feature(icon: "eye.slash.fill", title: L("見たくないものは"), text: L("「⋯」から、ミュート（ブロック）と通報ができます。ミュートした人の投稿も通知も出なくなります。"))
            Feature(icon: "globe", title: L("投稿は公開されます"), text: L("消しても、リレーによっては残ることがあります。"))
            NavigationLink { TermsView() } label: {
                Label(L("利用規約とプライバシー（全文）"), systemImage: "doc.text")
            }
            .padding(.top, 4)
        } footer: {
            ActionButton(title: L("同意してはじめる"), icon: "checkmark.circle", action: agree)
        }
    }

    private func promise(_ text: String) -> some View {
        Label { Text(text) } icon: { Image(systemName: "checkmark.circle.fill").foregroundStyle(Theme.ok) }
    }
}

/// Without an account, tapping something that writes (composer, reactions) opens "how to start".
struct AskToStartWhenSignedOut: ViewModifier {
    @EnvironmentObject var model: AppModel
    func body(content: Content) -> some View {
        content.overlay {
            if model.npub == nil {
                Color.clear.contentShape(Rectangle())
                    .onTapGesture { model.askToStart = true }
                    .accessibilityElement()
                    .accessibilityLabel(L("はじめる"))
                    .accessibilityAddTraits(.isButton)
            }
        }
    }
}

extension View {
    func asksToStartWhenSignedOut() -> some View { modifier(AskToStartWhenSignedOut()) }
}
