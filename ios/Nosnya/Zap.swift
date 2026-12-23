import SwiftUI
import UIKit

/// Lightning wallet apps that take an invoice by URL scheme.
struct WalletApp: Identifiable, Hashable {
    let id: String
    let name: String
    /// URL prefix; the bolt11 invoice is appended
    let prefix: String

    static let ask = "ask"
    static let system = "system"

    static let all: [WalletApp] = [
        WalletApp(id: "strike", name: "Strike", prefix: "strike:lightning:"),
        WalletApp(id: "cashapp", name: "Cash App", prefix: "squarecash://"),
        WalletApp(id: "muun", name: "Muun", prefix: "muun:"),
        WalletApp(id: "bluewallet", name: "BlueWallet", prefix: "bluewallet:lightning:"),
        WalletApp(id: "wos", name: "Wallet of Satoshi", prefix: "walletofsatoshi:lightning:"),
        WalletApp(id: "zebedee", name: "ZEBEDEE", prefix: "zebedee:lightning:"),
        WalletApp(id: "zeus", name: "Zeus LN", prefix: "zeusln:lightning:"),
        WalletApp(id: "phoenix", name: "Phoenix", prefix: "phoenix://"),
        WalletApp(id: "breez", name: "Breez", prefix: "breez:"),
        WalletApp(id: "blink", name: "Blink", prefix: "bitcoinbeach://"),
        WalletApp(id: "alby", name: "Alby Go", prefix: "alby:"),
        WalletApp(id: "coinos", name: "Coinos", prefix: "coinos:lightning:"),
    ]

    static func url(for id: String, invoice: String) -> URL? {
        if id == system || id == ask { return URL(string: "lightning:\(invoice)") }
        return all.first { $0.id == id }.flatMap { URL(string: $0.prefix + invoice) }
    }

    /// Wallet apps on this device (needs LSApplicationQueriesSchemes).
    static var installed: [WalletApp] {
        all.filter { w in
            guard let scheme = w.prefix.split(separator: ":").first, let u = URL(string: "\(scheme)://") else { return false }
            return UIApplication.shared.canOpenURL(u)
        }
    }
}

enum NWC {
    static let account = "nwc-uri"
    static var uri: String? { Keychain.load(account: account) }
    static var connected: Bool { uri != nil }
}

/// Settings → ウォレット
struct WalletSettingsView: View {
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @State private var input = ""
    @State private var connected = NWC.connected
    @State private var balance: UInt64?
    @State private var busy = false
    @State private var message: String?

    var body: some View {
        Form {
            Section {
                if connected {
                    Label("接続しています", systemImage: "bolt.horizontal.circle.fill").foregroundStyle(Theme.ok)
                    if let balance { LabeledContent("残高", value: "\(balance) sats") }
                    Button("残高を確かめる") { check() }.disabled(busy)
                    Button("接続を解除", role: .destructive) {
                        Keychain.delete(account: NWC.account)
                        connected = false
                        balance = nil
                    }
                } else {
                    TextField("nostr+walletconnect://…", text: $input, axis: .vertical)
                        .font(.system(.footnote, design: .monospaced))
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                    HStack {
                        Button("接続") { connect() }.buttonStyle(.borderedProminent).tint(Theme.accent).disabled(input.isEmpty || busy)
                        Button("貼り付け") { input = UIPasteboard.general.string ?? "" }.buttonStyle(.bordered)
                        if busy { ProgressView() }
                    }
                }
                if let message { Text(message).font(.footnote).foregroundStyle(.secondary) }
            } header: {
                Text("ウォレット接続（NWC）")
            } footer: {
                Text("Nostr Wallet Connect（NIP-47）で Lightning ウォレットをつなぐと、Zap がアプリの中で終わります。送る前に毎回確かめます。接続文字列はウォレット（Alby Hub、Coinos など）で発行できます。secret はこの端末のキーチェーンに入れます。")
            }
            Section {
                Picker("", selection: $settings.zapWallet) {
                    Text("毎回選ぶ").tag(WalletApp.ask)
                    Text("端末の既定のアプリ").tag(WalletApp.system)
                    ForEach(WalletApp.all) { w in
                        HStack {
                            Text(w.name)
                            if installedIds.contains(w.id) { Text("入っています").font(.caption2).foregroundStyle(.secondary) }
                        }
                        .tag(w.id)
                    }
                }
                .pickerStyle(.inline)
                .labelsHidden()
            } header: {
                Text("Zap で開くウォレット")
            } footer: {
                Text("ウォレット接続（NWC）を使わないときは、Zap の請求書をこのウォレットで開きます。「毎回選ぶ」なら、Zap のたびに端末に入っているウォレットから選べます。")
            }
            Section {
                Picker("いつもの金額", selection: $settings.zapDefaultSats) {
                    ForEach([21, 50, 100, 210, 500, 1000, 2100, 5000, 10000], id: \.self) { Text("\($0) sats").tag($0) }
                }
            }
        }
        .navigationTitle("ウォレット")
        .navigationBarTitleDisplayMode(.inline)
    }

