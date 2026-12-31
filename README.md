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

### Android のプッシュ通知

通知サーバーの公開鍵を書いたファイルをリポジトリの外に置き、その場所を環境変数 `NOSNYA_PUSH_PROPERTIES` で渡してビルドする。渡さなければ、通知の設定も通信もないアプリになる。

```properties
# 通知サーバー（push/）の Nostr 公開鍵。64 桁の 16 進
NOSNYA_PUSH_PUBKEY=
# 通知サーバーの VAPID 公開鍵。base64url で 87 文字
NOSNYA_PUSH_VAPID=
```

どちらも公開してよい値で、通知サーバーが使っている鍵と組になっている必要がある。受け取りには [UnifiedPush](https://unifiedpush.org/) に対応したアプリ（ntfy など）を使う。

## ライセンス

MIT
