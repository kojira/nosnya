# のすにゃ プライバシーポリシー

のすにゃは、分散型のネットワーク Nostr を読み書きするためのアプリです（iOS・Android）。

## 開発者が集める情報
- のすにゃの開発者は、利用状況の収集、広告、行動の追跡をしていません。アカウントの登録もありません。

## 端末に保存するもの
- 秘密鍵は端末の中だけ（iOS はキーチェーン、Android は Android キーストアで暗号化）に保存し、外に送りません。
- 投稿、プロフィール、画像などのキャッシュ、設定は端末に保存します。設定の「キャッシュ」から消せます。アプリを削除すると、すべて消えます。
- 写真や動画の保存ボタンを押すと、その 1 枚を端末の写真アプリに追加します。このとき写真アプリの中は読みません。追加したものは、アプリを削除しても残ります。
- キャッシュがいっぱいになったとき、最近見た投稿を残すために、画面に出した投稿の順番を端末に記録します（見た時刻は記録しません）。外には送りません。投稿のキャッシュを消すと、この記録も消えます。
- 「自分の統計」を開くと、集計のための記録（いつ、だれと、どの投稿か、自分の投稿の文字数。本文は含みません）を端末に保存します。集計は端末の中だけで行い、結果は外に送りません。投稿のキャッシュを消すと、この記録も消えます。

## 外に送るもの
- 投稿、リアクション、フォロー、投票、リレーのリストなどは、あなたの鍵で署名して、あなたが選んだリレー（Nostr のサーバー）に送ります。これらは公開され、リレーの運営者やほかのアプリが見られます。同期するミュートは自分宛てに暗号化します。
- 使っているリレーが、投稿の受け付けや読み出しにログイン（NIP-42）を求めたときは、あなたの鍵で署名して応じます。そのリレーに公開鍵が伝わります。「転載を防ぐ」をつけた投稿（NIP-70）も公開され、だれでも読めます。
- 「自分の統計」を開いている間、つながっているリレーに、あなたの過去の投稿とあなたあての反応を問い合わせます。
- 画像は、あなたが選んだ Blossom サーバーにアップロードします。
- リレー、画像の配信元、リンク先のサイト（リンクのプレビュー）につなぐとき、相手に端末の IP アドレスが伝わります。
- プロフィールを開くと、そこに書かれた NIP-05 アドレス（name@example.com）のドメインに、その名前の公開鍵を問い合わせます。相手に名前と端末の IP アドレスが伝わります。プロフィールの編集で入力したアドレスも同じです。
- Zap では、相手のライトニングアドレスのサーバーに請求書を頼み、支払いはあなたのウォレットが行います。

## プッシュ通知（iOS）
- 返信・メンション・リアクション・リポストの通知は初期設定でオンです。投稿できるアカウントでログインし、通知を許可すると、公開鍵、端末の通知先、言語、個別に選んだチャンネル・投稿者・キーワードを暗号化して通知サーバーに登録します。
- 通知サーバーは、公開投稿の冒頭（最大 160 文字）やリアクションを Apple の通知の仕組みを通して端末に送ります。通知の文面は Apple を経由します。通知サーバーは本文を保存しません。登録語は通知サービスで復号して照合し、該当する投稿の ID と時刻を端末ごとに直近 100 件・最長 7 日保持します。
- 通知画像の自動取得時は、Apple に公開画像の URL が、配信元に端末の IP アドレスが伝わります。
- アプリで隠している投稿の通知が届かないように、ミュートした人の公開鍵、ミュートした言葉、「フォロー外からのリンク付きリプライを隠す」の設定も暗号化して登録します（端末だけのミュートも含みます）。通知サーバーは復号して照合に使い、登録を解除すると消します。
- 設定でオフにすると登録を解除します。
- Android 版には、今はプッシュ通知がありません。

## 消したいとき
- 端末のデータは、アプリを削除すると消えます。
- リレーに送った投稿は、アプリから削除を要求できます（NIP-09）。ただし、リレーによっては残る場合があります。

## 問い合わせ
https://github.com/kojira/nosnya/issues からお知らせください。

---

# Nosnya Privacy Policy

Nosnya is an app for reading and writing on Nostr, a decentralized network (iOS and Android).

## What the developer collects
- Nothing. The developer does not collect usage data, show ads or track you. There is no account registration.

## Stored on your device
- Your secret key stays on the device only (the Keychain on iOS, encrypted with the Android Keystore on Android) and is never sent anywhere.
- Caches of posts, profiles and pictures, and your settings, are stored on the device. You can clear them in Settings → Cache. Deleting the app removes everything.
- When you tap the save button on a photo or video, that one file is added to your device's photo library. The button does not read the library. What you added stays after the app is deleted.
- To keep the posts you looked at lately when the cache gets full, the order in which posts were on your screen is recorded on the device (not the time you viewed them). It is never sent anywhere. Clearing the post cache removes this record too.
- When you open “My stats”, records for counting (when, with whom, which post and how many characters you wrote, never the text) are kept on the device. Counting happens on the device only and the results are never sent anywhere. Clearing the post cache removes these records too.

## Sent off the device
- Posts, reactions, follows, poll votes, relay lists and the like are signed with your key and sent to the relays (Nostr servers) you choose. They are public; relay operators and other apps can see them. A synced mute list is encrypted to yourself.
- When a relay you use asks for a login (NIP-42) before it accepts your posts or lets you read, the app answers with a signature from your key, so that relay learns your public key. Posts sent with “Limit re-sharing” (NIP-70) are still public and anyone can read them.
- While “My stats” is open, the app asks the relays it is connected to for your past posts and the responses addressed to you.
- Pictures are uploaded to the Blossom server you choose.
- Relays, picture hosts and linked sites (for link previews) see your device's IP address when the app connects to them.
- When you open a profile, the app asks the domain of its NIP-05 address (name@example.com) which public key that name has. The domain sees the name and your device's IP address. The same goes for an address you type when editing your profile.
- For Zaps, the app asks the recipient's Lightning address server for an invoice; your wallet makes the payment.

## Push notifications (iOS)
- Notifications for replies, mentions, reactions and reposts are on by default. When you sign in with an account that can post and allow notifications, your public key, the device's push token, language, and the channels, authors and keywords you chose are registered, encrypted, with the notification server.
- The server sends the start of a public post (up to 160 characters) or the reaction to the device through Apple's notification service, so the notification text passes through Apple. It does not store post text. Keywords are decrypted in the notification service for matching, and the IDs and times of matching posts are kept per device, up to the latest 100 and at most 7 days.
- When notification pictures are fetched, Apple sees the public picture URL and the host sees the device's IP address.
- So that posts hidden in the app do not notify you, the public keys of people you muted, your muted words and the setting that hides replies with links from people you don't follow are registered too, encrypted (including mutes kept only on the device). The server decrypts them for matching and deletes them when the registration is removed.
- Turning notifications off in Settings removes the registration.
- The Android version has no push notifications at present.

## Deleting
- Deleting the app removes its data from the device.
- You can ask relays to delete your posts from the app (NIP-09); some relays may keep them.

## Contact
Please use https://github.com/kojira/nosnya/issues.
