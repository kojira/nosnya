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
    @Published private(set) var account = UserDefaults.standard.string(forKey: "pushAccount")
    @Published private(set) var channels = Set(UserDefaults.standard.stringArray(forKey: "pushChannels") ?? [])
    @Published private(set) var failed = false
    @Published private(set) var busy = false
    @Published var pending: NoteRoute?
    private var token: String?
    private var revision: String? {
        get { prefs.string(forKey: "pushRevision") }
        set { prefs.set(newValue, forKey: "pushRevision") }
    }
    private var syncing = false
    private var generation = 0
    private var lastRegistration: String?
    private var requestingToken = false

    private func random() -> String {
        (0..<32).map { _ in String(format: "%02x", UInt8.random(in: 0...255)) }.joined()
    }

    func setAccount(_ value: String?) {
        if account != value {
            requestingToken = false
            generation &+= 1
            channels = []
            prefs.removeObject(forKey: "pushChannels")
            pending = nil
            token = nil
            confirmed = false
            revision = nil
            lastRegistration = nil
        }
        account = value
        prefs.set(value, forKey: "pushAccount")
        refresh()
    }

    func setChannel(_ id: String, enabled: Bool) {
        if enabled { channels.insert(id) } else { channels.remove(id) }
        prefs.set(Array(channels), forKey: "pushChannels")
        sync()
    }

    func refresh() {
        guard Self.service != nil, let model = AppModel.shared else { return }
        if let account {
            guard account == model.engine.myPubkey(), ["local", "remote"].contains(model.engine.signerKind()) else {
                setAccount(nil)
                return
            }
            guard !requestingToken, !syncing else { return }
            requestingToken = true
            busy = true
            Task {
                let allowed = (try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])) == true
                guard self.account == account else { return }
                guard allowed else { setAccount(nil); failed = true; return }
                UIApplication.shared.registerForRemoteNotifications()
            }
        } else if prefs.bool(forKey: "pushRegistered") {
            UIApplication.shared.unregisterForRemoteNotifications()
            sync()
        } else {
            busy = false
        }
    }

    func registered(_ data: Data) {
        requestingToken = false
        guard account != nil else { return }
        token = data.map { String(format: "%02x", $0) }.joined()
        sync()
    }

    func registrationFailed() { requestingToken = false; busy = false; failed = true }

    /// Serialize edits and logout, including changes during remote signing or relay delivery.
    private func sync() {
        generation &+= 1
        confirmed = false
        guard !syncing else { return }
        syncing = true
        busy = true
        failed = false
        Task {
            defer { syncing = false; busy = false }
            while true {
                let attempt = generation
                do { try await submit(attempt) } catch { if attempt == generation { failed = true } }
                if attempt == generation { return }
            }
        }
    }

    private func submit(_ attempt: Int) async throws {
        guard let service = Self.service, let engine = AppModel.shared?.engine else { return }
        let owner = account
        var fingerprint: String?
        var settings: [String: Any]?
        if let owner {
            guard let token, owner == engine.myPubkey() else { throw URLError(.userAuthenticationRequired) }
            let language = AppLanguage.current.resolved(preferences: Locale.preferredLanguages).rawValue
            let state = ([owner, token, language] + channels.sorted()).joined(separator: "\n")
            if lastRegistration == state { confirmed = true; return }
            fingerprint = state
            settings = ["token": token, "channels": channels.sorted(), "language": language]
        } else if !prefs.bool(forKey: "pushRegistered") { return }
        if Keychain.load(account: Self.key) == nil, !prefs.bool(forKey: "pushRegistered"), owner != nil {
            Keychain.save(random(), account: Self.key)
        }
        guard let secret = Keychain.load(account: Self.key) else { throw URLError(.userAuthenticationRequired) }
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
        lastRegistration = nil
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
            if response.hasPrefix("ok:") {
                revision = owner == nil ? nil : String(response.dropFirst(3))
                lastRegistration = fingerprint
                prefs.set(owner != nil, forKey: "pushRegistered")
                confirmed = owner != nil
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
        guard Self.service != nil, let account, account == AppModel.shared?.engine.myPubkey(),
              let proof, proof == revision,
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
                Toggle("返信とメンション", isOn: Binding(get: { push.account != nil }, set: { push.setAccount($0 ? model.engine.myPubkey() : nil) }))
                    .disabled(push.account == nil && !["local", "remote"].contains(model.engine.signerKind()))
                if push.busy { ProgressView() }
                if push.account != nil && !push.confirmed { Text("通知の登録を確認中です。") }
                if push.failed {
                    Text("通知設定を同期できません。")
                    Button("通知設定を再試行") { push.refresh() }
                }
            } footer: {
                VStack(alignment: .leading, spacing: 6) {
                    Text("通知の対象は x.kojira.io・n.kojira.io・r.kojira.io（国内IP限定）のいずれかに届いた投稿だけです。通常の読み書き設定は変わりません。")
                    Text("通知サーバーに公開鍵・端末の通知先・選んだチャンネルを登録します。本文やミュートリストは送信しません。ミュート中の相手の通知も届く場合があります。")
                }
            }
            if push.account != nil {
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
