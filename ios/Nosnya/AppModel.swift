import Combine
import Foundation
import SwiftUI

/// Bridges Rust change notifications to SwiftUI. Rust batches them (100 ms).
final class ChangeRelay: Observer, @unchecked Sendable {
    let onChange: @Sendable () -> Void
    init(_ f: @escaping @Sendable () -> Void) { onChange = f }
    func changed() { onChange() }
}

@MainActor
final class AppModel: ObservableObject {
    /// The single app model, for views hosted outside the SwiftUI environment
    /// (UICollectionView cells).
    static private(set) weak var shared: AppModel?
    let engine: Engine
    /// The core changed something (at most 10 a second). Not @Published: that would
    /// re-evaluate every view holding the model, down to each cell. Views listen
    /// with `onCoreChange`.
    let changes = PassthroughSubject<Void, Never>()
    /// The same, at most once a second: for work done by every visible cell.
    private(set) lazy var slowChanges = changes
        .throttle(for: .seconds(1), scheduler: RunLoop.main, latest: true).share()
    /// remote signing (see SigningBanner); set only when it differs
    @Published private(set) var signing = SigningStatus(waiting: 0, lastError: nil)
    @Published private(set) var signerAuthURL: String?

    private func coreChanged() {
        let s = engine.signingStatus()
        if s != signing { signing = s }
        let u = engine.signerAuthUrl()
        if u != signerAuthURL { signerAuthURL = u }
        let r = engine.relaysVersion()
        if r != relaysVersion { relaysVersion = r; relaysReplaced.send() }
        if engine.takeUndeliveredProtected() > 0 {
            toast = L("どのリレーも受け付けませんでした。「転載を防ぐ」を外すと送れることがあります")
        }
        changes.send()
    }
    /// the cluster was turned on or off and other relays are in use: open lists ask them
    let relaysReplaced = PassthroughSubject<Void, Never>()
    private var relaysVersion: UInt64 = 0
    /// a tab's button was tapped while that tab was already selected
    let tabReselected = PassthroughSubject<Int, Never>()
    @Published var npub: String? { didSet { music.update() } }
    private(set) lazy var music = MusicWatcher(engine: engine)
    /// emoji picker request (presented from the app root, see ReactionPickerHost)
    @Published var reactionTarget: ReactionTarget?
    /// "who reacted" sheet
    @Published var reactorsTarget: ReactorsTarget?
    /// "who voted" sheet of a poll
    @Published var pollVotersTarget: PollVotersTarget?
    /// a profile to open in the visible tab (asked from a sheet at the app root)
    @Published var pendingProfile: String?
    var openProfileFromSheet: OpenProfileAction {
        OpenProfileAction { [weak self] pk in
            self?.reactorsTarget = nil
            self?.pollVotersTarget = nil
            self?.reactionTarget = nil
            // after the sheet is gone
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { self?.pendingProfile = pk }
        }
    }
    /// UI test hook only
    @Published var showRelaySheet = false
    /// zap sheet, hosted at the app root
    @Published var zapTarget: ZapTarget?
    @Published var quoteTarget: QuoteTarget?
    @Published var reportTarget: ReportTarget?
    /// one-line message shown at the top of the app for a moment
    @Published var toast: String?
    /// looking around without an account and tried to write: show "how to start" (OnboardingGate)
    @Published var askToStart = false
    /// my post waiting for "消しますか？"
    @Published var deleteTarget: DeleteTarget?
    /// the first post to be bookmarked, waiting for "bookmarks are public"
    @Published var bookmarkTarget: String?
    let settings = Settings.shared

