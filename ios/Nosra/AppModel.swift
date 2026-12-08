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
    let engine: Engine
    @Published var tick = 0
    @Published var npub: String?
    let settings = Settings.shared

    init() {
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        engine = try! Engine(dataDir: dir.path)
        engine.setObserver(observer: ChangeRelay { [weak self] in
            Task { @MainActor in self?.tick &+= 1 }
        })
        if let nsec = Keychain.load() {
            npub = try? engine.login(secret: nsec)
        }
        engine.start()
    }

    func login(_ secret: String) throws {
        let n = try engine.login(secret: secret)
        Keychain.save(secret.trimmingCharacters(in: .whitespacesAndNewlines))
        npub = n
    }

    func createKey() throws {
        let nsec = try engine.generateKey()
        Keychain.save(nsec)
        npub = try engine.login(secret: nsec)
    }

    func logout() {
        engine.logout()
        Keychain.delete()
        npub = nil
    }
}

/// User-facing display settings (design v0.2/v0.3).
final class Settings: ObservableObject {
    static let shared = Settings()
    @AppStorage("fontStep") var fontStep = 2            // 0...4: 小 やや小 標準 大 特大
    @AppStorage("followSystemFont") var followSystemFont = false
    @AppStorage("relativeTime") var relativeTime = false
    @AppStorage("showSeconds") var showSeconds = true
    @AppStorage("use24h") var use24h = true
    @AppStorage("chatComposer") var chatComposer = true

    static let sizes: [CGFloat] = [13, 14, 15, 17, 20]
    var bodySize: CGFloat { Self.sizes[max(0, min(4, fontStep))] }
}

enum Keychain {
    private static let account = "nsec"
    private static let service = "io.kojira.nosra"

    static func save(_ value: String) {
        delete()
        let q: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecValueData as String: Data(value.utf8),
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ]
        SecItemAdd(q as CFDictionary, nil)
    }

    static func load() -> String? {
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

    static func delete() {
        let q: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
        SecItemDelete(q as CFDictionary)
    }
}
