import CoreGraphics

/// The squares of `MediaGrid`, from the width it may use and the number of
/// pictures alone. No SwiftUI here (ios/MediaGridTests runs it on the Mac).
struct MediaGridLayout: Equatable {
    static let gap: CGFloat = 4
    /// two columns are never wider than one picture (240)
    private static let widestOfTwo: CGFloat = 118
    /// a column more once every square stays at least this wide
    private static let least: CGFloat = 130
    /// from this width on there are three columns
    private static let three: CGFloat = 278
    /// up to this many pictures are all shown
    private static let all = 10
    /// more than that: as many full rows as fit in this many squares
    private static let most = 12

    let columns: Int
    private let width: CGFloat
    let side: CGFloat
    /// squares shown; the last one counts the rest
    let shown: Int
    /// pictures without a square of their own
    let hidden: Int

    /// `width`: nil or infinite when the parent only asks what the grid would like.
    init(width: CGFloat?, count: Int) {
        let width = width.flatMap { $0.isFinite ? max(0, $0) : nil } ?? Self.widestOfTwo * 2 + Self.gap
        columns = width < Self.three ? 2 : max(3, Int((width + Self.gap) / (Self.least + Self.gap)))
        let even = max(0, (width - Self.gap * CGFloat(columns - 1)) / CGFloat(columns))
        side = columns == 2 ? min(Self.widestOfTwo, even) : even
        // the width as given, not added up again: rounding must not cost a column
        self.width = columns == 2 ? min(Self.widestOfTwo * 2 + Self.gap, width) : width
        shown = count <= Self.all ? count : min(count, max(1, Self.most / columns) * columns)
        hidden = count - shown
    }

    /// Laid out again in its own width, the grid is the same.
    var size: CGSize {
        let rows = (shown + columns - 1) / columns
        return CGSize(width: width,
                      height: side * CGFloat(rows) + Self.gap * CGFloat(max(0, rows - 1)))
    }

    /// The size pictures are loaded in, in points. Two steps only, so that the timeline
    /// and the post's own screen share one file on most iPhones.
    var pictureSide: CGFloat { side <= 120 ? 120 : 176 }
}
