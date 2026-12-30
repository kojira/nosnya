import SwiftUI
import UserNotifications

/// Absent on unconfigured builds: no permission prompt, token request or network traffic.
@MainActor
final class PushNotifications: ObservableObject {
    static let shared = PushNotifications()
    static let service: String? = {
        guard let key = Bundle.main.object(forInfoDictionaryKey: "NosnyaPushPubkey") as? String,
              key.utf8.count == 64, key.allSatisfy(\.isHexDigit) else { return nil }
        return key
    }()
    private static let key = "pushInstallationKey"
    private static let sequence = "pushInstallationSequence"
    private var expectedNonce: String?
    private var answer: String?
    @Published private(set) var confirmed = false

    func challenge(nonce: String, code: String) {
        guard nonce == expectedNonce, code.count == 64, code.allSatisfy(\.isHexDigit) else { return }
        answer = code
    }

    private let prefs = UserDefaults.standard
    // User intent is independent of login, token availability and iOS permission.
    @Published private(set) var enabled = UserDefaults.standard.object(forKey: "pushEnabled") as? Bool ?? true
    @Published private(set) var denied = false
    @Published private(set) var badgeDisabled = false
    @Published private(set) var account = UserDefaults.standard.string(forKey: "pushAccount")
    @Published private(set) var channels = Set(UserDefaults.standard.stringArray(forKey: "pushChannels") ?? [])
    @Published private(set) var images = UserDefaults.standard.object(forKey: "pushImages") as? Bool ?? true
    func setImages(_ enabled: Bool) {
        images = enabled
        prefs.set(enabled, forKey: "pushImages")
        sync()
    }
    @Published private(set) var keywords = UserDefaults.standard.dictionary(forKey: "pushKeywords") as? [String: Bool] ?? [:]
    private var matchedIDs: [String] = []
    private var inboxAttempt = 0
    @Published private(set) var authors = UserDefaults.standard.dictionary(forKey: "pushAuthors") as? [String: Int] ?? [:]
    @Published private(set) var failed = false
    @Published private(set) var busy = false
    @Published var pending: NoteRoute?
    private var token: String?
    private var revision: String? {
        get { prefs.string(forKey: "pushRevision") }
        set { prefs.set(newValue, forKey: "pushRevision") }
    }
    // Stable across token/registration refresh, never across account changes or opt-out.
    private var session: String? {
        get { prefs.string(forKey: "pushSession") }
        set { prefs.set(newValue, forKey: "pushSession") }
    }
    private var sendingRead = false
    private var viewingNotifications = false

    func notificationsVisible(_ visible: Bool) {
        viewingNotifications = visible
        if visible { refreshInbox(); markRead() }
    }

    private func markRead() {
        guard enabled, Self.service != nil, account != nil, account == signedInOwner else { return }
        UNUserNotificationCenter.current().setBadgeCount(0, withCompletionHandler: nil)
        guard session != nil else { return }
        prefs.set(Int64(Date().timeIntervalSince1970 * 1000), forKey: "pushReadThrough")
        flushRead()
    }

    // Uses the installation signature only. Keep the original cutoff on offline retries.
    private func flushRead() {
        guard !sendingRead, confirmed, let session, let service = Self.service,
              let engine = AppModel.shared?.engine, let secret = Keychain.load(account: Self.key),
              let through = prefs.object(forKey: "pushReadThrough") as? Int64 else { return }
        let request: [String: Any] = ["nonce": random(), "seq": through,
                                      "read": ["session": session, "through_ms": through] as [String: Any]]
        guard let data = try? JSONSerialization.data(withJSONObject: request) else { return }
        let body = String(decoding: data, as: UTF8.self)
        sendingRead = true
        Task {
            let result = await Task.detached {
                try? engine.pushSync(service: service, secret: secret, body: body, challenge: nil, account: nil)
            }.value
            sendingRead = false
            if self.session != session || prefs.object(forKey: "pushReadThrough") as? Int64 != through {
                flushRead()
            } else if result?.hasPrefix("ok:") == true {
                prefs.removeObject(forKey: "pushReadThrough")
            }
        }
    }

