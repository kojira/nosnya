import SwiftUI

enum AppAppearance: String {
    case system, light, dark

    var scheme: ColorScheme? {
        switch self {
        case .system: nil
        case .light: .light
        case .dark: .dark
        }
    }
}

enum Theme {
    private static func adaptive(_ light: UInt32, _ dark: UInt32) -> Color {
        Color(uiColor: UIColor { traits in
            let rgb = traits.userInterfaceStyle == .dark ? dark : light
            return UIColor(red: CGFloat(rgb >> 16) / 255, green: CGFloat((rgb >> 8) & 255) / 255,
                           blue: CGFloat(rgb & 255) / 255, alpha: 1)
        })
    }

    static let accent = adaptive(0x4935BC, 0xAC9FFF)
    static let accentBg = adaptive(0xEBE8FF, 0x2A2550)
    static let mine = Color(red: 0x5B / 255, green: 0x4B / 255, blue: 0xE0 / 255)
    static let ok = adaptive(0x07683D, 0x3DD68C)
    static let zap = adaptive(0x884700, 0xFFB648)
    static let bubble = Color(.secondarySystemBackground)

    private static let palette = [
        adaptive(0x9C410E, 0xFF9C6E), adaptive(0x07683D, 0x3DD68C),
        adaptive(0x254DAD, 0x80A3FF), adaptive(0x982C75, 0xDB73B8),
        adaptive(0x795600, 0xFFCC59), adaptive(0x00626A, 0x61D1DB),
        adaptive(0x5646AC, 0xB3A8FF),
    ]

    /// Stable colour per pubkey for names and avatars.
    static func color(for key: String) -> Color {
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

    /// Always absolute, with date, and the year when it is another one (for the time-travel label).
    static func absolute(_ ts: UInt64, settings: Settings) -> String {
        let f = DateFormatter()
        f.locale = AppLanguage.current.locale
        let d = Date(timeIntervalSince1970: TimeInterval(ts))
        let year = cal.isDate(d, equalTo: Date(), toGranularity: .year) ? "" : "yyyy/"
        f.dateFormat = year + (settings.use24h ? "MM/dd HH:mm" : "MM/dd h:mm a")
        return f.string(from: d)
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
