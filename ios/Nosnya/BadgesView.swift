import SwiftUI

/// Badges (NIP-58) someone chose to show, in one row that scrolls sideways.
/// Entries still being looked for hold their place, so nothing moves when they arrive.
struct BadgeRow: View {
    let badges: [ProfileBadge]
    let open: (ProfileBadge) -> Void
    /// own profile: opens the screen for choosing them
    var choose: (() -> Void)?
    static let size: CGFloat = 36

    var body: some View {
        if !badges.isEmpty || choose != nil {
            ScrollView(.horizontal, showsIndicators: false) {
                LazyHStack(spacing: 8) {
                    ForEach(badges, id: \.id) { b in
                        if b.ready {
                            Button { open(b) } label: {
                                BadgePicture(urls: [b.thumb, b.image], size: Self.size)
                                    .frame(height: 44)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(L("バッジ: %@", b.name))
                        } else {
                            BadgeBlank(size: Self.size).accessibilityHidden(true)
                        }
                    }
                    if let choose {
                        Button(action: choose) {
                            Image(systemName: "rosette").font(.system(size: 16)).foregroundStyle(.secondary)
                                .frame(width: Self.size, height: Self.size)
                                .background(Circle().strokeBorder(Color(.separator), style: StrokeStyle(lineWidth: 1, dash: [3])))
                                .frame(height: 44)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(L("バッジを選ぶ"))
                    }
                }
                .padding(.horizontal, 16)
            }
            .frame(height: 44)
            .padding(.horizontal, -16) // scrolls to the screen edges
        }
    }
}

private struct BadgeBlank: View {
    let size: CGFloat
    var body: some View {
        RoundedRectangle(cornerRadius: size / 5).fill(Color(.tertiarySystemFill)).frame(width: size, height: size)
    }
}

/// A badge's picture, whole and with its transparent parts. The first address
/// that works is used; a quiet rosette stands in when none does.
struct BadgePicture: View {
    let urls: [String?]
    let size: CGFloat
    /// plays an animated picture (the row shows stills)
    var animated = false
    @State private var image: UIImage?
    @State private var failed = false
    @Environment(\.displayScale) private var scale

    var body: some View {
        let px = Int(size * scale)
        let list = urls.compactMap { $0 }.reduce(into: [String]()) { if !$0.contains($1) { $0.append($1) } }
        Group {
            if let img = image ?? list.lazy.compactMap({ ImageLoader.shared.cached($0, px: px, animated: animated, alpha: true) }).first {
                if img.images != nil {
                    AnimatedImage(image: img)
                } else {
                    Image(uiImage: img).resizable().scaledToFit()
                }
            } else {
                BadgeBlank(size: size).overlay {
                    if failed || list.isEmpty {
                        Image(systemName: "rosette").font(.system(size: size * 0.45)).foregroundStyle(.secondary)
                    }
                }
            }
        }
        .frame(width: size, height: size)
        .task(id: list) {
            image = nil
            failed = false
            for u in list {
                image = await ImageLoader.shared.image(u, px: px, animated: animated, few: true, alpha: true, patient: false)
                if image != nil || Task.isCancelled { return }
            }
            failed = true
        }
    }
}

/// One badge: large picture, name, description and who gave it.
struct BadgeSheet: View {
    let badge: ProfileBadge
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openProfile) private var openProfile

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(spacing: 14) {
                    BadgePicture(urls: [badge.image, badge.thumb], size: 200, animated: true)
                        .accessibilityHidden(true)
                    if !badge.name.isEmpty {
                        Text(badge.name).font(.title3.bold()).lineLimit(3).multilineTextAlignment(.center)
                            .accessibilityAddTraits(.isHeader)
                    }
                    if !badge.description.isEmpty {
                        Text(badge.description).font(.callout).foregroundStyle(.secondary).textSelection(.enabled)
                            .multilineTextAlignment(.center)
                    }
                    HStack(spacing: 8) {
                        Text(L("発行者")).font(.footnote).foregroundStyle(.secondary).fixedSize()
                        AuthorName(name: badge.issuerName, pubkey: badge.issuer, open: { pk in
                            // close this sheet first, then push the profile below it
                            dismiss()
                            DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { openProfile(pk) }
                        }) {
                            HStack(spacing: 6) {
                                RemoteImage(url: badge.issuerPicture, size: 24) { Theme.color(for: badge.issuer) }.clipShape(Circle())
                                Text(badge.issuerName).font(.subheadline).lineLimit(1).foregroundStyle(Theme.accent)
                            }
                        }
                    }
                    .padding(.top, 6)
                }
                .frame(maxWidth: .infinity)
                .padding(.horizontal, 24)
                .padding(.bottom, 24)
            }
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarTrailing) { Button(L("閉じる")) { dismiss() } } }
        }
        .presentationDetents([.medium, .large])
    }
}

extension ProfileBadge: Identifiable {}
