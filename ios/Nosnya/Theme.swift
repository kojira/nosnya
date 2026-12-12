import SwiftUI

enum Theme {
    static let accent = Color(red: 0x8B / 255, green: 0x7C / 255, blue: 1)
    static let accentBg = Color(red: 0x2A / 255, green: 0x25 / 255, blue: 0x50 / 255)
    static let mine = Color(red: 0x5B / 255, green: 0x4B / 255, blue: 0xE0 / 255)
    static let ok = Color(red: 0x3D / 255, green: 0xD6 / 255, blue: 0x8C / 255)
    static let zap = Color(red: 1, green: 0xB6 / 255, blue: 0x48 / 255)
    static let bubble = Color(.secondarySystemBackground)

    /// Stable colour per pubkey for names and avatars.
    static func color(for key: String) -> Color {
        let palette: [Color] = [
            Color(red: 1, green: 0.61, blue: 0.43), Color(red: 0.24, green: 0.84, blue: 0.55),
            Color(red: 0.50, green: 0.64, blue: 1), Color(red: 0.86, green: 0.45, blue: 0.72),
            Color(red: 1, green: 0.80, blue: 0.35), Color(red: 0.38, green: 0.82, blue: 0.86),
            Color(red: 0.70, green: 0.66, blue: 1),
        ]
        var h: UInt32 = 2166136261
        for b in key.utf8.prefix(16) { h = (h ^ UInt32(b)) &* 16777619 }
        return palette[Int(h % UInt32(palette.count))]
    }
}

/// Absolute time with seconds by default (design v0.2); relative is optional.
enum TimeFormat {
    private static let cal = Calendar.current

    static func string(_ ts: UInt64, settings: Settings, now: Date = Date()) -> String {
        let d = Date(timeIntervalSince1970: TimeInterval(ts))
        if settings.relativeTime { return relative(d, now: now) }
        let f = DateFormatter()
        f.locale = AppLanguage.current.locale
        let time = settings.use24h ? (settings.showSeconds ? "HH:mm:ss" : "HH:mm") : (settings.showSeconds ? "h:mm:ss a" : "h:mm a")
        f.dateFormat = cal.isDate(d, inSameDayAs: now) ? time : (cal.component(.year, from: d) == cal.component(.year, from: now) ? "MM/dd " + time : "yyyy/MM/dd " + time)
        return f.string(from: d)
    }

    /// Always absolute, with date (for the time-travel label).
    static func absolute(_ ts: UInt64, settings: Settings) -> String {
        let f = DateFormatter()
        f.locale = AppLanguage.current.locale
        f.dateFormat = settings.use24h ? "MM/dd HH:mm" : "MM/dd h:mm a"
        return f.string(from: Date(timeIntervalSince1970: TimeInterval(ts)))
    }

    private static func relative(_ d: Date, now: Date) -> String {
        let s = Int(now.timeIntervalSince(d))
        if s < 60 { return L("%@秒前", max(s, 0)) }
        if s < 3600 { return L("%@分前", s / 60) }
        if s < 86400 { return L("%@時間前", s / 3600) }
        return L("%@日前", s / 86400)
    }
}

/// Errors from the Rust core read as their message ("サーバーが…"), not
/// "Nosnya.NosnyaError.Msg(…)" (the generated LocalizedError uses String(reflecting:)).
extension Error {
    var message: String {
        if let e = self as? NosnyaError, case .Msg(let m) = e { return AppLanguage.coreMessage(m) }
        return localizedDescription
    }
}
