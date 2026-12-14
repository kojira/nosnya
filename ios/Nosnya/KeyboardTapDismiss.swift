import SwiftUI
import UIKit

/// While the keyboard is up, a tap on a list only puts the keyboard away: the
/// row under the finger (open, react, link, profile) does not see that tap.
/// With the keyboard down the recognizer never takes a touch, and drags always
/// go on to the scroll view (scrolling still dismisses interactively).
final class KeyboardTapDismiss: NSObject, UIGestureRecognizerDelegate {
    /// keyboard on screen (tracked app-wide from the keyboard notifications)
    private(set) static var shown = false
    private static var observers: [NSObjectProtocol] = []
    private static var installed: [ObjectIdentifier: KeyboardTapDismiss] = [:]

    private weak var scrollView: UIScrollView?
    private let tap = UITapGestureRecognizer()

    /// Adds the dismissing tap to `scrollView` (once per scroll view).
    static func install(on scrollView: UIScrollView) {
        startObserving()
        let key = ObjectIdentifier(scrollView)
        if let old = installed[key], old.scrollView === scrollView { return }
        let d = KeyboardTapDismiss(scrollView)
        installed = installed.filter { $0.value.scrollView != nil }
        installed[key] = d
    }

    private init(_ scrollView: UIScrollView) {
        self.scrollView = scrollView
        super.init()
        tap.addTarget(self, action: #selector(tapped))
        tap.cancelsTouchesInView = true
        tap.delaysTouchesBegan = true
        tap.delegate = self
        scrollView.addGestureRecognizer(tap)
    }

    private static func startObserving() {
        guard observers.isEmpty else { return }
        let c = NotificationCenter.default
        observers = [
            c.addObserver(forName: UIResponder.keyboardDidShowNotification, object: nil, queue: .main) { _ in shown = true },
            c.addObserver(forName: UIResponder.keyboardWillHideNotification, object: nil, queue: .main) { _ in shown = false },
        ]
    }

    @objc private func tapped() {
        scrollView?.window?.endEditing(true)
    }

    func gestureRecognizer(_ g: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        Self.shown
    }

    /// Row buttons, taps and selection wait for this tap to fail; scrolling does not.
    func gestureRecognizer(_ g: UIGestureRecognizer, shouldBeRequiredToFailBy other: UIGestureRecognizer) -> Bool {
        Self.shown && !(other is UIPanGestureRecognizer) && other !== g
    }

    func gestureRecognizer(_ g: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool {
        false
    }
}

/// Put inside a SwiftUI ScrollView's content: installs KeyboardTapDismiss on
/// the UIScrollView that hosts it.
struct KeyboardTapDismissInstaller: UIViewRepresentable {
    func makeUIView(context: Context) -> Finder { Finder() }
    func updateUIView(_ view: Finder, context: Context) {}

    final class Finder: UIView {
        override init(frame: CGRect) {
            super.init(frame: frame)
            isUserInteractionEnabled = false
        }
        required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }
        override func didMoveToWindow() {
            super.didMoveToWindow()
            var v = superview
            while let s = v, !(s is UIScrollView) { v = s.superview }
            if let sv = v as? UIScrollView { KeyboardTapDismiss.install(on: sv) }
        }
    }
}
