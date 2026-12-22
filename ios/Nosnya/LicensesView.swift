import SwiftUI

/// licenses.json, written by scripts/licenses.py: what ships in the app and its license texts.
struct LicenseList: Decodable, Sendable {
    struct Item: Decodable, Sendable {
        let name: String
        let version: String
        let license: String
        let url: String
        /// indexes into `texts`: the same text is kept once
        let texts: [Int]
    }

    let items: [Item]
    let texts: [String]

    /// not on the main actor, so reading and decoding do not hold up the screen
    static func load() async -> LicenseList? {
        guard let url = Bundle.main.url(forResource: "licenses", withExtension: "json"), let data = try? Data(contentsOf: url) else { return nil }
        return try? JSONDecoder().decode(LicenseList.self, from: data)
    }
}

/// 設定 → ライセンス. The list is read when the screen opens, not at launch.
struct LicensesView: View {
    @State private var list: LicenseList?

    var body: some View {
        List {
            if let list {
                ForEach(list.items.indices, id: \.self) { i in
                    let item = list.items[i]
                    NavigationLink { LicenseTextView(item: item, texts: item.texts.map { list.texts[$0] }) } label: {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(verbatim: item.version.isEmpty ? item.name : "\(item.name) \(item.version)")
                            Text(verbatim: item.license).font(.caption).foregroundStyle(.secondary)
                        }
                    }
                }
            }
        }
        .overlay { if list == nil { ProgressView() } }
        .task { if list == nil { list = await LicenseList.load() } }
        .navigationTitle("ライセンス")
        .navigationBarTitleDisplayMode(.inline)
    }
}

/// One license in full, laid out a paragraph at a time as it scrolls (some are tens of thousands of characters).
private struct LicenseTextView: View {
    let item: LicenseList.Item
    let texts: [String]
    @State private var paragraphs: [String] = []

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 10) {
                if let url = URL(string: item.url), !item.url.isEmpty {
                    Link(item.url, destination: url).font(.footnote).multilineTextAlignment(.leading)
                }
                ForEach(paragraphs.indices, id: \.self) { i in
                    if paragraphs[i].isEmpty { Divider() } else { Text(verbatim: paragraphs[i]).font(.footnote).textSelection(.enabled) }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding()
        }
        // an empty paragraph stands for the line between two texts
        .task { if paragraphs.isEmpty { paragraphs = Array(texts.map { $0.components(separatedBy: "\n\n") }.joined(separator: [""])) } }
        .navigationTitle(Text(verbatim: item.name))
        .navigationBarTitleDisplayMode(.inline)
    }
}
