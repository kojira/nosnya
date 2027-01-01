import UIKit

/// Container for a scrolling list. When the visible part gets shorter (the
/// keyboard comes up, or the composer grows), the content scrolls up by the same
/// amount, so what was at the bottom stays visible instead of going behind the
/// keyboard. SwiftUI may shrink the frame or only raise the bottom safe area,
/// so both are watched.
///
/// It also keeps the list pinned to the bottom when rows grow after they were
/// laid out (link cards, images, quotes arriving late): if the user was at the
/// bottom, they stay at the bottom.
final class KeepBottomContainer: UIView {
    weak var scrollView: UIScrollView? {
        didSet {
            sizeWatch = scrollView?.observe(\.contentSize, options: [.old, .new]) { [weak self] sv, ch in
                guard let old = ch.oldValue, let new = ch.newValue, new.height > old.height + 0.5 else { return }
                DispatchQueue.main.async { self?.contentGrew() }
            }
        }
    }
    private var sizeWatch: NSKeyValueObservation?
    /// the user is at the bottom (set by user scrolling, not by content changes)
    private var pinned = true
    private var lastVisible: CGFloat = 0
    /// distance from the bottom of the content at the last layout
    private var lastGap: CGFloat = 0

    private var visibleHeight: CGFloat {
        guard let sv = scrollView else { return bounds.height }
        return sv.bounds.height - sv.adjustedContentInset.top - sv.adjustedContentInset.bottom
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        follow()
    }

    override func safeAreaInsetsDidChange() {
        super.safeAreaInsetsDidChange()
        scrollView?.layoutIfNeeded()
        follow()
    }

    private func follow() {
        guard let sv = scrollView else { return }
        let v = visibleHeight
        let maxY = max(-sv.adjustedContentInset.top, sv.contentSize.height - sv.bounds.height + sv.adjustedContentInset.bottom)
        defer {
            lastVisible = v
            lastGap = maxY - sv.contentOffset.y
        }
        guard lastVisible > 0, v < lastVisible - 0.5 else { return }
        if lastGap < 40 {
            // was at the bottom: stay at the bottom
            sv.contentOffset.y = maxY
        } else {
            let y = min(sv.contentOffset.y + (lastVisible - v), maxY)
            if y > sv.contentOffset.y { sv.contentOffset.y = y }
        }
    }

    /// call after the scroll view scrolls (keeps the bottom gap current)
    func scrolled() {
        guard let sv = scrollView else { return }
        let maxY = max(-sv.adjustedContentInset.top, sv.contentSize.height - sv.bounds.height + sv.adjustedContentInset.bottom)
        lastGap = maxY - sv.contentOffset.y
        // only the user's own scrolling decides whether we stay pinned
        if sv.isTracking || sv.isDragging || sv.isDecelerating { pinned = lastGap < 40 }
    }

    /// rows got taller after layout: stay at the bottom if the user was there
    private func contentGrew() {
        guard pinned, let sv = scrollView, !sv.isTracking, !sv.isDragging, !sv.isDecelerating else { return }
        let maxY = max(-sv.adjustedContentInset.top, sv.contentSize.height - sv.bounds.height + sv.adjustedContentInset.bottom)
        if maxY - sv.contentOffset.y > 0.5 { sv.contentOffset.y = maxY }
        lastGap = 0
    }

    /// the app scrolled to the latest itself (jump button, new post)
    func pinToBottom() { pinned = true }

    /// rows were added below, but the list does not follow the latest
    func unpin() { pinned = false }
}

extension UICollectionViewCompositionalLayout {
    /// A list whose header / footer scrolls with the rows. A plain list pins
    /// them to the visible edge; scrolling up into rows that are not measured
    /// yet (estimated heights, late link cards) then makes the collection view
    /// put the offset back on every layout, so the list shakes and stops.
    static func unpinnedList(using cfg: UICollectionLayoutListConfiguration) -> UICollectionViewCompositionalLayout {
        UICollectionViewCompositionalLayout { _, env in
            let section = NSCollectionLayoutSection.list(using: cfg, layoutEnvironment: env)
            section.boundarySupplementaryItems.forEach { $0.pinToVisibleBounds = false }
            return section
        }
    }
}