    func foregroundPresentation(proof: String) -> UNNotificationPresentationOptions {
        guard enabled, account != nil, account == signedInOwner, proof == session else { return [] }
        refreshInbox()
        if viewingNotifications { markRead(); return [] }
        // Apply the server's absolute aps.badge without presenting a banner or sound.
        return [.badge]
    }

    private var syncing = false
    private var generation = 0
    private let registration = PushRegistration(prefs: .standard)
    private var sentMutedRevision: String?
    /// The settings the account did not sign. In memory only: the next launch asks once more.
    private var declined: String?
    private var waitingForMutes = false
    private var installation: String?

    private func installationSecret() -> String? {
        if installation == nil { installation = Keychain.load(account: Self.key) }
        return installation
    }
    private var requestingToken = false

    private func random() -> String {
        (0..<32).map { _ in String(format: "%02x", UInt8.random(in: 0...255)) }.joined()
    }

    private var checkingPermission = false
    private var refreshPending = false
    private var authorized = false

    func setEnabled(_ value: Bool) {
        enabled = value
        prefs.set(value, forKey: "pushEnabled")
        refresh()
    }

    private func clearRegistration() {
        requestingToken = false
        authorized = false
        matchedIDs = []
        updateNotificationFeed()
        badgeDisabled = false
        generation &+= 1
        session = nil
        prefs.removeObject(forKey: "pushReadThrough")
        UNUserNotificationCenter.current().setBadgeCount(0, withCompletionHandler: nil)
        pending = nil
        token = nil
        confirmed = false
        revision = nil
        registration.forget()
        declined = nil
        waitingForMutes = false
        failed = false
        if prefs.bool(forKey: "pushRegistered") {
            UIApplication.shared.unregisterForRemoteNotifications()
            sync()
        } else {
            busy = false
        }
    }

    func setChannel(_ id: String, enabled: Bool) {
        guard self.enabled, authorized, token != nil else { return }
        if enabled { channels.insert(id) } else { channels.remove(id) }
        prefs.set(Array(channels), forKey: "pushChannels")
        sync()
    }

    func setAuthor(_ pubkey: String, flags: Int?) {
        guard enabled, authorized, account == signedInOwner, account != nil, token != nil, pubkey != account,
              authors[pubkey] != nil || authors.count < 128 else { return }
        var starts = authorStarts
        if flags == nil { starts[pubkey] = nil }
        else if authors[pubkey] == nil { starts[pubkey] = Int(Date().timeIntervalSince1970) }
        prefs.set(starts, forKey: "pushAuthorStarts")
        authors[pubkey] = flags
        prefs.set(authors, forKey: "pushAuthors")
        updateNotificationFeed()
        sync()
    }

    func setKeywords(_ next: [String: Bool]) {
        guard enabled, authorized, account == signedInOwner, account != nil, next.count <= 3 else { return }
        keywords = next
        prefs.set(next, forKey: "pushKeywords")
        matchedIDs = []
        updateNotificationFeed()
        sync()
    }

    // Request only matching IDs over the encrypted installation channel. Never
    // subscribe to the global firehose or disclose a search term to a relay.
    private func refreshInbox() {
        guard confirmed, !keywords.isEmpty, let revision, let session, let account,
              account == signedInOwner, let service = Self.service, let engine = AppModel.shared?.engine,
              let secret = Keychain.load(account: Self.key) else { return }
        let request: [String: Any] = ["nonce": random(), "seq": 1,
            "inbox": ["session": session, "owner": account, "revision": revision]]
        guard let data = try? JSONSerialization.data(withJSONObject: request) else { return }
        let body = String(decoding: data, as: UTF8.self)
        inboxAttempt &+= 1
        let attempt = inboxAttempt
        Task {
            let response = await Task.detached {
                try? engine.pushSync(service: service, secret: secret, body: body, challenge: nil, account: nil)
            }.value
            guard let parts = response?.split(separator: ":", omittingEmptySubsequences: false),
                  parts.count == 3, parts[0] == "inbox", attempt == inboxAttempt, confirmed,
                  self.session == session, self.revision == revision, account == signedInOwner else { return }
            matchedIDs = parts[1].split(separator: ",").map(String.init)
            updateNotificationFeed()
        }
    }