    private var installedIds: Set<String> { Set(WalletApp.installed.map(\.id)) }

    private func connect() {
        let uri = input.trimmingCharacters(in: .whitespacesAndNewlines)
        busy = true
        message = L("ウォレットに問い合わせています…")
        let engine = model.engine
        Task.detached {
            let r = Result { try engine.nwcBalance(nwcUri: uri) }
            await MainActor.run {
                busy = false
                switch r {
                case .success(let b):
                    Keychain.save(uri, account: NWC.account)
                    connected = true
                    balance = b
                    input = ""
                    message = nil
                case .failure(let e):
                    message = L("つなげませんでした: %@", e)
                }
            }
        }
    }

    private func check() {
        guard let uri = NWC.uri else { return }
        busy = true
        let engine = model.engine
        Task.detached {
            let r = Result { try engine.nwcBalance(nwcUri: uri) }
            await MainActor.run {
                busy = false
                switch r {
                case .success(let b): balance = b; message = nil
                case .failure(let e): message = e.message
                }
            }
        }
    }
}

struct ZapTarget: Identifiable {
    let pubkey: String
    let noteId: String?
    let name: String
    var id: String { pubkey + (noteId ?? "") }
}

/// Amount + comment, then pay via NWC or open a wallet app.
struct ZapSheet: View {
    let target: ZapTarget
    @EnvironmentObject var model: AppModel
    @EnvironmentObject var settings: Settings
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @State private var sats = 0
    @State private var custom = ""
    @State private var comment = ""
    @State private var stage: Stage = .input
    @State private var invoice: String?

    enum Stage: Equatable { case input, working(String), confirm, done(String), failed(String), pickWallet }

    private let presets = [21, 100, 500, 1000, 5000, 10000]
    private var amount: Int { Int(custom) ?? sats }

    var body: some View {
        NavigationStack {
            Form {
                switch stage {
                case .input:
                    Section("金額") {
                        LazyVGrid(columns: Array(repeating: GridItem(.flexible()), count: 3), spacing: 10) {
                            ForEach(presets, id: \.self) { v in
                                Button { sats = v; custom = "" } label: {
                                    HStack(spacing: 3) { Image(systemName: "bolt.fill").font(.caption); Text("\(v)") }
                                        .font(.subheadline.bold().monospacedDigit())
                                        .frame(maxWidth: .infinity).padding(.vertical, 8)
                                        .background(RoundedRectangle(cornerRadius: 10).fill(amount == v ? Theme.zap.opacity(0.25) : Color(.tertiarySystemFill)))
                                        .overlay(RoundedRectangle(cornerRadius: 10).stroke(amount == v ? Theme.zap : .clear))
                                }
                                .buttonStyle(.plain)
                            }
                        }
                        TextField("ほかの金額（sats）", text: $custom).keyboardType(.numberPad)
                    }
                    Section("ひとこと") {
                        TextField("なくてもよい", text: $comment, axis: .vertical).lineLimit(1...4)
                    }
                    Section {
                        Button { start() } label: {
                            Label(L("%@ sats を Zap", amount), systemImage: "bolt.fill").frame(maxWidth: .infinity).font(.headline)
                        }
                        .buttonStyle(.borderedProminent).tint(Theme.zap).disabled(amount <= 0)
                        .listRowBackground(Color.clear)
                    } footer: {
                        Text(NWC.connected ? L("つないだウォレット（NWC）で払います。送る前に確かめます。") : L("請求書をウォレットのアプリで開きます。"))
                    }
                case .working(let s):
                    HStack { ProgressView(); Text(s).foregroundStyle(.secondary) }
                case .confirm:
                    Section {
                        LabeledContent("相手", value: target.name)
                        LabeledContent("金額", value: "\(amount) sats")
                        if !comment.isEmpty { LabeledContent("ひとこと", value: comment) }
                    }
                    Section {
                        Button { payNWC() } label: { Label("払う", systemImage: "bolt.fill").frame(maxWidth: .infinity).font(.headline) }
                            .buttonStyle(.borderedProminent).tint(Theme.zap).listRowBackground(Color.clear)
                        Button("ウォレットのアプリで開く") { stage = .pickWallet }
                            .frame(maxWidth: .infinity)
                    }
                case .pickWallet:
                    Section("ウォレットを選ぶ") {
                        let apps = WalletApp.installed
                        ForEach(apps) { w in Button(w.name) { open(w.id) } }
                        Button("端末の既定のアプリ") { open(WalletApp.system) }
                        if apps.isEmpty { Text("対応しているウォレットのアプリが見つかりませんでした").font(.footnote).foregroundStyle(.secondary) }
                    }
                    if let invoice {
                        Section {
                            Button { UIPasteboard.general.string = invoice } label: { Label("請求書をコピー", systemImage: "doc.on.doc") }
                        }
                    }
                case .done(let s):
                    VStack(spacing: 10) {
                        Image(systemName: "bolt.circle.fill").font(.system(size: 54)).foregroundStyle(Theme.zap)
                        Text(s).font(.headline)
                    }
                    .frame(maxWidth: .infinity).padding(.vertical, 20)
                case .failed(let s):
                    Text(s).foregroundStyle(.red)
                    Button("やり直す") { stage = .input }
                }
            }
            .navigationTitle(L("%@ に Zap", target.name))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar { ToolbarItem(placement: .cancellationAction) { Button("閉じる") { dismiss() } } }
            .onAppear { if sats == 0 { sats = settings.zapDefaultSats } }
        }
        .presentationDetents([.medium, .large])
    }