    init() {
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        engine = try! Engine(dataDir: dir.path)
        AppModel.shared = self
        engine.setSendClientTag(on: Settings.shared.sendVia)
        engine.setLinkPreviews(on: Settings.shared.linkPreviews)
        engine.setFeedReactions(on: Settings.shared.feedReactions)
        engine.setFeedStatuses(on: Settings.shared.feedStatuses)
        engine.setHideStrangerLinks(on: Settings.shared.hideStrangerLinks)
        engine.configureCluster(enabled: Settings.shared.useCluster)
        // UI test hook: -testDefaultEmoji 🍣
        if let e = UserDefaults.standard.string(forKey: "testDefaultEmoji") { Settings.shared.defaultReaction = ReactionChoice(content: e) }
        // UI test hook: -testClusterOff YES
        if UserDefaults.standard.bool(forKey: "testClusterOff") { engine.configureCluster(enabled: false) }
        // UI test hook: -testRelays "wss://a,wss://b" (cluster off)
        if let r = UserDefaults.standard.string(forKey: "testRelays") {
            engine.setFallbackRelays(urls: r.split(separator: ",").map(String.init))
            engine.configureCluster(enabled: false)
        }
        MemLog.shared.start()
        ShownPosts.shared.start(engine)
        engine.setObserver(observer: ChangeRelay { [weak self] in
            Task { @MainActor in self?.coreChanged() }
        })
        // UI test hook: -resetLogin YES
        if UserDefaults.standard.bool(forKey: "resetLogin") {
            Keychain.delete(); Keychain.delete(account: Keychain.nip46Account)
        }
        // UI test hook: -testNewKey YES logs in with a fresh throwaway key
        if UserDefaults.standard.bool(forKey: "testNewKey") {
            Keychain.delete(); Keychain.delete(account: Keychain.nip46Account)
            UserDefaults.standard.removeObject(forKey: "readonlyNpub")
            if let nsec = try? engine.generateKey() { Keychain.save(nsec) }
        }
        // UI test hook: -testNsec <nsec> logs in with that key
        if let k = UserDefaults.standard.string(forKey: "testNsec") {
            Keychain.delete(); Keychain.delete(account: Keychain.nip46Account)
            UserDefaults.standard.removeObject(forKey: "readonlyNpub")
            Keychain.save(k)
        }
        if let nsec = Keychain.load() {
            npub = try? engine.login(secret: nsec)
        } else if let session = Keychain.load(account: Keychain.nip46Account) {
            npub = try? engine.restoreRemote(sessionJson: session)
        } else if let ro = UserDefaults.standard.string(forKey: "readonlyNpub") {
            npub = try? engine.loginReadonly(npub: ro)
        } else if Keychain.unreadable {
            // whose posts are ours is unknown: the core must not delete any
            engine.loginUnreadable()
        }
        engine.start()
        if UserDefaults.standard.bool(forKey: "testOpenRelays") { showRelaySheet = true }
        // UI test hook: -testAskToStart YES opens "how to start" as a write without an account does
        if UserDefaults.standard.bool(forKey: "testAskToStart") { askToStart = true }
        // UI test hook: seed "recent" with standard and custom emoji mixed
        if UserDefaults.standard.bool(forKey: "seedRecent") {
            Settings.shared.recentReactions = [
                ReactionChoice(content: "😺"),
                ReactionChoice(content: ":nokakoi:", url: "https://nostrism.shino3.net/api/emoji.png?text=%E3%81%AE%E3%81%8B%E3%81%93%E3%81%84"),
                ReactionChoice(content: "🎉"),
                ReactionChoice(content: ":negi:", url: "https://nostrism.shino3.net/api/emoji.png?text=%E3%81%AD%E3%81%8E&color=43a047&stroke=ffffff&font=delagothic"),
            ]
        }
    }

    /// NIP-46 with a bunker:// URI (network round trip; runs off the main thread).
    func loginBunker(_ uri: String) async throws {
        let engine = self.engine
        let session = try await Task.detached { try engine.loginBunker(uri: uri.trimmingCharacters(in: .whitespacesAndNewlines)) }.value
        Keychain.delete()
        Keychain.save(session, account: Keychain.nip46Account)
        npub = engine.npub()
    }

