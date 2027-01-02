import SwiftUI

/// The buttons of an opened post: their centres are equally far apart, the first icon
/// starts where the text does and the last one ends where the text does.
struct PostButtonRow: Layout {
    /// the area to press
    static let side: CGFloat = 44
    /// about the width of the icons at the ends
    static let icon: CGFloat = 20
    /// wide screens: the buttons stay together
    static let maxPitch: CGFloat = 80

    /// How many buttons one view of the row holds; it spreads them itself.
    struct Count: LayoutValueKey { static let defaultValue = 1 }

    /// From one centre to the next.
    static func pitch(width: CGFloat, count: Int) -> CGFloat {
        guard count > 1 else { return 0 }
        return max(0, min(maxPitch, (width - icon) / CGFloat(count - 1)))
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let count = subviews.reduce(0) { $0 + $1[Count.self] }
        return CGSize(width: proposal.width ?? Self.maxPitch * CGFloat(max(0, count - 1)) + Self.icon, height: Self.side)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let pitch = Self.pitch(width: bounds.width, count: subviews.reduce(0) { $0 + $1[Count.self] })
        var first = bounds.minX + Self.icon / 2
        for view in subviews {
            let more = pitch * CGFloat(view[Count.self] - 1)
            view.place(at: CGPoint(x: first + more / 2, y: bounds.midY), anchor: .center,
                       proposal: ProposedViewSize(width: more + min(Self.side, pitch), height: Self.side))
            first += more + pitch
        }
    }
}

private struct InPostButtonRowKey: EnvironmentKey { static let defaultValue = false }

extension EnvironmentValues {
    /// the buttons are in a `PostButtonRow`
    var inPostButtonRow: Bool {
        get { self[InPostButtonRowKey.self] }
        set { self[InPostButtonRowKey.self] = newValue }
    }
}

private struct PostButtonArea: ViewModifier {
    @Environment(\.inPostButtonRow) private var inRow

    func body(content: Content) -> some View {
        if inRow {
            content.frame(maxWidth: PostButtonRow.side).frame(height: PostButtonRow.side).contentShape(Rectangle())
        } else {
            content
        }
    }
}

extension View {
    /// The label of a post's button: in a `PostButtonRow` all of its place can be pressed.
    func postButtonArea() -> some View { modifier(PostButtonArea()) }
}