    private var authorStarts: [String: Int] {
        prefs.dictionary(forKey: "pushAuthorStarts") as? [String: Int] ?? [:]
    }

    private func updateNotificationFeed() {
        guard let model = AppModel.shared else { return }
        guard enabled, authorized, let account, account == signedInOwner, let npub = model.npub else {
            model.engine.setNotificationAuthors(owner: "", authors: [:], starts: [:], matches: [])
            return
        }
        // Migrate existing watches once. Reading the tab must not discard history.
        var starts = authorStarts
        let seen = prefs.integer(forKey: "notifSeenAt:" + npub)
        for key in authors.keys where starts[key] == nil {
            starts[key] = seen > 0 ? seen + 1 : Int(Date().timeIntervalSince1970)
        }
        prefs.set(starts, forKey: "pushAuthorStarts")
        model.engine.setNotificationAuthors(owner: account, authors: authors.mapValues { UInt8(clamping: $0) },
                                            starts: starts.mapValues { UInt64(clamping: $0) }, matches: matchedIDs)
    }

    private var signedInOwner: String? {
        guard let engine = AppModel.shared?.engine, ["local", "remote"].contains(engine.signerKind()) else { return nil }
        return engine.myPubkey()
    }

    /// The user asks again after a failure, also when the account did not sign.
    func retry() {
        declined = nil
        refresh()
    }

    func refresh() {
        guard Self.service != nil, AppModel.shared != nil else { return }
        let owner = signedInOwner
        let changed = account != owner
        if changed {
            account = owner
            prefs.set(owner, forKey: "pushAccount")
            keywords = [:]
            matchedIDs = []
            prefs.removeObject(forKey: "pushKeywords")
            authors = [:]
            prefs.removeObject(forKey: "pushAuthors")
            prefs.removeObject(forKey: "pushAuthorStarts")
            channels = []
            prefs.removeObject(forKey: "pushChannels")
        }
        // Changing owner revokes the previous installation before we ask for a new token.
        if changed || !enabled || owner == nil {
            denied = false
            if changed || !syncing || authorized { clearRegistration() }
        }
        guard let owner, enabled else { return }
        guard !checkingPermission, !syncing else { refreshPending = true; return }
        checkingPermission = true
        busy = true
        let attempt = generation
        Task {
            defer {
                checkingPermission = false
                resumeRefreshIfNeeded()
            }
            let center = UNUserNotificationCenter.current()
            var settings = await center.notificationSettings()
            guard attempt == generation, owner == signedInOwner, enabled else { return }
            // 0.25 requested alerts and sounds only. An authorized installation may
            // never have requested badges. iOS preserves explicit system opt-outs.
            let requested = "pushBadgeAuthorizationRequested"
            let upgrade = settings.authorizationStatus == .authorized && !prefs.bool(forKey: requested)
            if settings.authorizationStatus == .notDetermined || upgrade {
                do {
                    _ = try await center.requestAuthorization(options: [.alert, .sound, .badge])
                    prefs.set(true, forKey: requested)
                } catch {
                    if !upgrade {
                        if attempt == generation { busy = false; failed = true }
                        return
                    }
                    // A failed upgrade must not disable already authorized notifications.
                }
                settings = await center.notificationSettings()
            }
            guard attempt == generation, owner == signedInOwner, enabled else { return }
            let status = settings.authorizationStatus
            let allowed = status == .authorized || status == .provisional || status == .ephemeral
            badgeDisabled = allowed && settings.badgeSetting == .disabled
            denied = !allowed
            guard allowed else { clearRegistration(); return }
            authorized = true
            updateNotificationFeed()
            if !requestingToken {
                requestingToken = true
                UIApplication.shared.registerForRemoteNotifications()
            }
        }
    }

    private func resumeRefreshIfNeeded() {
        guard refreshPending, !checkingPermission, !syncing else { return }
        refreshPending = false
        refresh()
    }

