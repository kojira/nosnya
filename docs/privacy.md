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

## 聴いている曲（なうプレ）
- 投稿欄の ♪ を押したとき、そのとき聴いている曲の曲名・アーティスト・アルバムを読み、投稿欄に入れます。「ジャケット画像を付ける」をオンにしたとき（最初はオフ）は、ジャケット画像の URL も文の最後に入れます。画像はアップロードしません。iOS では、「再生リンクを付ける」をオンにしたとき（最初はオフ）、Apple Music の曲のページの URL も入れます。
- これらの URL は、iOS では、Apple のストアでの曲の番号と端末の地域を Apple に送って調べます。番号がないときや、番号で見つからないときは、曲名とアーティストを Apple に送って探します。Apple に端末の IP アドレスが伝わります。Nostr のアカウントは付けません。両方ともオフのときは何も送りません。Android では、音楽アプリが知らせる画像の URL をそのまま使い、問い合わせはしません。「?」以降のある画像の URL は、個人用の鍵を含むことがあるため入れません。URL が分からない曲は、曲名だけを入れます。
- 画像の URL が入った投稿を見ると、見る人の端末が画像の置き場所（Apple など）から画像を取得します。置き場所に、見る人の端末の IP アドレスが伝わります。置き場所で画像が消えると、投稿でも見えなくなります。再生リンクの入った投稿では、リンクのプレビューを出すときに、見る人の端末が Apple からページの情報と画像を取得し、同じように IP アドレスが伝わります。
- iOS では「ミュージック」アプリの曲だけを読みます。初めて使うときに、iOS が許可を確認します。
- Android では、音楽アプリが端末に知らせている再生中の曲を読みます。Android の決まりで「通知へのアクセス」の許可が必要ですが、通知の中身は読まず、保存も送信もしません。
- ♪ で読んだ曲の情報は、投稿欄に入れること以外に使いません。自動では投稿しません。あなたが投稿すると、その文と画像は、ふつうの投稿と同じように公開されます。
- 「聴いている曲をプロフィールに出す」をオンにしたとき（最初はオフ、アカウントごと）は、アプリを開いている間、再生中の曲を読み、曲が変わるたびに曲名とアーティスト（分かるときは、曲のページとジャケット画像の URL も）をあなたの鍵で署名してリレーに送ります。これは公開され、だれでも見られます。曲が終わるころに期限が切れます。止めたとき、オフにしたとき、ログアウトしたときは、空の内容で上書きします。ただし、前の内容を残すリレーやアプリがあるかもしれません。
- プロフィールに出す曲のページとジャケット画像の URL は、iOS では、曲を送るときに Apple のストアでの曲の番号と端末の地域を Apple に送って調べます。番号がないときや、番号で見つからないときは、曲名とアーティストを Apple に送って探します（「再生リンクを付ける」「ジャケット画像を付ける」がオフでも同じです）。Apple に端末の IP アドレスが伝わります。Nostr のアカウントは付けません。Android では、音楽アプリが知らせる画像の URL をそのまま使い、問い合わせはしません。「?」以降のある URL は、個人用の鍵を含むことがあるため公開しません。画像はアップロードしません。
- 曲とジャケットの出ているプロフィールを開くと、見る人の端末が画像の置き場所（Apple など）から画像を取得します。置き場所に、見る人の端末の IP アドレスが伝わります。
- どちらも使わないときは、曲を読みません。
- 許可しなくても、ほかの機能はすべて使えます。許可は端末の設定でいつでも取り消せます。

## 外に送るもの
- 投稿、リアクション、ステータス、フォロー、投票、リレーのリストなどは、あなたの鍵で署名して、あなたが選んだリレー（Nostr のサーバー）に送ります。これらは公開され、リレーの運営者やほかのアプリが見られます。同期するミュートは自分宛てに暗号化します。
- 使っているリレーが、投稿の受け付けや読み出しにログイン（NIP-42）を求めたときは、あなたの鍵で署名して応じます。そのリレーに公開鍵が伝わります。「転載を防ぐ」をつけた投稿（NIP-70）も公開され、だれでも読めます。
- 「自分の統計」を開いている間、つながっているリレーに、あなたの過去の投稿とあなたあての反応を問い合わせます。
- 「投稿した人のステータスを出す」をオンにしたとき（最初はオフ）は、タイムラインで画面に出ている投稿と、開いた投稿・その上の投稿・返信を書いた人のステータスを、つながっているリレーに問い合わせます。リレーには、だれのステータスを読もうとしているかが伝わります。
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

