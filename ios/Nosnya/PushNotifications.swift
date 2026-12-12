import SwiftUI
import UserNotifications

/// Absent on unconfigured builds: no permission prompt, token request or network traffic.
@MainActor
final class PushNotifications: ObservableObject {
    static let shared = PushNotifications()
    static let endpoint: URL? = {
        guard let raw = Bundle.main.object(forInfoDictionaryKey: "NosnyaPushURL") as? String,
              let url = URL(string: raw), url.scheme == "https", url.host != nil, url.user == nil, url.password == nil,
              url.path == "/register", url.query == nil, url.fragment == nil else { return nil }
        return url
    }()
    private static let key = "pushRevocationSecret"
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
        guard Self.endpoint != nil, let model = AppModel.shared else { return }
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

    /// Serialize edits and logout, including changes during remote signing or HTTP.
    private func sync() {
        generation &+= 1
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
        guard let endpoint = Self.endpoint, let engine = AppModel.shared?.engine else { return }
        var secret = Keychain.load(account: Self.key)
        if secret == nil, !prefs.bool(forKey: "pushRegistered"), account != nil {
            Keychain.save(random(), account: Self.key)
            secret = Keychain.load(account: Self.key)
        }
        guard let secret else { throw URLError(.userAuthenticationRequired) }
        var request = URLRequest(url: endpoint, timeoutInterval: 15)
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        var newRevision: String?
        var fingerprint: String?
        if let account {
            guard let token, account == engine.myPubkey() else { throw URLError(.userAuthenticationRequired) }
            let language = AppLanguage.current.resolved(preferences: Locale.preferredLanguages).rawValue
            let state = ([account, token, language] + channels.sorted()).joined(separator: "\n")
            guard lastRegistration != state else { return }
            fingerprint = state
            let payload: [String: Any] = ["token": token, "secret": secret, "channels": channels.sorted(), "nonce": random(), "language": language]
            let data = try JSONSerialization.data(withJSONObject: payload)
            let proof = try await Task.detached {
                try engine.pushAuthorization(account: account, endpoint: endpoint.absoluteString, payload: String(decoding: data, as: UTF8.self))
            }.value
            guard generation == attempt, self.account == account, engine.myPubkey() == account else { return }
            let auth = Data(proof.utf8)
            guard let id = (try JSONSerialization.jsonObject(with: auth) as? [String: Any])?["id"] as? String else { throw URLError(.cannotParseResponse) }
            newRevision = id
            request.httpBody = data
            request.setValue("Nostr " + auth.base64EncodedString(), forHTTPHeaderField: "Authorization")
            // A lost response must not prevent revocation on the next launch.
            lastRegistration = nil
            prefs.set(true, forKey: "pushRegistered")
        } else {
            lastRegistration = nil
            request.url = endpoint.deletingLastPathComponent().appendingPathComponent("revoke")
            request.httpBody = try JSONEncoder().encode(["secret": secret])
        }
        let session = URLSession(configuration: .ephemeral, delegate: NoPushRedirect(), delegateQueue: nil)
        defer { session.finishTasksAndInvalidate() }
        let (_, response) = try await session.data(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 204 else { throw URLError(.badServerResponse) }
        if newRevision == nil { prefs.set(false, forKey: "pushRegistered") }
        if attempt == generation {
            revision = newRevision
            lastRegistration = fingerprint
        }
    }

    func open(event: String?, channel: String?, proof: String?) {
        guard Self.endpoint != nil, let account, account == AppModel.shared?.engine.myPubkey(),
              let proof, proof == revision,
              let id = event, id.count == 64, id.allSatisfy(\.isHexDigit) else { return }
        var destination = QuoteDestination.timeline
        if let channel, channel.count == 64, channel.allSatisfy(\.isHexDigit) {
            destination = .channel(channel)
        }
        pending = NoteRoute(id: id, destination: destination)
    }
}

private final class NoPushRedirect: NSObject, URLSessionTaskDelegate {
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) { completionHandler(nil) }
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
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
                                             withCompletionHandler completionHandler: @escaping () -> Void) {
        // The UIKit snapshot taken after a background tap must also finish on main.
        let info = response.notification.request.content.userInfo
        let event = info["event"] as? String
        let channel = info["channel"] as? String
        let proof = info["revision"] as? String
        DispatchQueue.main.async {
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
