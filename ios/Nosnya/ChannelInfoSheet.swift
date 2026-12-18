import SwiftUI
import UIKit

/// Channel details (NIP-28 kind 40 + newest kind 41) with its ids to copy or share.
/// Join / category / reports run ChannelView's own actions.
struct ChannelInfoSheet: View {
    let channelId: String
    let canAct: Bool
    /// the last result or error of an action (ChannelView's message line)
    let status: String?
    let onToggleJoin: () -> Void
    let onSetCategory: (String?) -> Void
    let onReportAdult: () -> Void
    let onReportIllegal: () -> Void
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openProfile) private var openProfile
    @State private var detail: ChannelDetail?
    @State private var copied: String?
    @State private var editing: ChannelDetail?

    var body: some View {
        NavigationStack {
            Group {
                if let d = detail { content(d) } else { ProgressView() }
            }
            .navigationTitle(L("チャンネルの詳細"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) { Button(L("閉じる")) { dismiss() } }
                // only the creator may publish a kind 41
                if canAct, let d = detail, d.creator == model.engine.myPubkey() {
                    ToolbarItem(placement: .topBarLeading) {
                        Button { editing = d } label: { Image(systemName: "pencil") }
                            .accessibilityLabel(L("チャンネルを編集"))
                    }
                }
            }
            .sheet(item: $editing, onDismiss: reload) { d in
                NewChannelView(engine: model.engine, editing: d, close: { editing = nil })
                    .environmentObject(model)
                    .environmentObject(settings)
                    .environment(\.locale, settings.language.locale)
            }
            .overlay(alignment: .bottom) {
                if let c = copied {
                    Text(L("%@ をコピーしました", c)).font(.footnote).padding(.horizontal, 14).padding(.vertical, 9)
                        .background(Capsule().fill(Color(.secondarySystemBackground)))
                        .overlay(Capsule().stroke(Color(.separator), lineWidth: 0.5))
                        .padding(.bottom, 12)
                        .transition(.move(edge: .bottom).combined(with: .opacity))
                        .task(id: c) { try? await Task.sleep(for: .seconds(2)); withAnimation { copied = nil } }
                }
            }
        }
        .onAppear(perform: reload)
        // not while the edit screen is open: it keeps the values it was opened with
        .onChange(of: model.tick) { _, _ in if editing == nil { reload() } }
    }

    private func reload() {
        let d = model.engine.channelDetail(channelId: channelId)
        if d != detail { detail = d }
    }

    @ViewBuilder private func content(_ d: ChannelDetail) -> some View {
        List {
            Section {
                VStack(spacing: 10) {
                    RemoteImage(url: d.picture.isEmpty ? nil : d.picture, size: 88) {
                        Theme.color(for: d.id).opacity(0.22)
                            .overlay(Text(String(d.name.prefix(1))).font(.system(size: 36, weight: .bold)).foregroundStyle(Theme.color(for: d.id)))
                    }
                    .clipShape(RoundedRectangle(cornerRadius: 20))
                    Text(d.name.isEmpty ? L("（名前なし）") : d.name).font(.title3.bold()).multilineTextAlignment(.center).textSelection(.enabled)
                    if d.nsfw || d.joined {
                        HStack(spacing: 6) {
                            if d.joined { badge(L("参加中"), systemImage: "checkmark.circle.fill", color: Theme.accent) }
                            if d.nsfw { badge(L("成人向け"), systemImage: "exclamationmark.triangle.fill", color: .orange) }
                        }
                    }
                    if !d.aboutSegments.isEmpty {
                        InlineText(segments: d.aboutSegments, fontSize: settings.bodySize - 1, foreground: .primary, linkColor: Theme.accent)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
                .frame(maxWidth: .infinity)
                .listRowSeparator(.hidden)
            }

            Section(L("情報")) {
                // not LabeledContent: it merges the row into one element and the name stops being a button
                HStack {
                    Text(L("作成者"))
                    Spacer()
                    AuthorName(name: d.creatorName, pubkey: d.creator, open: { pk in
                        // close this sheet first, then push the profile in the channel's stack
                        dismiss()
                        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { openProfile(pk) }
                    }) {
                        HStack(spacing: 6) {
                            RemoteImage(url: d.creatorPicture, size: 22) { Theme.color(for: d.creator).opacity(0.3) }.clipShape(Circle())
                            Text(d.creatorName).lineLimit(1).foregroundStyle(Theme.accent)
                        }
                    }
                }
                LabeledContent(L("作成日時"), value: Self.date(d.createdAt))
                if let u = d.updatedAt { LabeledContent(L("最終更新"), value: Self.date(u)) }
                LabeledContent(L("カテゴリ"), value: d.category.map { L($0) } ?? L("なし"))
                if let mine = d.myCategory { LabeledContent(L("自分のカテゴリ"), value: L(mine)) }
                LabeledContent(L("手元のメッセージ数"), value: d.messageCountMore ? "\(d.messageCount)+" : "\(d.messageCount)")
            }

            if !d.relays.isEmpty {
                Section(L("リレー")) {
                    ForEach(d.relays, id: \.self) { r in
                        Text(r).font(.system(.footnote, design: .monospaced)).foregroundStyle(.secondary).textSelection(.enabled)
                    }
                }
            }

            Section {
                idRow("nevent", d.nevent)
                idRow("note", d.note)
                idRow("hex", d.id)
                ShareLink(item: "nostr:" + d.nevent) { Label(L("共有"), systemImage: "square.and.arrow.up") }
            } header: { Text("ID") } footer: { Text(L("nevent には作成者とリレーの情報が入ります")) }

            if canAct {
                Section {
                    Button { onToggleJoin(); reload() } label: {
                        Label(d.joined ? L("チャンネルから抜ける") : L("このチャンネルに参加する"), systemImage: d.joined ? "minus.circle" : "plus.circle")
                    }
                    Menu {
                        ForEach(model.engine.categoriesList(), id: \.self) { c in
                            Button { onSetCategory(c); reload() } label: {
                                if d.myCategory == c { Label(L(c), systemImage: "checkmark") } else { Text(L(c)) }
                            }
                        }
                        if d.myCategory != nil {
                            Divider()
                            Button("自分のカテゴリを外す", role: .destructive) { onSetCategory(nil); reload() }
                        }
                    } label: { Label(L("カテゴリを付ける"), systemImage: "tag") }
                    Button(role: .destructive) { onReportAdult() } label: { Label("成人向けとして報告", systemImage: "exclamationmark.triangle") }
                    Button(role: .destructive) { onReportIllegal() } label: { Label("違法なものとして通報", systemImage: "flag") }
                } header: { Text(L("操作")) } footer: {
                    if let status { Text(status) }
                }
            }
        }
        .listStyle(.insetGrouped)
    }

    private func badge(_ text: String, systemImage: String, color: Color) -> some View {
        // an HStack, not a Label: in a List a Label takes the row's icon column width
        HStack(spacing: 4) { Image(systemName: systemImage); Text(text) }.font(.caption.bold())
            .padding(.horizontal, 9).padding(.vertical, 3)
            .background(Capsule().fill(color.opacity(0.15)))
            .foregroundStyle(color)
    }

    private func idRow(_ kind: String, _ value: String) -> some View {
        HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text(kind).font(.caption.bold()).foregroundStyle(.secondary)
                Text(value).font(.system(.caption, design: .monospaced)).lineLimit(1).truncationMode(.middle)
            }
            Spacer(minLength: 4)
            Button {
                UIPasteboard.general.string = value
                withAnimation { copied = kind }
            } label: { Image(systemName: "doc.on.doc") }
            .buttonStyle(.borderless)
            .accessibilityLabel(L("%@ をコピー", kind))
        }
    }

    /// Full date and time (the channel may be years old).
    static func date(_ ts: UInt64) -> String {
        let f = DateFormatter()
        f.locale = AppLanguage.current.locale
        f.dateStyle = .medium
        f.timeStyle = .short
        return f.string(from: Date(timeIntervalSince1970: TimeInterval(ts)))
    }
}

extension ChannelDetail: Identifiable {}