## プッシュ通知（Android）
- 通知を受け取るには、UnifiedPush に対応した別のアプリ（ntfy など。以下「受け取り用のアプリ」）が必要です。投稿できるアカウントでログインし、通知を許可して受け取り用のアプリが使える状態になると、iOS 版と同じ内容を暗号化して通知サーバーに登録します。端末の通知先には、受け取り用のアプリが発行した宛先と、通知を暗号化するための公開鍵を使います。
- 通知サーバーは、公開投稿の冒頭（最大 160 文字）やリアクションを暗号化し、受け取り用のアプリとそのサーバーを通して端末に送ります。受け取り用のアプリとそのサーバーには、通知の宛先・時刻・おおよその大きさ・接続元が見えますが、内容は見えません。その扱いは、それぞれのアプリとサーバーの方針によります。Google の通知の仕組み（FCM）は使いません。
- 登録語の照合と、該当した投稿の ID と時刻の保持、ミュートの扱いは iOS 版と同じです。
- 通知画像の自動取得時は、画像の配信元に端末の IP アドレスが伝わります。
- 設定でオフにすると登録を解除します。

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

## The song you are listening to (Now playing)
- When you tap ♪ next to the text you are writing, the app reads the title, artist and album of the song playing at that moment and puts them into your text. If you turned on “Attach the cover” (off at first), the web address of the cover is added to the end of your text too. No picture is uploaded. On iOS, if you turned on “Attach a play link” (off at first), the web address of the song's page at Apple Music is added as well.
- To find these addresses, on iOS the song's number in Apple's store and your device's region are sent to Apple; without a number, or when it finds nothing, the title and artist are sent to search for it. Apple sees your IP address. Your Nostr account is not added. With both off, nothing is sent. On Android, the picture address your music app gives is used as it is and nobody is asked. A picture address with a “?” part is not used, because it may contain a personal key. When no address is known, only the song's text is added.
- When someone sees a post with the address of a picture, their device downloads the picture from where it is hosted (such as Apple). That host sees the viewer's IP address. If the picture is removed there, it is no longer shown in the post either. When a post has a play link, showing the link's preview makes the viewer's device download the page's information and picture from Apple, which sees the IP address in the same way.
- On iOS, only songs in the Music app are read. iOS asks for your permission the first time you use this.
- On Android, the app reads the song that your music app reports to the device. Android requires the “notification access” permission for this, but the app does not read, store or send your notifications.
- What ♪ reads is used only to fill in your text. It is never posted automatically. If you post it, the text and picture become public like any other post.
- If you turn on “Show the song on your profile” (off at first, set for each account), the app reads the song playing while the app is open. Each time the song changes, its title and artist (and the web addresses of its page and cover, when known) are signed with your key and sent to your relays. This is public and anyone can see it. It expires around the end of the song. When you stop the music, turn this off or log out, it is overwritten with an empty one, but some relays or apps may keep the earlier one.
- To find the web addresses of the page and cover for your profile, on iOS the song's number in Apple's store and your device's region are sent to Apple when the song is sent; without a number, or when it finds nothing, the title and artist are sent to search for it (even if attaching the play link and the cover to posts is off). Apple sees your IP address. Your Nostr account is not added. On Android, the picture address your music app gives is used as it is and nobody is asked. An address with a “?” part is not published, because it may contain a personal key. No picture is uploaded.
- When someone opens a profile that shows a song with a cover, their device downloads the picture from where it is hosted (such as Apple). That host sees the viewer's IP address.
- If you use neither, no song is read.
- Everything else works without this permission, and you can take it back in your device's settings at any time.

## Sent off the device
- Posts, reactions, statuses, follows, poll votes, relay lists and the like are signed with your key and sent to the relays (Nostr servers) you choose. They are public; relay operators and other apps can see them. A synced mute list is encrypted to yourself.
- When a relay you use asks for a login (NIP-42) before it accepts your posts or lets you read, the app answers with a signature from your key, so that relay learns your public key. Posts sent with “Limit re-sharing” (NIP-70) are still public and anyone can read them.
- While “My stats” is open, the app asks the relays it is connected to for your past posts and the responses addressed to you.
- If you turn on “Show authors' statuses” (off at first), the app asks the relays it is connected to for the statuses of the people whose posts are on your screen in a timeline, and of everyone who wrote in a conversation you open. Those relays learn whose statuses you are reading.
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

## Push notifications (Android)
- Receiving notifications needs another app that supports UnifiedPush, such as ntfy ("the receiving app"). When you sign in with an account that can post, allow notifications and have a receiving app ready, the same information as on iOS is registered, encrypted, with the notification server. In place of the push token, it holds the address issued by the receiving app and the public key used to encrypt notifications.
- The server encrypts the start of a public post (up to 160 characters) or the reaction and sends it to the device through the receiving app and its server. They can see where a notification goes, when, its approximate size and where connections come from, but not its content. How they handle this is up to each app and server. Google's notification service (FCM) is not used.
- Matching of keywords, the IDs and times kept for matching posts, and the handling of mutes are the same as on iOS.
- When notification pictures are fetched, the host sees the device's IP address.
- Turning notifications off in Settings removes the registration.

## Deleting
- Deleting the app removes its data from the device.
- You can ask relays to delete your posts from the app (NIP-09); some relays may keep them.

## Contact
Please use https://github.com/kojira/nosnya/issues.
