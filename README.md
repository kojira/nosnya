# のすにゃ (Nosnya)

軽くて速い、Nostr のパブリックチャット（NIP-28）を中心にした iOS クライアント。

- **core/**：Rust。Nostr のイベント、保存（[nostrdb](https://github.com/damus-io/nostrdb-rs)）、リレーの選び方（[relay-discovery](https://github.com/kojira/relay-discovery) のクラスタ）を受け持つ。Swift とは [UniFFI](https://github.com/mozilla/uniffi-rs) でつなぐ。
- **ios/**：Swift。画面だけを受け持つ（タイムラインは UICollectionView、ほかは SwiftUI）。iOS 17 以上。
- **design/**：画面デザインのモック（`python3 design/gen.py` で `index.html` を作る）。

## ビルド

```sh
rustup target add aarch64-apple-ios aarch64-apple-ios-sim
scripts/build-xcframework.sh debug     # core → ios/Generated/NosnyaCore.xcframework と Swift バインディング
cd ios && xcodegen generate && open Nosnya.xcodeproj
```

テスト：`cd core && cargo test`

## ライセンス

MIT
