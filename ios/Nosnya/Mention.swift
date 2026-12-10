import SwiftUI

/// `@name` completion for composers. Watches the text for a trailing `@word`,
/// shows matching people (followed / in this conversation first), and replaces
/// `@word` with `nostr:npub…` (NIP-27; the core adds the p tag) plus a space.
struct MentionSuggestions: View {
    @Binding var text: String
    /// people in the conversation (reply target, channel members) come first
    var context: [String] = []
    @EnvironmentObject var model: AppModel

    /// the `@word` being typed at the end of the text, if any
    static func query(in text: String) -> String? {
        guard let at = text.lastIndex(of: "@") else { return nil }
        // "@" at the start or after whitespace (not an email address)
        if at != text.startIndex {
            let before = text[text.index(before: at)]
            guard before.isWhitespace else { return nil }
        }
        let word = text[text.index(after: at)...]
        guard !word.contains(where: { $0.isWhitespace }), word.count <= 30 else { return nil }
        return String(word)
    }

    /// computed from the text on every render (cheap: local data, a few ms)
    private var items: [MentionCandidate] {
        guard let q = Self.query(in: text) else { return [] }
        return model.engine.mentionCandidates(query: q, context: context, limit: 8)
    }

    var body: some View {
        let items = self.items
        Group {
            if !items.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(items, id: \.pubkey) { c in
                            Button { pick(c) } label: {
                                HStack(spacing: 6) {
                                    RemoteImage(url: c.picture, size: 24) {
                                        Theme.color(for: c.pubkey).overlay(Text(String(c.name.prefix(1))).font(.system(size: 11, weight: .bold)).foregroundStyle(.white))
                                    }
                                    .clipShape(Circle())
                                    VStack(alignment: .leading, spacing: 0) {
                                        Text(c.name).font(.footnote.bold()).lineLimit(1)
                                        if !c.username.isEmpty && c.username != c.name {
                                            Text("@\(c.username)").font(.caption2).foregroundStyle(.secondary).lineLimit(1)
                                        }
                                    }
                                }
                                .padding(.horizontal, 10).padding(.vertical, 5)
                                .background(Capsule().fill(Color(.secondarySystemBackground)))
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding(.horizontal, 12)
                }
                .frame(height: 40)
            }
        }
    }

    private func pick(_ c: MentionCandidate) {
        guard let at = text.lastIndex(of: "@") else { return }
        text = String(text[..<at]) + "nostr:\(c.npub) "
    }
}