    /// Core adds the mutes and the link setting to the settings; resend when they change.
    func mutesMaybeChanged() {
        guard confirmed || waitingForMutes, !syncing, let engine = AppModel.shared?.engine,
              let secret = installationSecret() else { return }
        let mutes = engine.pushMuteState(secret: secret)
        guard !mutes.reading, waitingForMutes || mutes.revision != sentMutedRevision else { return }
        sync()
    }

    func registered(_ data: Data) {
        guard enabled, authorized, account != nil, account == signedInOwner else { return }
        requestingToken = false
        token = data.map { String(format: "%02x", $0) }.joined()
        sync()
    }

    func registrationFailed() {
        guard requestingToken else { return }
        requestingToken = false
        busy = false
        failed = true
    }

    /// Serialize edits and logout, including changes during remote signing or relay delivery.
    private func sync() {
        generation &+= 1
        confirmed = false
        guard !syncing else { return }
        syncing = true
        busy = true
        failed = false
        Task {
            defer {
                syncing = false
                busy = false
                resumeRefreshIfNeeded()
                mutesMaybeChanged() // those that changed meanwhile
            }
            while true {
                let attempt = generation
                do { try await submit(attempt) } catch { if attempt == generation { failed = true } }
                if attempt == generation { return }
            }
        }
    }

    private func submit(_ attempt: Int) async throws {
        guard let service = Self.service, let engine = AppModel.shared?.engine else { return }
        waitingForMutes = false
        let owner = enabled && authorized ? account : nil
        if owner != nil, installationSecret() == nil, !prefs.bool(forKey: "pushRegistered") {
            Keychain.save(random(), account: Self.key)
        }
        var fingerprint: String?
        var settings: [String: Any]?
        if let owner {
            guard let token, owner == engine.myPubkey() else { throw URLError(.userAuthenticationRequired) }
            let language = AppLanguage.current.resolved(preferences: Locale.preferredLanguages).rawValue
            let watches = authors.keys.sorted().map { "\($0):\(authors[$0] ?? 0)" }
            let rules = keywords.keys.sorted().map { "keyword:\($0):\(keywords[$0] == true)" }
            guard let secret = installationSecret() else { throw URLError(.userAuthenticationRequired) }
            let mutes = engine.pushMuteState(secret: secret)
            let handle = session ?? random()
            session = handle
            let state = PushRegistration.fingerprint([service, owner, token, handle, language, String(images), mutes.revision]
                + channels.sorted() + watches + rules)
            switch registration.step(state, readingMutes: mutes.reading, declined: declined) {
            case .keep where revision != nil:
                sentMutedRevision = mutes.revision
                confirmed = true
                refreshInbox()
                flushRead()
                return
            case .wait:
                waitingForMutes = true // mutesMaybeChanged goes on
                return
            case .declined:
                failed = true
                return
            case .keep, .send:
                sentMutedRevision = mutes.revision
            }
            fingerprint = state
            settings = ["images": images, "keywords": keywords, "authors": authors, "session": handle, "token": token, "channels": channels.sorted(), "language": language]
        } else if !prefs.bool(forKey: "pushRegistered") { return }
        guard let secret = installationSecret() else { throw URLError(.userAuthenticationRequired) }
        // Reserve the sequence before any network I/O. Gaps are harmless even on crash.
        let previous = Int64(Keychain.load(account: Self.sequence) ?? "0") ?? -1
        guard previous >= 0, previous < Int64.max else { throw URLError(.cannotCreateFile) }
        let seq = max(previous + 1, Int64(Date().timeIntervalSince1970 * 1000))
        guard Keychain.storePushSequence(seq, account: Self.sequence) else { throw URLError(.cannotCreateFile) }
        let nonce = random()
        var change: [String: Any] = ["seq": seq, "nonce": nonce]
        if let settings { change["settings"] = settings }
        let body = String(decoding: try JSONSerialization.data(withJSONObject: change), as: UTF8.self)
        expectedNonce = nonce
        answer = nil
        defer { expectedNonce = nil; answer = nil }
        registration.forget()
        prefs.set(true, forKey: "pushRegistered") // Even a lost ACK must be revocable.
        for retry in 0..<3 {
            guard attempt == generation else { return }
            let code = answer
            let response: String
            do {
                response = try await Task.detached {
                    try engine.pushSync(service: service, secret: secret, body: body, challenge: code, account: owner)
                }.value
            } catch {
                if retry == 2 { throw error }
                try await Task.sleep(for: .seconds(2))
                continue
            }
            guard attempt == generation else { return }
            if response == "unsigned" {
                declined = fingerprint
                throw URLError(.userAuthenticationRequired)
            }
            if response.hasPrefix("ok:") {
                revision = owner == nil ? nil : String(response.dropFirst(3))
                if let fingerprint { registration.accept(fingerprint) }
                declined = nil
                prefs.set(owner != nil, forKey: "pushRegistered")
                confirmed = owner != nil
                refreshInbox()
                flushRead()
                return
            }
            // The APNs callback may have arrived before the encrypted pending ACK.
            for _ in 0..<100 {
                if answer != nil || attempt != generation { break }
                try await Task.sleep(for: .milliseconds(200))
            }
            guard answer != nil else { throw URLError(.timedOut) }
        }
        throw URLError(.timedOut)
    }

