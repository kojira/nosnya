import SwiftUI

/// NIP-70 protected posts: relays take them from their author only, and some
/// take none. Nothing about them is private.

/// Next to the time of a protected post. Lower than the time, so rows keep their height.
struct ProtectedMark: View {
    static let icon = "shield"
    let shown: Bool

    var body: some View {
        if shown {
            Image(systemName: Self.icon).font(.system(size: 9, weight: .medium)).foregroundStyle(.secondary)
                .accessibilityLabel("転載を防ぐ設定の投稿")
        }
    }
}
