import SwiftUI
import UIKit

struct JSONTarget: Identifiable, Hashable { let id: String }

/// Shows an event's raw JSON (as stored, signed): select any part with the
/// usual text selection, or copy everything with one tap.
struct EventJSONView: View {
    let id: String
    @EnvironmentObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var json: String?
    @State private var copied = false

    var body: some View {
        Group {
            if let json {
                SelectableText(text: json)
            } else {
                VStack(spacing: 8) { ProgressView(); Text("イベントを読み込み中").font(.footnote).foregroundStyle(.secondary) }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .navigationTitle("JSON")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .cancellationAction) { Button("閉じる") { dismiss() } }
            ToolbarItem(placement: .confirmationAction) {
                Button {
                    UIPasteboard.general.string = json
                    withAnimation { copied = true }
                    DispatchQueue.main.asyncAfter(deadline: .now() + 1.5) { withAnimation { copied = false } }
                } label: {
                    Label(copied ? L("コピーしました") : L("全文をコピー"), systemImage: copied ? "checkmark" : "doc.on.doc")
                        .labelStyle(.titleAndIcon)
                }
                .disabled(json == nil)
            }
        }
        .onAppear(perform: load)
        .onChange(of: model.tick) { _, _ in if json == nil { load() } }
    }

    private func load() {
        if json == nil {
            _ = model.engine.note(id: id)   // fetches it from relays if missing
            json = model.engine.eventJson(id: id)
        }
    }
}

/// Monospaced, selectable (drag handles, "Copy"), not editable. Lines do not
/// wrap: the text view is as wide as the longest line inside a scroll view.
private struct SelectableText: UIViewRepresentable {
    let text: String
    private static let font = UIFont.monospacedSystemFont(ofSize: 13, weight: .regular)

    func makeUIView(context: Context) -> UIScrollView {
        let sv = UIScrollView()
        sv.backgroundColor = .systemBackground
        sv.alwaysBounceVertical = true
        let tv = UITextView()
        tv.isEditable = false
        tv.isSelectable = true
        tv.isScrollEnabled = false
        tv.backgroundColor = .clear
        tv.font = Self.font
        tv.dataDetectorTypes = []
        tv.textContainerInset = UIEdgeInsets(top: 12, left: 10, bottom: 24, right: 10)
        tv.textContainer.lineFragmentPadding = 0
        tv.tag = 1
        sv.addSubview(tv)
        return sv
    }

    func updateUIView(_ sv: UIScrollView, context: Context) {
        guard let tv = sv.viewWithTag(1) as? UITextView else { return }
        if tv.text != text { tv.text = text }
        let attrs: [NSAttributedString.Key: Any] = [.font: Self.font]
        let longest = text.split(separator: "\n", omittingEmptySubsequences: false)
            .map { ($0 as NSString).size(withAttributes: attrs).width }.max() ?? 0
        let lines = CGFloat(text.split(separator: "\n", omittingEmptySubsequences: false).count)
        let w = max(sv.bounds.width, ceil(longest) + 24)
        let h = lines * Self.font.lineHeight + 40
        tv.frame = CGRect(x: 0, y: 0, width: w, height: h)
        sv.contentSize = CGSize(width: w, height: h)
    }
}
