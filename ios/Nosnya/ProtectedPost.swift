import SwiftUI

/// NIP-70 protected posts: relays take them from their author only, and some
/// take none. Nothing about them is private.

/// Whether the next post is protected: as the setting says, unless changed for
/// this one post. Marks and posts read the same value, so they always agree.
@propertyWrapper
struct ProtectedChoice: DynamicProperty {
    @ObservedObject private var settings = Settings.shared
    @State private var once: Bool?

    var wrappedValue: Bool {
        get { once ?? settings.alwaysProtect }
        nonmutating set { once = newValue }
    }
    var projectedValue: Binding<Bool> { Binding(get: { wrappedValue }, set: { wrappedValue = $0 }) }

    /// after a post: the next one follows the setting again
    func reset() { once = nil }
}

/// The switch, for the menu of a send button.
struct ProtectedToggle: View {
    @Binding var isOn: Bool

    var body: some View {
        Toggle(isOn: $isOn) {
            Text("転載を防ぐ")
            Text("広がりにくくなり、断るリレーもあるため届く範囲が狭まります")
            Image(systemName: ProtectedMark.icon)
        }
    }
}

/// Shown at the text field while the switch is on; a tap turns it off.
struct ProtectedChip: View {
    @Binding var isOn: Bool

    var body: some View {
        if isOn {
            Button { isOn = false } label: {
                HStack(spacing: 5) {
                    Image(systemName: ProtectedMark.icon)
                    Text("転載を防ぐ")
                    Image(systemName: "xmark").font(.system(size: 9, weight: .bold))
                }
                .font(.caption).foregroundStyle(.secondary)
                .padding(.horizontal, 10).padding(.vertical, 5)
                .background(Capsule().fill(Color(.tertiarySystemFill)))
                .contentShape(Capsule())
            }
            .buttonStyle(.plain)
            .frame(maxWidth: .infinity, alignment: .trailing)
            .accessibilityLabel("転載を防ぐ")
            .accessibilityHint("タップで解除")
        }
    }
}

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
