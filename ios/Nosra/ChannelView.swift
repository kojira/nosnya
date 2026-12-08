import SwiftUI
import UIKit

struct ChannelView: View {
    let channelId: String
    let name: String
    var picture: String? = nil
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var messages: [Message42] = []
    @State private var text = ""
    @State private var sentTo: [String] = []
    @State private var error: String?
    @State private var replyTo: Message42?

    var body: some View {
        VStack(spacing: 0) {
            MessageList(messages: messages, settings: settings, onReply: { replyTo = $0 })
            composer
        }
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .principal) {
                HStack(spacing: 8) {
                    RemoteImage(url: picture, size: 28) {
                        Theme.color(for: channelId).opacity(0.22)
                            .overlay(Text(String(name.prefix(1))).font(.system(size: 13, weight: .bold)).foregroundStyle(Theme.color(for: channelId)))
                    }
                    .clipShape(RoundedRectangle(cornerRadius: 8))
                    Text(name).font(.headline).lineLimit(1)
                }
            }
        }
        .toolbar(.hidden, for: .tabBar)
        .onAppear {
            model.engine.openChannel(channelId: channelId)
            reload()
        }
        .onDisappear { model.engine.closeChannel(channelId: channelId) }
        .onChange(of: model.tick) { _, _ in reload() }
    }

    private var composer: some View {
        VStack(spacing: 6) {
            ClusterChip()
            if let r = replyTo {
                HStack {
                    Rectangle().fill(Theme.accent).frame(width: 3)
                    Text("\(r.author): \(r.content)").font(.footnote).foregroundStyle(.secondary).lineLimit(1)
                    Spacer()
                    Button { replyTo = nil } label: { Image(systemName: "xmark.circle.fill") }.foregroundStyle(.secondary)
                }
                .frame(height: 22).padding(.horizontal, 14)
            }
            HStack(alignment: .bottom, spacing: 8) {
                TextField(model.npub == nil ? "投稿するには「自分」で鍵を設定" : "\(name) へメッセージ", text: $text, axis: .vertical)
                    .lineLimit(1...5)
                    .font(.system(size: settings.bodySize))
                    .padding(.horizontal, 14).padding(.vertical, 9)
                    .background(Capsule().fill(Color(.tertiarySystemFill)))
                    .disabled(model.npub == nil)
                Button(action: send) {
                    Image(systemName: "arrow.up").font(.system(size: 17, weight: .bold)).foregroundStyle(.white)
                        .frame(width: 38, height: 38).background(Circle().fill(Theme.accent))
                }
                .disabled(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || model.npub == nil)
            }
            .padding(.horizontal, 10)
            if let e = error { Text(e).font(.caption).foregroundStyle(.red) }
        }
        .padding(.top, 6).padding(.bottom, 8)
        .background(.bar)
    }

    private func send() {
        let body = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !body.isEmpty else { return }
        do {
            sentTo = try model.engine.postMessage(channelId: channelId, content: body, replyTo: replyTo?.id)
            text = ""
            replyTo = nil
            error = sentTo.isEmpty ? "接続中のリレーがないため、まだ送れていません" : nil
        } catch {
            self.error = "\(error)"
        }
    }

    @State private var version = ""

    private func reload() {
        // cheap check first; only copy messages across the FFI when something changed
        let v = model.engine.channelVersion(channelId: channelId, limit: 200)
        guard v != version else { return }
        version = v
        messages = model.engine.messages(channelId: channelId, limit: 200, before: nil)
    }
}

/// "◎ jp-cluster  空いている 3 台に送信（r・x・n）" (design v0.5)
struct ClusterChip: View {
    @EnvironmentObject var model: AppModel
    @State private var info: ClusterInfo?

    var body: some View {
        Group {
            if let info { chip(info) }
        }
        .onAppear { info = model.engine.clusterInfo() }
        .onChange(of: model.tick) { _, _ in
            let n = model.engine.clusterInfo()
            if n != info { info = n }
        }
    }

    @ViewBuilder private func chip(_ info: ClusterInfo) -> some View {
        let active = info.relays.filter { $0.role == "active" || $0.role == "fallback" }
        let hosts = active.map { URL(string: $0.url)?.host?.split(separator: ".").first.map(String.init) ?? $0.url }
        HStack(spacing: 6) {
            Text(info.usingCluster ? "◎ \(info.name)" : "○ 既定のリレー")
                .font(.system(size: 12, weight: .bold))
                .padding(.horizontal, 9).padding(.vertical, 3)
                .background(Capsule().fill(info.usingCluster ? Theme.accentBg : Color(.tertiarySystemFill)))
                .foregroundStyle(info.usingCluster ? Theme.accent : .secondary)
            Text("\(info.usingCluster ? "空いている " : "")\(active.count) 台に送信（\(hosts.joined(separator: "・"))）")
                .font(.system(size: 12)).foregroundStyle(.secondary).lineLimit(1)
            Spacer()
        }
        .padding(.horizontal, 14)
    }
}

