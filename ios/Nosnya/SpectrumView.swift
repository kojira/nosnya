import SwiftUI

/// The song's levels in the chosen look. Tap plays or stops; a sideways swipe or the
/// menu at the top right changes the look. Stopped, it idles faintly at a low frame rate.
struct SpectrumView: View {
    let active: Bool
    let toggle: () -> Void
    @State private var effect = SpectrumEffect.saved
    @State private var scene = SpectrumScene()
    @Environment(\.colorScheme) private var scheme
    private let spectrum = SongPlayer.shared.spectrum

    var body: some View {
        // 30 fps while playing (also on ProMotion screens), 8 fps while idle
        SwiftUI.TimelineView(.animation(minimumInterval: active ? 1 / 30 : 1 / 8)) { context in
            let now = context.date.timeIntervalSinceReferenceDate
            let levels = active ? spectrum.levels(at: ProcessInfo.processInfo.systemUptime) : []
            let frame = scene.step(levels: levels, playing: active, effect: effect, now: now)
            let palette = SpectrumPalette(dark: scheme == .dark)
            Canvas { ctx, size in SpectrumDraw.draw(effect, frame, in: ctx, size: size, palette: palette) }
        }
        .background(Color(.secondarySystemBackground))
        .clipShape(RoundedRectangle(cornerRadius: 14))
        .contentShape(Rectangle())
        .onTapGesture(perform: toggle)
        .gesture(DragGesture(minimumDistance: 24).onEnded { drag in
            guard abs(drag.translation.width) > abs(drag.translation.height) else { return }
            choose(step: drag.translation.width < 0 ? 1 : -1)
        })
        .overlay(alignment: .topTrailing) { picker }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L("音の大きさの表示"))
    }

    private var picker: some View {
        Menu {
            Picker(L("エフェクト"), selection: Binding(get: { effect }, set: choose)) {
                ForEach(SpectrumEffect.allCases) { e in Label(e.name, systemImage: e.symbol).tag(e) }
            }
        } label: {
            Image(systemName: effect.symbol)
                .font(.system(size: 14, weight: .semibold))
                .foregroundStyle(.secondary)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .accessibilityLabel(L("エフェクト"))
        .accessibilityValue(effect.name)
    }

    private func choose(step: Int) {
        let all = SpectrumEffect.allCases, at = all.firstIndex(of: effect) ?? 0
        choose(all[(at + step + all.count) % all.count])
    }

    private func choose(_ e: SpectrumEffect) {
        withAnimation(.easeInOut(duration: 0.2)) { effect = e }
        SpectrumEffect.saved = e
    }
}