    func open(event: String?, channel: String?, proof: String?) {
        guard Self.service != nil, enabled, let account, account == AppModel.shared?.engine.myPubkey(),
              let proof, proof == revision || proof == session,
              let id = event, id.count == 64, id.allSatisfy(\.isHexDigit) else { return }
        var destination = QuoteDestination.timeline
        if let channel, channel.count == 64, channel.allSatisfy(\.isHexDigit) {
            destination = .channel(channel)
        }
        pending = NoteRoute(id: id, destination: destination)
    }
}

private extension Keychain {
    static func storePushSequence(_ value: Int64, account: String) -> Bool {
        let query: [String: Any] = [kSecClass as String: kSecClassGenericPassword,
                                   kSecAttrService as String: "io.kojira.nosnya", kSecAttrAccount as String: account]
        let attributes = [kSecValueData as String: Data(String(value).utf8)]
        let status = SecItemUpdate(query as CFDictionary, attributes as CFDictionary)
        if status == errSecItemNotFound { save(String(value), account: account) }
        else if status != errSecSuccess { return false }
        return load(account: account) == String(value)
    }
}

final class PushAppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        UNUserNotificationCenter.current().delegate = self
        return true
    }
    func application(_ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken deviceToken: Data) {
        PushNotifications.shared.registered(deviceToken)
    }
    func application(_ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: Error) {
        PushNotifications.shared.registrationFailed()
    }
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification,
                                             withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void) {
        let info = notification.request.content.userInfo
        if let nonce = info["pushNonce"] as? String, let code = info["challenge"] as? String {
            DispatchQueue.main.async { PushNotifications.shared.challenge(nonce: nonce, code: code) }
        }
        if notification.request.content.badge != nil, let proof = info["revision"] as? String {
            DispatchQueue.main.async {
                completionHandler(PushNotifications.shared.foregroundPresentation(proof: proof))
            }
            return
        }
        completionHandler([])
    }
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
                                             withCompletionHandler completionHandler: @escaping () -> Void) {
        // The UIKit snapshot taken after a background tap must also finish on main.
        let info = response.notification.request.content.userInfo
        let nonce = info["pushNonce"] as? String
        let code = info["challenge"] as? String
        let event = info["event"] as? String
        let channel = info["channel"] as? String
        let proof = info["revision"] as? String
        DispatchQueue.main.async {
            if let nonce, let code { PushNotifications.shared.challenge(nonce: nonce, code: code) }
            PushNotifications.shared.open(event: event, channel: channel, proof: proof)
            completionHandler()
        }
    }
}

