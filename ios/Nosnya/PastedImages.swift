import Foundation
import ImageIO
import UniformTypeIdentifiers

/// What a paste into a post's text field means: the text on the clipboard, or
/// its images as attachments. No UIKit here (ios/PasteImageTests runs it on the Mac).
enum PastedImages {
    /// Images are taken only when the clipboard has no text of its own: copies from
    /// web pages and spreadsheets carry a picture next to the text that is wanted.
    /// Text that only says where the picture is (its address) does not count.
    static func wins(over strings: [String]) -> Bool {
        strings.allSatisfy { s in
            // U+FFFC stands for a picture inside copied rich text
            let t = s.replacingOccurrences(of: "\u{FFFC}", with: "").trimmingCharacters(in: .whitespacesAndNewlines)
            return t.isEmpty || isAddress(t)
        }
    }

    private static func isAddress(_ t: String) -> Bool {
        guard !t.contains(where: \.isWhitespace), let u = URL(string: t), let scheme = u.scheme?.lowercased() else { return false }
        return scheme == "http" || scheme == "https" ? u.host?.isEmpty == false : scheme == "file"
    }

    /// The representation of one clipboard item to read, nil when it is not a picture.
    /// Items list their best form first; a GIF is taken wherever it stands, the
    /// others next to it do not move.
    static func type(among identifiers: [String]) -> UTType? {
        let types = identifiers.compactMap { UTType($0) }
        // videos are not pasted (some come with a still)
        guard !types.contains(where: { $0.conforms(to: .audiovisualContent) }) else { return nil }
        let images = types.filter { readable.contains($0.identifier) }
        return images.first { $0.conforms(to: .gif) } ?? images.first
    }

    /// formats ImageIO opens; leaves out archives such as com.apple.uikit.image
    private static let readable: Set<String> = Set(CGImageSourceCopyTypeIdentifiers() as? [String] ?? [])
        .filter { UTType($0)?.conforms(to: .image) == true }
}
