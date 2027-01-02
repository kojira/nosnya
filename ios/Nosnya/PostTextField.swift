import SwiftUI
import UIKit

/// The text field of a composer with an attachment tray. Pasting (long press or ⌘V)
/// images attaches them as if picked with the photo button.
struct PostTextField: View {
    let placeholder: String
    @Binding var text: String
    @Binding var focused: Bool
    @ObservedObject var tray: AttachmentTray
    /// nil: the body text style, following Dynamic Type
    var fontSize: CGFloat?
    let lines: ClosedRange<Int>
    var cursor: TextCursor?
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings

    var body: some View {
        ImagePasteField(placeholder: placeholder, text: $text, focused: $focused, fontSize: fontSize, lines: lines, tint: UIColor(Theme.accent),
                        takesImages: tray.canAdd(as: model), cursor: cursor) { tray.add(pasted: $0, engine: model.engine, settings: settings) }
    }
}

/// Where the cursor of a post's text field is, for the buttons next to the field.
@MainActor
final class TextCursor {
    fileprivate(set) weak var view: ImagePasteTextView?
    /// a kana conversion is under way
    var isConverting: Bool { view?.markedTextRange != nil }
    func holds(_ piece: String) -> Bool { view?.text.contains(piece) ?? false }

    /// Adds what `piece` makes of the text to its end; the cursor and a selection stay.
    func append(_ piece: (String) -> String) {
        guard let v = view else { return }
        let new = piece(v.text)
        guard !new.isEmpty else { return }
        let selected = v.selectedRange
        v.text += new
        v.selectedRange = selected
        v.delegate?.textViewDidChange?(v)
    }

    /// Puts in what `piece` makes of the text before and after the cursor. A selection
    /// stays and the piece goes after it, unless it is to be replaced.
    func insert(replacing: Bool = false, _ piece: (String, String) -> String) {
        guard let v = view else { return }
        v.unmarkText()   // a kana conversion under way ends as it is
        let text = v.text as NSString
        let end = NSMaxRange(v.selectedRange)
        let start = replacing ? v.selectedRange.location : end
        let new = piece(text.substring(to: start), text.substring(from: end))
        v.text = text.replacingCharacters(in: NSRange(location: start, length: end - start), with: new)
        v.selectedRange = NSRange(location: start + (new as NSString).length, length: 0)
        v.delegate?.textViewDidChange?(v)
    }
}

extension TextCursor {
    /// Deletes the selection, else what `shortened` takes off the text before the cursor.
    func delete(_ shortened: (String) -> String) {
        guard let v = view else { return }
        v.unmarkText()
        let at = v.selectedRange
        let before = (v.text as NSString).substring(to: at.location)
        let kept = at.length > 0 ? before : shortened(before)
        v.text = kept + (v.text as NSString).substring(from: NSMaxRange(at))
        v.selectedRange = NSRange(location: (kept as NSString).length, length: 0)
        v.delegate?.textViewDidChange?(v)
    }
}

/// A growing multi-line text field like SwiftUI's TextField(axis: .vertical), which
/// offers no Paste when the clipboard has only an image and cannot be told to.
struct ImagePasteField: UIViewRepresentable {
    let placeholder: String
    @Binding var text: String
    @Binding var focused: Bool
    var fontSize: CGFloat?
    let lines: ClosedRange<Int>
    let tint: UIColor
    /// images can be attached now (otherwise only text is pasted)
    let takesImages: Bool
    var cursor: TextCursor?
    /// the return key puts the keyboard away: for text that is one line in the end
    var returnEnds = false
    let onImages: ([NSItemProvider]) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> ImagePasteTextView {
        let v = ImagePasteTextView()
        v.delegate = context.coordinator
        v.onWindow = { [weak c = context.coordinator, weak v] in if let v { c?.applyFocus(v) } }
        return v
    }

    func updateUIView(_ v: ImagePasteTextView, context: Context) {
        let c = context.coordinator
        c.field = self
        cursor?.view = v
        v.tintColor = tint
        v.setFont(size: fontSize)
        v.placeholder.text = placeholder
        v.returnKeyType = returnEnds ? .done : .default
        v.takesImages = takesImages
        v.onImages = onImages
        // typing already updated the binding; setting the same text again would end a kana conversion
        if v.text != text { v.text = text }
        v.placeholder.isHidden = !v.text.isEmpty
        let enabled = context.environment.isEnabled
        c.enabled = enabled
        // after this update: a field that stops being editable gives up the keyboard, which
        // changes SwiftUI state; within the update that can start the next one without end
        if v.isEditable != enabled {
            DispatchQueue.main.async { [weak c, weak v] in if let v { c?.applyEnabled(v) } }
        }
        // after this update: taking or leaving focus changes SwiftUI state
        if focused != v.isFirstResponder || (!enabled && v.isFirstResponder) {
            DispatchQueue.main.async { [weak c, weak v] in if let v { c?.applyFocus(v) } }
        }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView v: ImagePasteTextView, context: Context) -> CGSize? {
        guard let width = proposal.width, width > 0, width.isFinite else { return nil }
        return CGSize(width: width, height: v.height(width: width, lines: lines))
    }