struct PushSettings: View {
    @EnvironmentObject var model: AppModel
    @ObservedObject private var push = PushNotifications.shared
    var body: some View {
        Form {
            Section {
                Toggle("プッシュ通知", isOn: Binding(get: { push.enabled }, set: push.setEnabled))
                if push.enabled && push.account == nil {
                    Text("通知には投稿できるアカウントでログインしてください。")
                } else if push.enabled && push.denied {
                    Text("iOSの設定で通知を許可してください。")
                } else if push.enabled && push.badgeDisabled {
                    Text("iOSの通知設定で「バッジ」がオフです。")
                    Button("iOSの通知設定を開く") {
                        if let url = URL(string: UIApplication.openNotificationSettingsURLString) {
                            UIApplication.shared.open(url)
                        }
                    }
                }
                if push.busy { ProgressView() }
                if push.enabled && !push.denied && push.account != nil && !push.confirmed && !push.failed { Text("通知の登録を確認中です。") }
                if push.failed {
                    Text("通知設定を同期できません。")
                    Button("通知設定を再試行") { push.retry() }
                }
            } footer: {
                VStack(alignment: .leading, spacing: 6) {
                    Text("返信・メンション・リアクション・リポストの通知は初期設定でオンです。チャンネルの新着は個別にオンにできます。")
                    Text("通知の対象は x.kojira.io・n.kojira.io・r.kojira.io（国内IP限定）のいずれかに届いた投稿だけです。通常の読み書き設定は変わりません。")
                    Text("通知サーバーに公開鍵・端末の通知先・選んだチャンネルと投稿者・ミュートを登録します。公開投稿の冒頭やリアクションをApple経由で通知します。通知サーバーに本文は保存しません。")
                }
            }
            if push.enabled && push.account != nil && !push.denied {
                AuthorPushList()
                KeywordPushList()
            }
            if push.enabled && push.confirmed {
                Section {
                    Toggle("通知の画像を自動取得", isOn: Binding(get: { push.images }, set: push.setImages))
                        .disabled(push.busy)
                } footer: {
                    Text("投稿者のアイコンと最初の画像を取得します。画像の配信元に端末のIPアドレスが伝わります。")
                }
                Section("新着を通知するチャンネル") {
                    ForEach(model.engine.joinedChannels(), id: \.id) { ch in
                        Toggle(isOn: Binding(get: { push.channels.contains(ch.id) }, set: { push.setChannel(ch.id, enabled: $0) })) {
                            Text(verbatim: ch.name)
                        }.disabled(push.busy)
                    }
                }
            }
        }.navigationTitle("プッシュ通知").navigationBarTitleDisplayMode(.inline)
    }
}

struct AuthorPushBell: View {
    let pubkey: String
    @ObservedObject private var push = PushNotifications.shared
    @State private var showSettings = false
    @State private var showOptions = false
    private var watching: Bool { push.authors[pubkey] != nil }

    var body: some View {
        Button {
            if push.confirmed && !push.busy && (watching || push.authors.count < 128) {
                showOptions = true
            } else {
                showSettings = true
            }
        } label: {
            Image(systemName: watching ? "bell.fill" : "bell")
                .foregroundStyle(watching ? Theme.accent : Color.primary)
                .frame(width: 36, height: 36)
                .background(Circle().fill(Color(.tertiarySystemFill)))
        }
        .accessibilityLabel("アカウント通知")
        .accessibilityValue(watching ? Text("オン") : Text("オフ"))
        .sheet(isPresented: $showSettings) { NavigationStack { PushSettings() } }
        .sheet(isPresented: $showOptions) {
            AccountNotificationSheet(flags: Binding(
                get: { push.authors[pubkey] },
                set: { push.setAuthor(pubkey, flags: $0) }
            ))
        }
    }
}

private struct AuthorPushList: View {
    @EnvironmentObject private var model: AppModel
    @ObservedObject private var push = PushNotifications.shared
    @State private var npub = ""
    @State private var invalid = false

    private func add() {
        let input = npub.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard input.hasPrefix("npub1"), input.count == 63 else { invalid = true; return }
        let profile = model.engine.profile(pubkey: input)
        guard profile.npub == input, !profile.isMe else { invalid = true; return }
        if push.authors[profile.pubkey] == nil { push.setAuthor(profile.pubkey, flags: 0) }
        invalid = false
        npub = ""
    }

