import SwiftUI

/// Four-bar "signal strength" for relay connections, top right of each tab.
/// Bars = share of target relays connected. Disconnected bars dim, and while
/// reconnecting the bars sweep like a phone searching for signal.
struct SignalButton: View {
    @EnvironmentObject var model: AppModel
    @State private var show = false
    @State private var info: ClusterInfo?

    var body: some View {
        Button { show = true } label: {
            SignalBars(level: level, connecting: connecting, ok: (info?.relays.isEmpty == false))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(L("リレー接続 %@/%@", connected, total))
        .onAppear { info = model.engine.clusterInfo() }
        .onCoreChange {
            let n = model.engine.clusterInfo()
            if n != info { info = n }
        }
        .sheet(isPresented: $show) {
            NavigationStack { RelayStatusSheet() }
                .presentationDetents([.medium, .large])
        }
    }

    private var targets: [RelayRow] { (info?.relays ?? []).filter { $0.role == "active" || $0.role == "fallback" } }
    private var total: Int { live.isEmpty ? targets.count : live.count }
    private var connected: Int { targets.filter { $0.state == "connected" }.count }
    private var connecting: Bool { targets.contains { $0.state == "connecting" } }
    /// relays that stopped retrying do not count against the bars
    private var live: [RelayRow] { targets.filter { $0.state != "gaveup" } }
    /// 0...4 bars
    private var level: Int {
        guard total > 0 else { return 0 }
        if connected == total { return 4 }
        if connected == 0 { return 0 }
        return max(1, Int((Double(connected) / Double(total) * 4).rounded(.down)))
    }
}

struct SignalBars: View {
    let level: Int
    let connecting: Bool
    let ok: Bool
    @State private var sweep = 0

    private let timer = Timer.publish(every: 0.35, on: .main, in: .common).autoconnect()

    var body: some View {
        HStack(alignment: .bottom, spacing: 2.5) {
            ForEach(0..<4) { i in
                RoundedRectangle(cornerRadius: 1.5)
                    .fill(color(i))
                    .frame(width: 4, height: CGFloat(6 + i * 4))
            }
        }
        .frame(width: 26, height: 22, alignment: .bottom)
        .padding(.bottom, 2)
        .animation(.easeInOut(duration: 0.25), value: level)
        .animation(.easeInOut(duration: 0.2), value: sweep)
        .onReceive(timer) { _ in if searching { sweep = (sweep + 1) % 5 } }
    }

    /// no relay connected yet but trying: animate like searching for signal
    private var searching: Bool { level == 0 && (connecting || !ok) }

    private func color(_ i: Int) -> Color {
        if searching { return i < sweep ? Theme.ok.opacity(0.55) : Color.secondary.opacity(0.25) }
        guard i < level else { return Color.secondary.opacity(0.25) }
        switch level {
        case 4: return Theme.ok
        case 3, 2: return Theme.zap
        default: return .red
        }
    }
}

/// Which relays we use and whether each one is connected.
struct RelayStatusSheet: View {
    @EnvironmentObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var unsent: UInt32 = 0
    @State private var info: ClusterInfo?

    var body: some View {
        List {
            if let info {
                Section {
                    HStack {
                        Text(info.usingCluster ? "◎ \(info.name)" : (info.status.contains("NIP-65") ? L("あなたのリレー（NIP-65）") : L("既定のリレー"))).font(.headline)
                        Spacer()
                        let t = info.relays.filter { $0.role == "active" || $0.role == "fallback" }
                        let lt = t.filter { $0.state != "gaveup" }
                        Text(L("%@/%@ 接続", lt.filter { $0.state == "connected" }.count, lt.count)).font(.subheadline.monospacedDigit()).foregroundStyle(.secondary)
                    }
                    Text(AppLanguage.coreMessage(info.status)).font(.footnote).foregroundStyle(.secondary)
                }
                Section("送受信に使うリレー") {
                    ForEach(info.relays.filter { ($0.role == "active" || $0.role == "fallback") && $0.state != "gaveup" }, id: \.url) { RelayRowView(r: $0) }
                }
                let gaveUp = info.relays.filter { ($0.role == "active" || $0.role == "fallback") && $0.state == "gaveup" }
                if !gaveUp.isEmpty {
                    Section {
                        ForEach(gaveUp, id: \.url) { RelayRowView(r: $0) }
                        Button("もう一度つなぐ") { model.engine.retryRelays() }
                    } header: {
                        Text("つながらないので休止中")
                    } footer: {
                        Text("3 回やり直してもつながらなかったリレーと、名前を引けなかったリレーです。アプリを開き直したときと 10 分ごとに、もう一度試します。つながったら、送れていなかった投稿をそのリレーにも送ります。")
                    }
                }
                let others = info.relays.filter { $0.role != "active" && $0.role != "fallback" }
                if !others.isEmpty {
                    Section("待機・対象外") {
                        ForEach(others, id: \.url) { RelayRowView(r: $0) }
                    }
                }
                if unsent > 0 {
                    Section { Label(L("送信待ち %@ 件（つながったら自動で送ります）", unsent), systemImage: "tray.and.arrow.up").font(.footnote) }
                }
                Section {
                    NavigationLink("リレーを編集") { RelayListEditor() }
                    NavigationLink("クラスタの設定") { ClusterView() }
                }
            }
        }
        .navigationTitle("リレー接続")
        .navigationBarTitleDisplayMode(.inline)
        .toolbar { ToolbarItem(placement: .topBarTrailing) { Button("閉じる") { dismiss() } } }
        .onAppear(perform: load)
        .onCoreChange { load() }
    }

    private func load() {
        let n = model.engine.clusterInfo()
        if n != info { info = n }
        let u = model.engine.unsentCount()
        if u != unsent { unsent = u }
    }
}