    /// NIP-46 client-initiated: returns the nostrconnect:// URI to show.
    func beginNostrConnect() throws -> String {
        try engine.beginNostrconnect(relays: [])
    }

    func waitNostrConnect() async throws {
        let engine = self.engine
        let session = try await Task.detached { try engine.waitNostrconnect() }.value
        Keychain.delete()
        Keychain.save(session, account: Keychain.nip46Account)
        npub = engine.npub()
    }

    func login(_ secret: String) throws {
        UserDefaults.standard.removeObject(forKey: "readonlyNpub")
        let n = try engine.login(secret: secret)
        Keychain.delete(account: Keychain.nip46Account)
        Keychain.save(secret.trimmingCharacters(in: .whitespacesAndNewlines))
        npub = n
    }

    func createKey() throws {
        UserDefaults.standard.removeObject(forKey: "readonlyNpub")
        let nsec = try engine.generateKey()
        Keychain.delete(account: Keychain.nip46Account)
        Keychain.save(nsec)
        npub = try engine.login(secret: nsec)
    }

    /// npub only (no posting).
    func loginReadonly(_ npub: String) throws {
        let n = try engine.loginReadonly(npub: npub)
        Keychain.delete()
        Keychain.delete(account: Keychain.nip46Account)
        UserDefaults.standard.set(n, forKey: "readonlyNpub")
        self.npub = n
    }

    func logout() {
        UserDefaults.standard.removeObject(forKey: "readonlyNpub")
        engine.cancelNostrconnect()
        engine.logout()
        Keychain.delete()
        Keychain.delete(account: Keychain.nip46Account)
        npub = nil
    }
}

/// User-facing display settings (design v0.2/v0.3).
final class Settings: ObservableObject {
    static let shared = Settings()
    @AppStorage("appearance") var appearance = AppAppearance.system
    @AppStorage("fontStep") var fontStep = 2            // 0...4: 小 やや小 標準 大 特大
    @AppStorage("followSystemFont") var followSystemFont = false
    @AppStorage("relativeTime") var relativeTime = false
    @AppStorage("showSeconds") var showSeconds = true
    @AppStorage("appLanguage") var language = AppLanguage.system
    @AppStorage("use24h") var use24h = true
    @AppStorage("chatComposer") var chatComposer = true
    /// show "via <client>" on posts (NIP-89 client tag)
    @AppStorage("showVia") var showVia = true
    /// add ["client","nosnya"] to our posts
    @AppStorage("sendVia") var sendVia = true
    /// Open Graph cards for links
    @AppStorage("linkPreviews") var linkPreviews = true
    /// show reaction counts under posts in timelines
    @AppStorage("feedReactions") var feedReactions = true
    /// show the status (song or general) of who wrote a post in timelines
    @AppStorage("feedStatuses") var feedStatuses = false
    /// NIP-36: show posts with a content warning without the cover
    @AppStorage("showContentWarnings") var showContentWarnings = false
    /// Blossom server for image uploads
    @AppStorage("blossomServer") var blossomServer = "https://share.yabu.me"
    /// moving pictures of drawings go here (share.yabu.me refuses animated PNG and turns GIF into WebP)
    @AppStorage("animServer") var animServer = "https://blossom.primal.net"
    /// Compression.rawValue
    @AppStorage("imageCompression") var imageCompression = 1
    /// the ♪ button of the composers
    @AppStorage("nowPlayingButton") var nowPlayingButton = true
    /// its text with {title}, {artist} and {album}; "" = the first one, in the display language
    @AppStorage("nowPlayingFormat") var nowPlayingFormat = ""
    /// it also attaches the cover
    @AppStorage("nowPlayingCover") var nowPlayingCover = false
    @AppStorage("nowPlayingLink") var nowPlayingLink = false
    /// hide replies / mentions with links from people we do not follow (spam)
    @AppStorage("hideStrangerLinks") var hideStrangerLinks = true
    /// quote: tag the original author (p) so it reaches them; remembered
    @AppStorage("quoteNotify") var quoteNotify = true
    /// our new posts are protected (NIP-70) unless that is turned off for one of them
    @AppStorage("alwaysProtect") var alwaysProtect = false
    /// timelines (FeedList): newest posts at the top instead of the bottom
    @AppStorage("timelineBubbles") var timelineBubbles = false
    @AppStorage("feedNewestFirst") var feedNewestFirst = false
    /// chat: speech bubbles (LINE-like) instead of the timeline look
    @AppStorage("chatBubbles") var chatBubbles = false
    /// wallet app for zap invoices when NWC is not connected ("ask", "system" or a WalletApp id)
    @AppStorage("zapWallet") var zapWallet = "ask"
    @AppStorage("zapDefaultSats") var zapDefaultSats = 100
    /// relay cluster on/off (kept across launches)
    @AppStorage("useCluster") var useCluster = true
    /// show adult (nsfw-labelled) channels in lists and categories
    @AppStorage("showAdultChannels") var showAdultChannels = false
    /// tapping the timeline tab again: 0 = jump to latest, 1 = go back in time
    @AppStorage("tabReselect") var tabReselect = 0
    /// default reaction (JSON of ReactionChoice) and recently used reactions
    @AppStorage("defaultReaction") var defaultReactionJSON = ""
    @AppStorage("recentReactions") var recentReactionsJSON = "[]"
    /// how far one "go back" step goes, in minutes
    @AppStorage("timeTravelMinutes") var timeTravelMinutes = 60

