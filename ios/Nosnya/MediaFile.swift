import Foundation

/// What a downloaded picture or video is, told by its first bytes and the server's
/// Content-Type, never by the URL. Foundation only (ios/MediaFileTests runs it on the Mac).
enum MediaKind: Equatable {
    case jpeg, png, gif, webp, avif, heic, tiff, bmp, svg, otherImage
    case mp4, mov, m4v, threeGP, webm, otherVideo

    /// `head`: the first bytes of the file (1 KB is enough).
    /// nil when it is neither a picture nor a video (an error page, for example).
    init?(head: Data, contentType: String?) {
        guard let kind = Self.sniffed([UInt8](head.prefix(1024))) ?? Self.declared(contentType) else { return nil }
        self = kind
    }

    var isVideo: Bool {
        switch self {
        case .mp4, .mov, .m4v, .threeGP, .webm, .otherVideo: return true
        default: return false
        }
    }

    /// nil when the format is not known by name
    var fileExtension: String? {
        switch self {
        case .jpeg: return "jpg"
        case .png: return "png"
        case .gif: return "gif"
        case .webp: return "webp"
        case .avif: return "avif"
        case .heic: return "heic"
        case .tiff: return "tiff"
        case .bmp: return "bmp"
        case .svg: return "svg"
        case .mp4: return "mp4"
        case .mov: return "mov"
        case .m4v: return "m4v"
        case .threeGP: return "3gp"
        case .webm: return "webm"
        case .otherImage, .otherVideo: return nil
        }
    }

    private static func sniffed(_ b: [UInt8]) -> MediaKind? {
        func at(_ i: Int, _ s: String) -> Bool { b.count >= i + s.utf8.count && b[i..<(i + s.utf8.count)].elementsEqual(s.utf8) }
        if b.starts(with: [0xFF, 0xD8, 0xFF]) { return .jpeg }
        if b.starts(with: [0x89, 0x50, 0x4E, 0x47]) { return .png }
        if at(0, "GIF8") { return .gif }
        if at(0, "RIFF") && at(8, "WEBP") { return .webp }
        if at(0, "RIFF") && at(8, "AVI ") { return .otherVideo }
        if b.starts(with: [0x49, 0x49, 0x2A, 0]) || b.starts(with: [0x4D, 0x4D, 0, 0x2A]) { return .tiff }
        if at(0, "BM") && b.count > 14 && b[6..<10].allSatisfy({ $0 == 0 }) { return .bmp }
        if b.starts(with: [0x1A, 0x45, 0xDF, 0xA3]) { return .webm }
        if at(4, "ftyp") { return isoMedia(b) }
        // QuickTime files from before `ftyp`
        if at(4, "moov") || at(4, "mdat") || at(4, "wide") { return .mov }
        return isSVG(b) ? .svg : nil
    }

    /// HEIF pictures and MP4-like videos share one container: the brands tell them apart.
    private static func isoMedia(_ b: [UInt8]) -> MediaKind {
        let size = b[0..<4].reduce(0) { $0 << 8 | Int($1) }
        // the main brand, then (after a version number) the compatible ones
        let starts = [8] + Array(stride(from: 16, to: min(size, b.count) - 3, by: 4))
        let brands = starts.filter { $0 + 4 <= b.count }.map { String(decoding: b[$0..<($0 + 4)], as: UTF8.self) }
        let main = brands.first ?? ""
        let pictures: Set = ["mif1", "msf1", "heic", "heix", "heim", "heis", "hevc", "hevx"]
        if main == "avif" || main == "avis" { return .avif }
        if pictures.contains(main) { return brands.contains("avif") || brands.contains("avis") ? .avif : .heic }
        if main == "qt  " { return .mov }
        if main.hasPrefix("M4V") { return .m4v }
        if main.hasPrefix("3g") { return .threeGP }
        return .mp4
    }

    private static func isSVG(_ b: [UInt8]) -> Bool {
        let head = String(decoding: b, as: UTF8.self).lowercased()
        guard head.first(where: { !$0.isWhitespace && $0 != "\u{FEFF}" }) == "<", !head.contains("<html") else { return false }
        return head.contains("<svg") || head.contains("<?xml")
    }

    private static func declared(_ contentType: String?) -> MediaKind? {
        let type = (contentType ?? "").split(separator: ";").first.map { $0.trimmingCharacters(in: .whitespaces).lowercased() } ?? ""
        if type == "image/svg+xml" { return .svg }
        if type.hasPrefix("image/") { return .otherImage }
        if type.hasPrefix("video/") { return .otherVideo }
        return nil
    }
}

enum MediaFileName {
    /// The end of the URL's path without its extension: letters, digits, - and _ only,
    /// and short enough for any file system.
    static func base(url: String) -> String {
        let fallback = "nosnya"
        guard let parts = URLComponents(string: url), parts.scheme == "https" || parts.scheme == "http",
              let last = parts.percentEncodedPath.split(separator: "/").last else { return fallback }
        let name = ((last.removingPercentEncoding ?? String(last)) as NSString).deletingPathExtension
        let safe = name.unicodeScalars.map { c -> Character in
            CharacterSet.alphanumerics.contains(c) || c == "-" || c == "_" ? Character(c) : "_"
        }
        // at most 4 bytes each: with the extension still under 255
        let short = String(String.UnicodeScalarView(safe.flatMap(\.unicodeScalars).prefix(60)))
        return short.contains { $0 != "_" } ? short : fallback
    }
}
