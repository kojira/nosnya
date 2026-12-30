import CoreImage.CIFilterBuiltins
import SwiftUI

/// NIP-46 login: either show a nostrconnect:// QR / link for the signer app,
/// or paste a bunker:// URI from it.
struct RemoteLoginView: View {
    /// Signed in: what comes next. nil closes this screen.
    var onDone: (() -> Void)? = nil
    @EnvironmentObject var model: AppModel
    @Environment(\.dismiss) private var dismiss
    @State private var mode = UserDefaults.standard.string(forKey: "testBunker") == nil ? 0 : 1
    @State private var bunker = UserDefaults.standard.string(forKey: "testBunker") ?? ""
    @State private var connectURI: String?
    @State private var busy = false
    @State private var error: String?

    var body: some View {
        List {
            Picker("", selection: $mode) {
                Text("QR / リンク").tag(0)
                Text("bunker URI").tag(1)
            }
            .pickerStyle(.segmented)
            .listRowBackground(Color.clear)

            if mode == 0 {
                Section {
                    if let uri = connectURI {
                        VStack(spacing: 12) {
                            if let qr = qrImage(uri) {
                                Image(uiImage: qr).interpolation(.none).resizable().scaledToFit()
                                    .frame(width: 220, height: 220).padding(10).background(Color.white)
                                    .clipShape(RoundedRectangle(cornerRadius: 12))
                            }
                            if let u = URL(string: uri) {
                                Link(L("署名アプリで開く"), destination: u).buttonStyle(.borderedProminent)
                            }
                            Button("URI をコピー") { UIPasteboard.general.string = uri }.font(.footnote)
                            HStack(spacing: 6) { ProgressView(); Text("署名アプリの承認を待っています").font(.footnote).foregroundStyle(.secondary) }
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 8)
                    } else {
                        Button("接続用の QR を作る") { start() }.disabled(busy)
                    }
                } footer: {
                    Text("署名アプリで QR を読むか、「署名アプリで開く」を押して承認してください。5 分で無効になります。")
                }
            } else {
                Section {
                    TextField("bunker://…", text: $bunker, axis: .vertical)
                        .lineLimit(2...5)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                        .font(.system(.footnote, design: .monospaced))
                    Button {
                        Task { await loginBunker() }
                    } label: {
                        HStack { if busy { ProgressView() }; Text(busy ? L("署名アプリの承認を待っています") : L("接続する")) }
                    }
                    .disabled(busy || !bunker.hasPrefix("bunker://"))
                    Button("貼り付け") { bunker = UIPasteboard.general.string ?? "" }
                } footer: {
                    Text("署名アプリで発行した bunker:// で始まる URI を貼り付けてください。")
                }
            }
            if let e = error {
                Section { Text(e).foregroundStyle(.red).font(.footnote) }
            }
        }
        .navigationTitle("署名アプリでログイン")
        .navigationBarTitleDisplayMode(.inline)
        .onDisappear { if model.npub == nil { model.engine.cancelNostrconnect() } }
        .task {
            if UserDefaults.standard.bool(forKey: "testBunkerAuto"), !bunker.isEmpty { await loginBunker() }
        }
    }

    private func signedIn() {
        if let onDone { onDone() } else { dismiss() }
    }

    private func start() {
        error = nil
        do {
            let uri = try model.beginNostrConnect()
            connectURI = uri
            Task {
                do {
                    try await model.waitNostrConnect()
                    signedIn()
                } catch {
                    self.error = error.message
                    connectURI = nil
                }
            }
        } catch { self.error = error.message }
    }

    private func loginBunker() async {
        busy = true
        error = nil
        do {
            try await model.loginBunker(bunker)
            signedIn()
        } catch { self.error = error.message }
        busy = false
    }

    private func qrImage(_ s: String) -> UIImage? {
        let f = CIFilter.qrCodeGenerator()
        f.message = Data(s.utf8)
        f.correctionLevel = "M"
        guard let out = f.outputImage?.transformed(by: CGAffineTransform(scaleX: 8, y: 8)),
              let cg = CIContext().createCGImage(out, from: out.extent) else { return nil }
        return UIImage(cgImage: cg)
    }
}

/// Shows "署名アプリで承認してください" while remote signing is pending.
struct SigningBanner: View {
    @EnvironmentObject var model: AppModel

    var body: some View {
        let st = model.signing
        Group {
            if st.waiting > 0 {
                HStack(spacing: 8) {
                    ProgressView()
                    Text(L("署名アプリで承認してください（%@ 件）", st.waiting)).font(.footnote)
                    Spacer()
                    // the signer chooses this address: web pages only
                    if let u = model.signerAuthURL.flatMap(URL.init(string:)), ["https", "http"].contains(u.scheme?.lowercased()) {
                        Link(L("開く"), destination: u).font(.footnote.bold())
                    }
                }
            } else if let e = st.lastError {
                Text(L("署名できませんでした: %@", AppLanguage.coreMessage(e))).font(.footnote).foregroundStyle(.red)
            }
        }
        .padding(.horizontal, 14)
    }
}