    @MainActor
    final class Coordinator: NSObject, UITextViewDelegate {
        var field: ImagePasteField
        var enabled = true
        init(_ field: ImagePasteField) { self.field = field }

        func applyEnabled(_ v: ImagePasteTextView) {
            guard v.isEditable != enabled else { return }
            v.isEditable = enabled
            v.isSelectable = enabled
            v.isUserInteractionEnabled = enabled
        }

        func applyFocus(_ v: ImagePasteTextView) {
            guard v.window != nil else { return }   // again once it is on screen
            if field.focused, v.isEditable {
                if !v.isFirstResponder { v.becomeFirstResponder() }
            } else {
                if v.isFirstResponder { v.resignFirstResponder() }
                if field.focused { field.focused = false }
            }
        }

        func textViewDidChange(_ v: UITextView) {
            (v as? ImagePasteTextView)?.placeholder.isHidden = !v.text.isEmpty
            if field.text != v.text { field.text = v.text }
        }
        func textView(_ v: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
            guard field.returnEnds, text == "\n" else { return true }
            v.resignFirstResponder()
            return false
        }
        func textViewDidBeginEditing(_ v: UITextView) { if !field.focused { field.focused = true } }
        func textViewDidEndEditing(_ v: UITextView) { if field.focused { field.focused = false } }
    }
}

final class ImagePasteTextView: UITextView {
    let placeholder = UILabel()
    var takesImages = false
    var onImages: ([NSItemProvider]) -> Void = { _ in }
    var onWindow: () -> Void = {}
    private var fontSize: CGFloat??

    init() {
        super.init(frame: .zero, textContainer: nil)
        backgroundColor = .clear
        textContainerInset = .zero
        textContainer.lineFragmentPadding = 0
        textColor = .label
        // the height follows the text, not the other way round
        setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        placeholder.textColor = .placeholderText
        placeholder.numberOfLines = 0
        placeholder.isAccessibilityElement = false
        addSubview(placeholder)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    func setFont(size: CGFloat?) {
        guard fontSize != .some(size) else { return }
        fontSize = .some(size)
        let f = size.map { UIFont.systemFont(ofSize: $0) } ?? .preferredFont(forTextStyle: .body)
        for v in [self, placeholder] as [UIContentSizeCategoryAdjusting] { v.adjustsFontForContentSizeCategory = size == nil }
        font = f
        placeholder.font = f
    }

    func height(width: CGFloat, lines: ClosedRange<Int>) -> CGFloat {
        let line = font?.lineHeight ?? 0
        let fit = CGSize(width: width, height: .greatestFiniteMagnitude)
        let needed = text.isEmpty ? placeholder.sizeThatFits(fit).height : sizeThatFits(fit).height
        return min(max(needed, line * CGFloat(lines.lowerBound)), line * CGFloat(lines.upperBound)).rounded(.up)
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        let h = placeholder.sizeThatFits(CGSize(width: bounds.width, height: .greatestFiniteMagnitude)).height
        placeholder.frame = CGRect(x: 0, y: 0, width: bounds.width, height: min(h, max(bounds.height, 0)))
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        if window != nil { onWindow() }
    }

    /// An empty field reads its placeholder, as SwiftUI's does.
    override var accessibilityValue: String? {
        get { text.isEmpty ? placeholder.text : super.accessibilityValue }
        set { super.accessibilityValue = newValue }
    }

    /// Asks only which kinds are on the clipboard: its contents are read in `paste`
    /// alone, so the system has nothing to ask the user or to announce.
    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if action == #selector(paste(_:)), isEditable, takesImages, UIPasteboard.general.hasImages { return true }
        return super.canPerformAction(action, withSender: sender)
    }

    override func paste(_ sender: Any?) {
        let board = UIPasteboard.general
        guard takesImages, board.hasImages, !board.hasStrings || PastedImages.wins(over: board.strings ?? []) else { return super.paste(sender) }
        let images = board.itemProviders.filter { PastedImages.type(among: $0.registeredTypeIdentifiers) != nil }
        if images.isEmpty { super.paste(sender) } else { onImages(images) }
    }
}
