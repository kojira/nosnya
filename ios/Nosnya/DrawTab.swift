import SwiftUI

/// 🖌 tab: the drawing gallery (新着 / コラボ募集 / 自分) and the ＋ button
/// that starts a new drawing. The canvas comes in the next steps (spec:
/// docs/spec/drawing.html).
struct DrawTab: View {
    @EnvironmentObject var model: AppModel
    @State private var path = NavigationPath()
    @State private var section = 0
    @State private var starting = false

    var body: some View {
        NavigationStack(path: $path) {
            VStack(spacing: 0) {
                Picker("", selection: $section) {
                    Text("新着").tag(0)
                    Text("コラボ募集").tag(1)
                    Text("自分").tag(2)
                }
                .pickerStyle(.segmented)
                .padding(.horizontal, 14).padding(.vertical, 8)
                ScrollView {
                    VStack(spacing: 12) {
                        Image(systemName: "paintbrush.pointed").font(.system(size: 44)).foregroundStyle(Theme.accent)
                        Text("お絵描きは準備中です").font(.headline)
                        Text("右下の ＋ から、ベクターかドット絵を選んで描けるようになります。")
                            .font(.footnote).foregroundStyle(.secondary).multilineTextAlignment(.center)
                    }
                    .padding(.top, 80).padding(.horizontal, 30)
                }
            }
            .overlay(alignment: .bottomTrailing) {
                Button { starting = true } label: {
                    Image(systemName: "plus").font(.system(size: 24, weight: .bold)).foregroundStyle(.white)
                        .frame(width: 58, height: 58)
                        .background(Circle().fill(Theme.accent))
                        .shadow(color: Theme.accent.opacity(0.45), radius: 10, y: 4)
                }
                .padding(.trailing, 18).padding(.bottom, 18)
                .accessibilityLabel("新しい絵を描く")
            }
            .navigationTitle("お絵描き")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .topBarTrailing) { SignalButton() } }
            .sheet(isPresented: $starting) { NewDrawingSheet() }
            .onAppear { MemLog.shared.mark("draw") }
        }
    }
}

/// First choice for a new drawing: vector or pixel art, and the size.
struct NewDrawingSheet: View {
    @Environment(\.dismiss) private var dismiss
    @State private var pixel = false
    @State private var grid = 32

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    Picker("", selection: $pixel) {
                        Label("ベクター", systemImage: "scribble").tag(false)
                        Label("ドット絵", systemImage: "square.grid.3x3").tag(true)
                    }
                    .pickerStyle(.inline).labelsHidden()
                } header: { Text("描き方") }
                if pixel {
                    Section("マスの数") {
                        Picker("", selection: $grid) {
                            ForEach([16, 24, 32, 48, 64], id: \.self) { Text("\($0) × \($0)").tag($0) }
                        }
                        .pickerStyle(.inline).labelsHidden()
                    }
                }
                Section {
                    Text("キャンバスは次の版で使えるようになります。").font(.footnote).foregroundStyle(.secondary)
                }
            }
            .navigationTitle("新しい絵")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("やめる") { dismiss() } } }
        }
        .presentationDetents([.medium, .large])
    }
}