/// UICollectionView-backed list: only visible cells exist; diffable updates.
struct MessageList: UIViewRepresentable {
    let messages: [Message42]
    let settings: Settings
    let onReply: (Message42) -> Void

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> UICollectionView {
        var cfg = UICollectionLayoutListConfiguration(appearance: .plain)
        cfg.showsSeparators = false
        cfg.backgroundColor = .systemBackground
        let layout = UICollectionViewCompositionalLayout.list(using: cfg)
        let cv = UICollectionView(frame: .zero, collectionViewLayout: layout)
        if UserDefaults.standard.bool(forKey: "autoScrollBench") {
            // measurement hook: scroll to the top and back a few times
            DispatchQueue.main.asyncAfter(deadline: .now() + 8) {
                var n = 0
                Timer.scheduledTimer(withTimeInterval: 0.05, repeats: true) { t in
                    let maxY = max(0, cv.contentSize.height - cv.bounds.height)
                    let phase = n / 80
                    let k = CGFloat(n % 80) / 79
                    cv.contentOffset.y = phase % 2 == 0 ? maxY * (1 - k) : maxY * k
                    n += 1
                    if n > 80 * 6 { t.invalidate() }
                }
            }
        }
        cv.keyboardDismissMode = .interactive
        cv.delegate = context.coordinator
        let reg = UICollectionView.CellRegistration<UICollectionViewListCell, String> { cell, _, id in
            guard let c = context.coordinator.rows[id] else { return }
            cell.contentConfiguration = UIHostingConfiguration {
                MessageRow(m: c.message, showHeader: c.showHeader, settings: context.coordinator.settings ?? Settings.shared)
            }
            .margins(.vertical, c.showHeader ? 5 : 1)
            cell.backgroundConfiguration = .clear()
        }
        context.coordinator.dataSource = UICollectionViewDiffableDataSource<Int, String>(collectionView: cv) { cv, ip, id in
            cv.dequeueConfiguredReusableCell(using: reg, for: ip, item: id)
        }
        return cv
    }

    func updateUIView(_ cv: UICollectionView, context: Context) {
        let co = context.coordinator
        co.settings = settings
        co.onReply = onReply
        var rows: [String: Coordinator.Row] = [:]
        var prev: Message42?
        for m in messages {
            let grouped = prev.map { $0.pubkey == m.pubkey && m.createdAt - $0.createdAt < 300 && m.replyTo == nil } ?? false
            rows[m.id] = .init(message: m, showHeader: !grouped)
            prev = m
        }
        let ids = messages.map(\.id)
        guard ids != co.ids || co.fontStep != settings.fontStep else { return }
        let atBottom = cv.contentOffset.y + cv.bounds.height >= cv.contentSize.height - 80
        let first = co.ids.isEmpty
        let changedLayout = co.fontStep != settings.fontStep
        co.rows = rows
        co.ids = ids
        co.fontStep = settings.fontStep
        var snap = NSDiffableDataSourceSnapshot<Int, String>()
        snap.appendSections([0])
        snap.appendItems(ids)
        if changedLayout { snap.reconfigureItems(ids) }
        co.dataSource?.apply(snap, animatingDifferences: !first) {
            guard (first || atBottom), !ids.isEmpty else { return }
            // self-sizing cells settle over a few layout passes; pin to the bottom after each
            let last = IndexPath(item: ids.count - 1, section: 0)
            cv.layoutIfNeeded()
            cv.scrollToItem(at: last, at: .bottom, animated: false)
            DispatchQueue.main.async {
                cv.layoutIfNeeded()
                cv.scrollToItem(at: last, at: .bottom, animated: !first)
            }
        }
    }

    final class Coordinator: NSObject, UICollectionViewDelegate {
        struct Row { let message: Message42; let showHeader: Bool }
        var dataSource: UICollectionViewDiffableDataSource<Int, String>?
        var rows: [String: Row] = [:]
        var ids: [String] = []
        var fontStep = -1
        var settings: Settings?
        var onReply: ((Message42) -> Void)?

        func collectionView(_ cv: UICollectionView, contextMenuConfigurationForItemsAt indexPaths: [IndexPath], point: CGPoint) -> UIContextMenuConfiguration? {
            guard let ip = indexPaths.first, ip.item < ids.count, let row = rows[ids[ip.item]] else { return nil }
            return UIContextMenuConfiguration(actionProvider: { _ in
                UIMenu(children: [
                    UIAction(title: "返信", image: UIImage(systemName: "arrowshape.turn.up.left")) { [weak self] _ in self?.onReply?(row.message) },
                    UIAction(title: "コピー", image: UIImage(systemName: "doc.on.doc")) { _ in UIPasteboard.general.string = row.message.content },
                ])
            })
        }
    }
}

struct MessageRow: View {
    let m: Message42
    let showHeader: Bool
    let settings: Settings

    var body: some View {
        HStack(alignment: .bottom, spacing: 8) {
            if m.mine { Spacer(minLength: 50) }
            if !m.mine {
                if showHeader {
                    RemoteImage(url: m.picture, size: 30) {
                        Theme.color(for: m.pubkey)
                            .overlay(Text(String(m.author.prefix(1))).font(.system(size: 13, weight: .bold)).foregroundStyle(.white))
                    }
                    .clipShape(Circle())
                } else {
                    Color.clear.frame(width: 30, height: 1)
                }
            }
            VStack(alignment: .leading, spacing: 2) {
                if showHeader && !m.mine {
                    HStack(spacing: 6) {
                        Text(m.author).font(.system(size: 12, weight: .bold)).foregroundStyle(Theme.color(for: m.pubkey)).lineLimit(1)
                        Text(TimeFormat.string(m.createdAt, settings: settings)).font(.system(size: 11).monospacedDigit()).foregroundStyle(.secondary)
                    }
                }
                Text(m.content)
                    .font(.system(size: settings.bodySize))
                    .foregroundStyle(m.mine ? .white : .primary)
                    .textSelection(.enabled)
            }
            .padding(.horizontal, 12).padding(.vertical, 8)
            .background(RoundedRectangle(cornerRadius: 18).fill(m.mine ? Theme.mine : Theme.bubble))
            if !m.mine { Spacer(minLength: 40) }
        }
    }
}
