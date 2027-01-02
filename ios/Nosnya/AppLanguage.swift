import Foundation

/// The override is app-local. Never rewrite AppleLanguages or user-authored content.
enum AppLanguage: String {
    case system, ja, en

    static var current: AppLanguage {
        AppLanguage(rawValue: UserDefaults.standard.string(forKey: "appLanguage") ?? "") ?? .system
    }

    func resolved(preferences: [String]) -> AppLanguage {
        guard self == .system else { return self }
        for identifier in preferences {
            switch Locale(identifier: identifier).language.languageCode?.identifier {
            case "ja": return .ja
            case "en": return .en
            default: continue
            }
        }
        return .en
    }

    var locale: Locale { Locale(identifier: resolved(preferences: Locale.preferredLanguages).rawValue) }

    private static let bundles: [AppLanguage: Bundle] = {
        var result: [AppLanguage: Bundle] = [:]
        for language in [AppLanguage.ja, .en] {
            if let path = Bundle.main.path(forResource: language.rawValue, ofType: "lproj") {
                result[language] = Bundle(path: path)
            }
        }
        return result
    }()

    var bundle: Bundle { Self.bundles[resolved(preferences: Locale.preferredLanguages)] ?? .main }

    /// Only applied to the core's formatted birthday field, not profile text.
    static func birthday(_ value: String) -> String {
        guard current.resolved(preferences: Locale.preferredLanguages) == .en else { return value }
        return value.split(whereSeparator: { "年月日".contains($0) }).joined(separator: "/")
    }

    /// Keep relay-provided detail verbatim. Patterns are limited to messages produced by the core.
    static func coreMessage(_ value: String) -> String {
        guard current.resolved(preferences: Locale.preferredLanguages) == .en else { return value }
        let pieces = value.components(separatedBy: ": ")
        let head = pieces.first ?? value
        var message = L(head)
        for (pattern, key) in patterns {
            let text = head as NSString
            guard let match = pattern.firstMatch(in: head, range: NSRange(location: 0, length: text.length)) else { continue }
            let fields = (1..<match.numberOfRanges).map { text.substring(with: match.range(at: $0)) }
            message = String(format: L(key), arguments: fields)
            break
        }
        return ([message] + pieces.dropFirst()).joined(separator: ": ")
    }

    private static let patterns: [(NSRegularExpression, String)] = [
        "サーバーが受け付けませんでした（%@）", "応答を読めませんでした（HTTP %@）",
        "金額は %@〜%@ sats の間で指定してください", "絵のデータが大きすぎます（%@ KB。上限 %@ KB）",
        "クラスタはオフ。あなたのリレーリスト（NIP-65）の %@ 台を使用", "%@ のメンバー %@ 台から %@ 台を使用",
        "%@ の申告が見つからないため、既定のリレーを使用", "%@ の相互 peer がまだないため、既定のリレーを使用",
        "署名アプリでこの種類の署名が許可されていません（kind %@）", "この名前の絵文字はもうあります（%@）",
    ].compactMap { key in
        let expression = key.components(separatedBy: "%@").map { NSRegularExpression.escapedPattern(for: $0) }.joined(separator: "(.+?)")
        guard let pattern = try? NSRegularExpression(pattern: "^" + expression + "$") else { return nil }
        return (pattern, key)
    }
}

/// UIKit, dynamic labels and interpolated messages use the same catalog as SwiftUI.
func L(_ key: String, _ fields: Any...) -> String {
    let format = AppLanguage.current.bundle.localizedString(forKey: key, value: key, table: nil)
    guard !fields.isEmpty else { return format }
    return String(format: format, arguments: fields.map { String(describing: $0) })
}