extension UIScrollView {
    /// a finger is on the list, or it is still gliding after one
    var userScrolling: Bool { isTracking || isDragging || isDecelerating }

    /// The row on screen moved by `dy` in the content (rows above it were
    /// added or changed height): shift by the same amount. Only the shift is
    /// added, so scrolling done meanwhile (by a finger) is kept, not undone.
    func keepAnchor(movedBy dy: CGFloat) {
        guard abs(dy) > 0.25 else { return }
        contentOffset.y += dy
    }
}

extension UICollectionView {
    /// scrollToItem that never raises: checks the index path against what the
    /// collection view has right now (the data may have changed since the call
    /// was scheduled, e.g. in DispatchQueue.main.async).
    func safeScrollToItem(at ip: IndexPath, at pos: UICollectionView.ScrollPosition, animated: Bool) {
        guard ip.section >= 0, ip.section < numberOfSections, ip.item >= 0, ip.item < numberOfItems(inSection: ip.section) else { return }
        scrollToItem(at: ip, at: pos, animated: animated)
    }

    /// The row to hold still while the rows of `ids` change to those `kept`, and how far
    /// below the top edge it is: the first one on screen that stays, or when none of
    /// them does (all muted) the nearest one, in place of the first.
    func rowToHold(of ids: [String], kept: Set<String>) -> (id: String, y: CGFloat)? {
        let top = contentOffset.y + adjustedContentInset.top
        let shown = indexPathsForVisibleItems.sorted().filter {
            $0.item < ids.count && (layoutAttributesForItem(at: $0)?.frame.maxY ?? 0) > top
        }
        guard let first = shown.first, let start = layoutAttributesForItem(at: first)?.frame.minY else { return nil }
        if let ip = shown.first(where: { kept.contains(ids[$0.item]) }), let a = layoutAttributesForItem(at: ip) {
            return (ids[ip.item], a.frame.minY - contentOffset.y)
        }
        guard let near = ids[first.item...].first(where: kept.contains) ?? ids[..<first.item].last(where: kept.contains) else { return nil }
        return (near, max(start, top) - contentOffset.y)
    }

    /// Put row `i` back at `y` below the top edge. The list may have shifted itself, and
    /// rows get their real heights only once laid out: settles in a few rounds.
    func holdRow(_ i: Int, at y: CGFloat) {
        for _ in 0..<6 {
            layoutIfNeeded()
            guard i < numberOfItems(inSection: 0), let a = layoutAttributesForItem(at: IndexPath(item: i, section: 0)) else { return }
            let end = contentSize.height - bounds.height + adjustedContentInset.bottom
            let wanted = max(-adjustedContentInset.top, min(a.frame.minY - y, end))
            guard abs(wanted - contentOffset.y) > 0.25 else { return }
            contentOffset.y = wanted
        }
    }

    /// After reconfiguring rows: a hosted cell whose height changed gets its new
    /// size, but SwiftUI may leave the added part (reaction chips) undrawn until
    /// something else updates the cell. Lay the visible cells out once more.
    func layoutVisibleCellsAgain() {
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            for c in self.visibleCells { c.contentView.setNeedsLayout(); c.setNeedsLayout() }
        }
    }

    /// Scroll to the last item of section 0, if there is one.
    func scrollToLastItem(animated: Bool) {
        (superview as? KeepBottomContainer)?.pinToBottom()
        guard numberOfSections > 0 else { return }
        let n = numberOfItems(inSection: 0)
        guard n > 0 else { return }
        scrollToItem(at: IndexPath(item: n - 1, section: 0), at: .bottom, animated: animated)
    }
}