    private func start() {
        stage = .working(L("請求書をもらっています…"))
        let (engine, t, a, c) = (model.engine, target, UInt64(amount), comment)
        Task.detached {
            let r = Result { try engine.zapInvoice(pubkey: t.pubkey, eventId: t.noteId, sats: a, comment: c) }
            await MainActor.run {
                switch r {
                case .success(let inv):
                    invoice = inv
                    if NWC.connected {
                        stage = .confirm
                    } else if settings.zapWallet == WalletApp.ask {
                        stage = .pickWallet
                    } else {
                        open(settings.zapWallet)
                    }
                case .failure(let e):
                    stage = .failed(e.message)
                }
            }
        }
    }

    private func payNWC() {
        guard let inv = invoice, let uri = NWC.uri else { return }
        stage = .working(L("ウォレットで払っています…"))
        let engine = model.engine
        Task.detached {
            let r = Result { try engine.nwcPay(nwcUri: uri, invoice: inv) }
            await MainActor.run {
                switch r {
                case .success:
                    stage = .done(L("%@ sats を Zap しました", amount))
                    DispatchQueue.main.asyncAfter(deadline: .now() + 1.4) { dismiss() }
                case .failure(let e): stage = .failed(e.message)
                }
            }
        }
    }

    private func open(_ walletId: String) {
        guard let inv = invoice, let url = WalletApp.url(for: walletId, invoice: inv) else { return }
        openURL(url) { ok in
            if ok { dismiss() } else { stage = .failed(L("ウォレットのアプリを開けませんでした。請求書をコピーして払ってください。")); }
        }
    }
}

/// ⚡ button for note rows / profiles. Shows the zapped total.
struct ZapButton: View {
    let pubkey: String
    let noteId: String?
    let name: String
    @EnvironmentObject var model: AppModel
    @State private var total: ZapTotal?

    var body: some View {
        Button {
            model.zapTarget = ZapTarget(pubkey: pubkey, noteId: noteId, name: name)
        } label: {
            HStack(spacing: 3) {
                Image(systemName: total?.mine == true ? "bolt.fill" : "bolt")
                if let t = total, t.sats > 0 { Text(Self.short(t.sats)).font(.system(size: 12).monospacedDigit()) }
            }
            .foregroundStyle(total?.mine == true ? Theme.zap : .secondary)
        }
        .accessibilityLabel("Zap")
        .onAppear(perform: load)
        .onReceive(model.slowChanges) { load() }
    }

    private func load() {
        if let id = noteId { let t = model.engine.noteZaps(id: id); if t != total { total = t } }
    }

    static func short(_ s: UInt64) -> String {
        s >= 1_000_000 ? String(format: "%.1fM", Double(s) / 1_000_000) : (s >= 1000 ? String(format: "%.1fk", Double(s) / 1000) : "\(s)")
    }
}
