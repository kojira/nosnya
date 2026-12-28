import UIKit

/// A list of hosted rows that change height by themselves (quotes, link cards and
/// pictures that load late, text that opens). UIKit asks a row for its new height
/// when the row says that its size changed, but not when it says so while the list
/// is being laid out: that is lost, and the row runs over the ones next to it. It
/// happens when what a row waits for is already here as the row is made. Such rows
/// (`RowCell`) are told again here.
class RowsCollectionView: UICollectionView {
    fileprivate private(set) var measuring = false
    /// ids of the events the row at an index shows (`ShownPosts`)
    var postsOfRow: ((Int) -> [String])? { didSet { ShownPosts.shared.add(self) } }

    override func layoutSubviews() {
        let outer = measuring
        measuring = true
        super.layoutSubviews()
        measuring = outer
        for case let cell as RowCell in visibleCells { cell.repeatLostSizeChange() }
    }
}

final class RowCell: UICollectionViewListCell {
    /// the size changed and the list has not asked for the new one yet
    private var sizeChanged = false
    /// a row that never settles must not keep the list busy
    private var repeats = 0
    private static let most = 3

    override func invalidateIntrinsicContentSize() {
        sizeChanged = true
        super.invalidateIntrinsicContentSize()
        // lost in other places too (while rows are put in): look again at the next layout
        if let list = superview as? RowsCollectionView, !list.measuring { list.setNeedsLayout() }
    }

    override func preferredLayoutAttributesFitting(_ attributes: UICollectionViewLayoutAttributes) -> UICollectionViewLayoutAttributes {
        // before measuring: a change that comes meanwhile counts
        sizeChanged = false
        return super.preferredLayoutAttributesFitting(attributes)
    }

    override func prepareForReuse() {
        super.prepareForReuse()
        repeats = 0
    }

    fileprivate func repeatLostSizeChange() {
        guard sizeChanged else { repeats = 0; return }
        guard repeats < Self.most else { return }
        repeats += 1
        UIView.performWithoutAnimation { super.invalidateIntrinsicContentSize() }
    }
}
