import CryptoKit
import Foundation

/// The registration the push server last accepted. Kept across launches, so the same
/// settings are not sent, and not signed by the account, again.
struct PushRegistration {
    /// Raise when the app must register again although the settings are the same.
    static let format = "1"
    /// The server may have dropped the registration (APNs said the token is gone).
    static let lifetime: TimeInterval = 7 * 86400
    private static let key = "pushAccepted"

    let prefs: UserDefaults

    /// Only a hash is stored: the parts hold the device token, people and words.
    static func fingerprint(_ parts: [String]) -> String {
        let data = (try? JSONEncoder().encode([format] + parts)) ?? Data()
        return SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }

    enum Step: Equatable {
        /// The server has these settings.
        case keep
        /// The mutes are still being read; sending now would drop those the server has.
        case wait
        /// The account did not sign these settings; only the user asks again.
        case declined
        case send
    }

    func step(_ fingerprint: String, readingMutes: Bool, declined: String?, now: Date = Date()) -> Step {
        if readingMutes { return .wait }
        if isAccepted(fingerprint, now: now) { return .keep }
        return declined == fingerprint ? .declined : .send
    }

    private func isAccepted(_ fingerprint: String, now: Date) -> Bool {
        guard let saved = prefs.dictionary(forKey: Self.key), saved["fingerprint"] as? String == fingerprint,
              let at = saved["at"] as? Double else { return false }
        // A date in the future comes from a clock that was wrong.
        return (0..<Self.lifetime).contains(now.timeIntervalSince1970 - at)
    }

    /// Only after the server's own answer.
    func accept(_ fingerprint: String, now: Date = Date()) {
        prefs.set(["fingerprint": fingerprint, "at": now.timeIntervalSince1970] as [String: Any], forKey: Self.key)
    }

    /// Before anything is sent, so a lost answer means sending again.
    func forget() { prefs.removeObject(forKey: Self.key) }
}
