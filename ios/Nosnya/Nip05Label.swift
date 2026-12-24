import SwiftUI

/// The mark beside a NIP-05 address. It only says whether the domain lists this
/// public key; nothing is shown while that is not known. The image is always there
/// (clear when there is nothing to say): inserted later, when the result arrives, it
/// was not drawn in the profile header's list cell.
struct Nip05Mark: View {
    let state: Nip05State
    var body: some View {
        Image(systemName: state == .mismatch ? "exclamationmark.triangle" : "checkmark.circle.fill")
            .foregroundStyle(state == .mismatch ? Theme.zap : Theme.ok)
            .opacity(known ? 1 : 0)
            .accessibilityHidden(!known)
            .accessibilityLabel(state == .mismatch ? L("このドメインはこの公開鍵を載せていません") : L("このドメインはこの公開鍵を載せています"))
    }

    private var known: Bool { state == .match || state == .mismatch }
}

/// A NIP-05 address with its mark (`_@domain` is shown as the domain).
struct Nip05Label: View {
    let address: String
    let state: Nip05State
    /// the profile screen: a matching address stands out from the grey lines around it
    var prominent = false
    var body: some View {
        HStack(spacing: 3) {
            Text(address.hasPrefix("_@") ? String(address.dropFirst(2)) : address)
                .foregroundStyle(color).lineLimit(1).truncationMode(.middle)
            Nip05Mark(state: state).imageScale(.small)
        }
        .accessibilityElement(children: .combine)
    }

    private var color: HierarchicalShapeStyle {
        switch state {
        case .match: prominent ? .primary : .secondary
        case .mismatch: .tertiary
        case .unchecked, .failed: .secondary
        }
    }
}

/// The NIP-05 field of the profile editor: checked once typing stops. The mark is
/// always looked up for the text in the field, so a late answer to an earlier text
/// never shows on a newer one.
struct Nip05Field: View {
    let engine: Engine
    @Binding var address: String
    @State private var state = Nip05State.unchecked
    var body: some View {
        HStack {
            TextField("NIP-05（name@example.com）", text: $address).keyboardType(.emailAddress).textInputAutocapitalization(.never).autocorrectionDisabled()
            Nip05Mark(state: state)
        }
        .onCoreChange { refresh() }
        .task(id: address) {
            refresh()
            guard (try? await Task.sleep(for: .milliseconds(800))) != nil else { return }
            engine.checkMyNip05(address: address)
        }
    }

    private func refresh() {
        let now = engine.myNip05State(address: address)
        if now != state { state = now }
    }
}