    static let sizes: [CGFloat] = [13, 14, 15, 17, 20]
    var bodySize: CGFloat { Self.sizes[max(0, min(4, fontStep))] }
}

enum Keychain {
    static let nip46Account = "nip46-session"
    private static let service = "io.kojira.nosnya"

    static func save(_ value: String, account: String = "nsec") {
        delete(account: account)
        let q: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecValueData as String: Data(value.utf8),
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]
        SecItemAdd(q as CFDictionary, nil)
    }

    static func load(account: String = "nsec") -> String? {
        let q: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
        ]
        var out: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let d = out as? Data else { return nil }
        return String(data: d, encoding: .utf8)
    }

    /// A saved login may exist but cannot be read now (before the first unlock).
    static var unreadable: Bool {
        ["nsec", nip46Account].contains { account in
            let q: [String: Any] = [
                kSecClass as String: kSecClassGenericPassword,
                kSecAttrService as String: service,
                kSecAttrAccount as String: account,
                kSecReturnData as String: true,
            ]
            var out: CFTypeRef?
            let status = SecItemCopyMatching(q as CFDictionary, &out)
            return status != errSecSuccess && status != errSecItemNotFound
        }
    }

    static func delete(account: String = "nsec") {
        let q: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        SecItemDelete(q as CFDictionary)
    }
}

extension View {
    /// Runs `action` when the core changed something, only while this view is on
    /// screen (TabView keeps other tabs, and a pushed screen keeps the ones below).
    /// A change missed while hidden runs once on return.
    func onCoreChange(_ action: @escaping () -> Void) -> some View { modifier(CoreChange(action: action)) }
}

private struct CoreChange: ViewModifier {
    let action: () -> Void
    /// A plain object: writing to it does not re-evaluate the view.
    private final class Presence { var visible = true; var missed = false }
    @State private var presence = Presence()

    func body(content: Content) -> some View {
        content
            .onAppear {
                presence.visible = true
                if presence.missed { presence.missed = false; action() }
            }
            .onDisappear { presence.visible = false }
            .onReceive(AppModel.shared?.changes ?? PassthroughSubject()) {
                if presence.visible { action() } else { presence.missed = true }
            }
    }
}
