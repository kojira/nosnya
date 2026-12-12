import SwiftUI
import UIKit

/// SwiftUI tabItem renders a native tab, not a gesture-bearing SwiftUI view.
/// Observe touches at its window, accepting only the timeline button's frame.
struct TimelineTabPress: UIViewRepresentable {
    @Binding var holding: Bool
    let toggle: () -> Void

    func makeUIView(context: Context) -> Anchor { Anchor() }
    func updateUIView(_ view: Anchor, context: Context) {
        view.holding = $holding
        view.toggle = toggle
    }

    final class Anchor: UIView, UIGestureRecognizerDelegate {
        var holding: Binding<Bool>?
        var toggle: (() -> Void)?
        private lazy var press: UILongPressGestureRecognizer = {
            let gesture = UILongPressGestureRecognizer(target: self, action: #selector(hold))
            gesture.delegate = self
            gesture.cancelsTouchesInView = true
            return gesture
        }()

        override func didMoveToWindow() {
            super.didMoveToWindow()
            press.view?.removeGestureRecognizer(press)
            window?.addGestureRecognizer(press)
        }

        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
            var view = touch.view
            var button: UIControl?
            while let current = view {
                if let bar = current as? UITabBar, let items = bar.items, items.count > 1,
                   let button, let container = button.superview {
                    // The system can inset or float the tab bar. Use the actual buttons,
                    // not fixed screen fractions or private UIKit class names.
                    let buttons = container.subviews.compactMap { $0 as? UIControl }
                        .filter { !$0.isHidden }.sorted { $0.frame.midX < $1.frame.midX }
                    guard buttons.count == items.count else { return false }
                    let rtl = bar.effectiveUserInterfaceLayoutDirection == .rightToLeft
                    return buttons[rtl ? buttons.count - 2 : 1] === button
                }
                if let control = current as? UIControl { button = control }
                view = current.superview
            }
            return false
        }

        // The system also recognizes a stationary press for tab-bar scrubbing on iOS 26.
        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                               shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer) -> Bool {
            true
        }

        @objc private func hold() {
            switch press.state {
            case .began:
                holding?.wrappedValue = true
                toggle?()
            case .ended, .cancelled:
                // Native tab selection can arrive on the same touch-up, even when
                // cancelsTouchesInView is enabled. Ignore it through this event only.
                DispatchQueue.main.async { [holding] in holding?.wrappedValue = false }
            default: break
            }
        }
    }
}
