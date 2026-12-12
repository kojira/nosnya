import SwiftUI

/// Yo history (nostr-yo convention): received and sent, newest first.
struct YoListView: View {
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.openProfile) private var openProfile
    @State private var tab = 0
    @State private var rows: [YoRow] = []

    var body: some View {
        List {
            Picker("", selection: $tab) {
                Text("届いた Yo").tag(0)
                Text("送った Yo").tag(1)
            }
            .pickerStyle(.segmented)
            .listRowBackground(Color.clear).listRowSeparator(.hidden)
            if rows.isEmpty {
                Text(tab == 0 ? L("まだ Yo は届いていません") : L("まだ Yo を送っていません"))
                    .font(.footnote).foregroundStyle(.secondary).listRowSeparator(.hidden)
            }
            ForEach(rows, id: \.id) { r in
                HStack(spacing: 10) {
                    RemoteImage(url: r.picture, size: 40) {
                        Theme.color(for: r.pubkey).overlay(Text(String(r.name.prefix(1))).font(.system(size: 16, weight: .bold)).foregroundStyle(.white))
                    }
                    .clipShape(Circle())
                    .onTapGesture { openProfile(r.pubkey) }
                    VStack(alignment: .leading, spacing: 2) {
                        Text(r.name).font(.system(size: settings.bodySize, weight: .bold)).lineLimit(1)
                        Text(TimeFormat.absolute(r.createdAt, settings: settings)).font(.caption.monospacedDigit()).foregroundStyle(.secondary)
                    }
                    Spacer()
                    YoButton(pubkey: r.pubkey, label: tab == 0 ? L("Yo! を返す") : L("もう一度 Yo!"))
                }
            }
        }
        .listStyle(.plain)
        .navigationTitle("Yo")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear { model.engine.openYos(); reload() }
        .onChange(of: tab) { _, _ in reload() }
        .onChange(of: model.tick) { _, _ in reload() }
    }

    private func reload() {
        let n = model.engine.yos(incoming: tab == 0, limit: 200)
        if n != rows { rows = n }
    }
}
