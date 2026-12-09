import UIKit

/// Container for a scrolling list. When the visible part gets shorter (the
/// keyboard comes up, or the composer grows), the content scrolls up by the same
/// amount, so what was at the bottom stays visible instead of going behind the
/// keyboard. SwiftUI may shrink the frame or only raise the bottom safe area,
/// so both are watched.
final class KeepBottomContainer: UIView {
    weak var scrollView: UIScrollView?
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
    }
}