    var body: some View {
        Section {
            HStack {
                TextField("npub", text: $npub).textInputAutocapitalization(.never).autocorrectionDisabled()
                Button("追加", action: add).disabled(npub.isEmpty || push.authors.count >= 128)
            }
            if invalid { Text("自分以外の有効なnpubを入力してください。").foregroundStyle(.red) }
            ForEach(push.authors.keys.sorted(), id: \.self) { key in
                let profile = model.engine.profile(pubkey: key)
                DisclosureGroup {
                    Text(verbatim: profile.npub).font(.caption).textSelection(.enabled)
                    AuthorOptions(pubkey: key)
                } label: { Text(verbatim: profile.name) }
            }
        } header: { Text("新着を通知する人") } footer: {
            Text("フォローせずに通常投稿と引用の通知を受け取れます（最大128人）。登録は非公開ですが、通知タブの取得先（x.kojira.io、n.kojira.io、r.kojira.io）には検索対象の公開鍵が見えます。")
        }
        .disabled(push.busy || !push.confirmed)
    }

}

private struct AuthorOptions: View {
    let pubkey: String
    @ObservedObject private var push = PushNotifications.shared

    var body: some View {
        Toggle("返信も通知", isOn: option(pubkey, 1))
        Toggle("公開チャットも通知", isOn: option(pubkey, 2))
        Button("この人の投稿通知を解除", role: .destructive) { push.setAuthor(pubkey, flags: nil) }
    }

    private func option(_ key: String, _ bit: Int) -> Binding<Bool> {
        Binding(get: { (push.authors[key] ?? 0) & bit != 0 }, set: { on in
            guard let old = push.authors[key] else { return }
            push.setAuthor(key, flags: on ? old | bit : old & ~bit)
        })
    }
}

private struct KeywordPushList: View {
    @ObservedObject private var push = PushNotifications.shared
    @State private var selected: String?
    @State private var draft = ""
    @State private var limited = false
    private var term: String { draft.trimmingCharacters(in: .whitespacesAndNewlines) }
    private var valid: Bool {
        !term.isEmpty && term.utf8.count <= 192 && term.rangeOfCharacter(from: .controlCharacters) == nil &&
        !push.keywords.keys.contains { $0 != selected && $0.caseInsensitiveCompare(term) == .orderedSame }
    }
    private func reset() { selected = nil; draft = ""; limited = false }
    private func deleteKeyword(_ word: String) {
        push.setKeywords(push.keywords.filter { $0.key != word })
        reset()
    }

    var body: some View {
        Section {
            ForEach(push.keywords.keys.sorted(), id: \.self) { word in
                Button {
                    selected = word; draft = word; limited = push.keywords[word] == true
                } label: {
                    HStack {
                        Text(verbatim: word)
                        Spacer()
                        Text(push.keywords[word] == true ? "フォロー中の人のみ" : "全員" as LocalizedStringKey)
                            .foregroundStyle(.secondary)
                    }
                }
                .swipeActions {
                    Button(role: .destructive) {
                        deleteKeyword(word)
                    } label: { Label("削除", systemImage: "trash") }
                }
            }
            if selected != nil || push.keywords.count < 3 {
                TextField("通知キーワード", text: $draft).autocorrectionDisabled().textInputAutocapitalization(.never)
                Picker("投稿者の範囲", selection: $limited) {
                    Text("全員").tag(false)
                    Text("フォロー中の人のみ").tag(true)
                }
                Button(selected == nil ? "追加" : "保存" as LocalizedStringKey) {
                    var rules = push.keywords
                    if let selected { rules[selected] = nil }
                    rules[term] = limited
                    push.setKeywords(rules)
                    reset()
                }.disabled(!valid)
                if let selected {
                    Button(role: .destructive) {
                        deleteKeyword(selected)
                    } label: { Label("「\(selected)」を削除", systemImage: "trash") }
                    Button("キャンセル", action: reset)
                }
            }
        } header: {
            Text("キーワード通知（アカウントごとに3つまで）")
        } footer: {
            Text("公開投稿とチャットの本文に部分一致（英字の大小区別なし）。タップで編集・削除できます。左スワイプでも削除できます。変更するとキーワード通知履歴がリセットされます。通知サービスは登録語を復号して照合し、該当する投稿のIDと時刻を端末ごとに直近100件・最長7日保持します。")
        }.disabled(!push.confirmed || push.busy)
    }
}
