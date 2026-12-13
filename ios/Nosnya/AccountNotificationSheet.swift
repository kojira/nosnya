import SwiftUI

/// Missing registration means off. Bit 0 adds replies and bit 1 includes public chat.
struct AccountNotificationSheet: View {
    @Binding var flags: Int?
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Text("アカウント通知").font(.headline).accessibilityAddTraits(.isHeader)
                Spacer()
                Button { dismiss() } label: {
                    Image(systemName: "xmark").font(.title3).frame(width: 44, height: 44)
                }
                .accessibilityLabel("閉じる")
                .foregroundStyle(.primary)
            }
            .padding(.vertical, 8)
            Divider()
            ScrollView {
                VStack(spacing: 0) {
                    choice("なし", replies: nil)
                    choice("すべてのポスト", replies: false)
                    choice("すべてのポストと返信", replies: true)
                    Divider()
                    Toggle("公開チャットも含める", isOn: Binding(get: {
                        (flags ?? 0) & 2 != 0
                    }, set: { include in
                        guard let current = flags else { return }
                        flags = include ? current | 2 : current & ~2
                    }))
                    .disabled(flags == nil)
                    .padding(.vertical, 16)
                }
            }
            .scrollBounceBehavior(.basedOnSize)
        }
        .padding(.horizontal, 24)
        .presentationDetents(typeSize.isAccessibilitySize ? [.large] : [.height(330), .large])
        .presentationDragIndicator(.hidden)
    }

    private func choice(_ label: LocalizedStringKey, replies: Bool?) -> some View {
        let value = replies.map { ((flags ?? 0) & ~1) | ($0 ? 1 : 0) }
        let selected = flags == value
        return Button {
            if !selected { flags = value }
        } label: {
            HStack {
                Text(label).multilineTextAlignment(.leading)
                Spacer()
                Image(systemName: selected ? "circle.inset.filled" : "circle")
                    .font(.title2).foregroundStyle(selected ? Color.primary : Color.secondary)
                    .accessibilityHidden(true)
            }
            .padding(.vertical, 16)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}
