import SwiftUI

/// Design v0.5 screen 10.
struct ClusterView: View {
    @EnvironmentObject var model: AppModel
    @State private var info: ClusterInfo?

    var body: some View {
        List {
            if let info {
                Section {
                    VStack(alignment: .leading, spacing: 6) {
                        HStack {
                            Text(info.name).font(.title3.bold())
                            if !info.switching {
                                Text(info.usingCluster ? L("使用中") : L("未使用")).font(.caption2.bold())
                                    .padding(.horizontal, 6).padding(.vertical, 2)
                                    .background(Capsule().fill(info.usingCluster ? Theme.accentBg : Color(.tertiarySystemFill)))
                                    .foregroundStyle(info.usingCluster ? Theme.accent : .secondary)
                            }
                        }
                        ClusterStatusText(info: info)
                    }
                }
                Section(info.usingCluster ? L("メンバー（空いている順・上から 3 台につなぐ）") : (info.enabled ? L("接続中のリレー") : L("接続中のリレー（リレーリスト）"))) {
                    ForEach(info.relays, id: \.url) { r in
                        RelayRowView(r: r)
                    }
                }
                Section("設定") {
                    Toggle("クラスタを使う", isOn: Binding(
                        get: { info.enabled },
                        set: { Settings.shared.useCluster = $0; model.engine.setClusterEnabled(enabled: $0); reload() }
                    ))
                    LabeledContent("つなぐ台数", value: "3")
                    LabeledContent("起点のリレー", value: URL(string: info.seed)?.host ?? info.seed)
                    Button("申告を読み直す") { model.engine.refreshCluster() }
                }
                Section {
                    Text("クラスタをオフにすると、あなたのリレーリスト（NIP-65）に登録されているリレーに、すべてつなぎます。リレーリストが無いときと、クラスタの申告が取れないときは既定のリレーを使います。つなぎ替えは load の差が 15 以上開いたときと、接続できなくなったときだけです。")
                        .font(.footnote).foregroundStyle(.secondary)
                }
            }
        }
        .navigationTitle("クラスタ")
        .navigationBarTitleDisplayMode(.inline)
        .onAppear(perform: reload)
        .onCoreChange { reload() }
        // VoiceOver: say what it became
        .onChange(of: info?.switching) { was, now in
            if was == true, now == false, let info { AccessibilityNotification.Announcement(AppLanguage.coreMessage(info.status)).post() }
        }
    }

    private func reload() { info = model.engine.clusterInfo() }
}

/// Which relays are in use and why, or that they are being replaced.
struct ClusterStatusText: View {
    let info: ClusterInfo
    var body: some View {
        if info.switching {
            HStack(spacing: 6) {
                ProgressView().controlSize(.small)
                Text("切り替え中")
            }
            .font(.footnote).foregroundStyle(.secondary)
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(L("切り替え中"))
        } else {
            Text(AppLanguage.coreMessage(info.status)).font(.footnote).foregroundStyle(.secondary)
        }
    }
}

struct RelayRowView: View {
    let r: RelayRow
    var body: some View {
        HStack(spacing: 10) {
            Circle().fill(dot).frame(width: 9, height: 9)
            VStack(alignment: .leading, spacing: 2) {
                Text(URL(string: r.url)?.host ?? r.url)
                Text(detail).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer()
            if let l = r.load {
                ProgressView(value: Double(l), total: 100).frame(width: 44).tint(l >= 80 ? Theme.zap : Theme.ok)
            }
            Text(label).font(.caption2.bold()).padding(.horizontal, 6).padding(.vertical, 3)
                .background(RoundedRectangle(cornerRadius: 6).fill(Color(.tertiarySystemFill)))
        }
    }

    private var dot: Color {
        switch r.state {
        case "connected": return Theme.ok
        case "connecting": return Theme.zap
        default: return r.role == "busy" ? Theme.zap : .gray
        }
    }
    private var label: String {
        switch r.role {
        case "active", "fallback": return r.state == "connected" ? L("接続中") : (r.state == "connecting" ? L("接続しています") : (r.state == "gaveup" ? L("休止中") : L("再接続待ち")))
        case "standby": return L("待機")
        case "busy": return L("控える")
        default: return L("対象外")
        }
    }
    private var detail: String {
        var parts: [String] = []
        if !r.note.isEmpty { parts.append(L(r.note)) }
        if let ms = r.connectMs { parts.append("\(ms)ms") }
        return parts.joined(separator: " · ")
    }
}
