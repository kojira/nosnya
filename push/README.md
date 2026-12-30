# Nosnya push — local integration

The daemon has **no listening port**. It notifies iPhones through APNs and Android phones through UnifiedPush (see below). Both control and monitoring use only `wss://x.kojira.io/`, `wss://n.kojira.io/` and `wss://r.kojira.io/` (the last requires a Japanese source IP). Reactions/reposts (last `p`/`e` on kinds 7, 6 and 16), replies/mentions (`p` on kind 1 or 42) or selected channel messages (`root` on kind 42) must reach one of these relays. NIP-65 routing remains independent: `read` is for replies, `write` for publishing one's own posts. Push does not edit relay lists. Opening a notification uses normal app retrieval, so the event might not be available on the user's relays.

On configured builds the overall push preference defaults to on. It is stored separately from the active account and iOS authorization, so an explicit opt-out survives relaunch and login. Only a signed-in local or remote signer can start registration after iOS permission; denied users can grant access later in Settings. Channel alerts require individual selection.

## Test locally

In this directory, with `nak` on PATH:

```sh
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked -- --include-ignored
```

The integration test uses the same WebSocket exchange and envelope code as the app. It starts three loopback `nak serve` processes, ephemeral keys and a local mock APNs sink, all on disposable ports. Only tests use an HTTP listener. The Web Push tests need `openssl` on PATH. `APNS_MODE=mock` in the standalone daemon fixes the relay ports to 17881–17883 on loopback and uses an existing mock APNs sink on loopback port 8788. Supply `PUSH_KEY_FILE` pointing to a disposable Nostr secret key file outside the repository. Use a private working directory with a fresh database, **not** the previous HTTP prototype's database. No HTTP registration endpoint or fallback exists.

## Relay protocol (local draft)

- Application-specific ephemeral kinds **24781** (request) and **24782** (response). Never use the timeline outbox. The only outer tag is `p` naming the recipient. Both directions use NIP-44 v2 and verify signature, kind, recipient and timestamp (within 60 seconds). Ephemeral is a relay retention policy, not a confidentiality guarantee. Relay observers can correlate the installation and service public keys, timing and ciphertext sizes.
- The client uses a dedicated per-installation key in Keychain and a service public key pinned in the build. Before sending, it subscribes to replies filtered on that author, kind and its own `#p`, then waits for EOSE. Relay `OK` is **not** a service ACK. The app checks the service signature, exact request event ID and revision. There is no regular-event fallback.
- The encrypted request contains `body` (exact JSON string), `proof` (signed event JSON string for registration/update) and optional `challenge`. The body contains a fresh random 32-byte hex `nonce`, an increasing installation `seq` and optional `settings` (`token` hex, or an empty `token` with `web_push`, `language` ja/en, `channels` up to 256 IDs). No settings means revoke. `revision` is the lowercase hex SHA-256 of `nosnya.push.v1:<service hex>:<installation hex>:<exact body>`. The account signs an inner kind 24781 event with no tags and this digest as content; this event is never published separately. The installation signature suffices for revocation after logout.
- First registration, account change and token rotation require an APNs challenge. The daemon sends a random code with `pushNonce` and returns encrypted `pending`; the client echoes the code only for the current nonce in a new encrypted request with the same body. The code is valid for 60 seconds. No new subscription becomes active before verification. If delivery fails, the user may need to retry with the app in the foreground.
- SQLite records the highest sequence and digest per installation, including a tombstone after revocation. Older or conflicting operations are rejected. On ACK loss the app retries with fresh envelopes, keeping the logical request unchanged. Duplicate accepted changes get a fresh `ok` ACK without repeating the mutation. Unconfirmed changes remain pending and can be retried on foreground; a new sync reserves a new sequence. A retry reuses the body, mutes included, and the account's signature while it is valid. The iOS app keeps a hash of the last accepted settings and registers again only when they change, when the user retries, or after seven days, which restores a registration the service dropped. Already dispatched notifications cannot be recalled.

### Preview and badge support

Deploy the service before updating clients. An optional random `settings.session` (32 bytes hex) enables richer alerts, acts as the stable navigation handle across settings refreshes and changes on logout. Legacy registrations still receive only generic kind 1/42 alerts. Additive tables track totals and timestamps per installation, cleared on removal/session change. An encrypted installation-signed change with `read: {session, through_ms}` and no settings acknowledges notifications through that Unix millisecond, without re-registering. Retries keep the same cutoff. The icon counts the events that notified, so what the mutes below stop is not counted. Clock skew, late APNs delivery, disconnected clients and undelivered pushes can affect the count. Opening notifications resets the badge locally; pending reads retry at registration refresh.

### Author alerts

The optional `settings.authors` map links at most 128 public keys (hex) to option bits: ordinary notes and quotes by default, plus replies (1) and public chat (2) independently. No follow event is published. The encrypted registration is private to the service; relays can see the batched author filter, not the subscriber mapping. The service subscribes to kinds 1/42 and public metadata in batches of 200 on the same three relays. Names come from signed kind 0 metadata cached only in memory, falling back to a short npub. An author match takes precedence over a mention or channel match; the same event counts once per installation.

## Real device prerequisites (not enabled here)

1. Keep `registrations.sqlite` private (`umask 077`). It links account keys, device tokens, channels, keywords and mutes. Never log APNs paths, authorization data, payloads, keys or words. APNs receives the public text excerpt or reaction over TLS, not the full repost or any group content. Do not persist bodies.
2. Use distinct service keys and databases per APNs environment. Supply `PUSH_KEY_FILE`, `APNS_KEY_FILE` (Apple `.p8`), `APNS_KEY_ID`, `APNS_TEAM_ID`, `APNS_MODE=sandbox` or `production`. Keep keys outside the repo. Set `NOSNYA_PUSH_PUBKEY` to the service's 64-character hex public key; without it the settings link is absent and the app requests no token. Enable Push Notifications for the App ID and refresh profiles. XcodeGen sets `aps-environment` to `development` for automatic signing. The development profile uses sandbox; Xcode re-signs for `production` on Ad Hoc and TestFlight export. Check the exported product, not just the archive.
3. Before rollout verify control-kind acceptance on the three relays, real APNs challenge delivery, account switching, failed revocation, token rotation and notification taps. Plan abuse limits and database retention: per-token verification cooldown is 15 seconds, not general admission control. Subscriptions batch 200 targets, fan-out uses indexed lookups, a 4096-job queue and up to 16 APNs workers. Delivery is best effort: 120-second event window, short subscription rebuild gaps, relay limits, queue saturation and failed sends can cause missed alerts. APNs HTTP 410 removes the matching revision. There is no durable delivery queue.

### Inject the service public key and verify the build

Create an **external** xcconfig file per environment containing just `NOSNYA_PUSH_PUBKEY = <64 lowercase hex digits>` (the service's Nostr public key, not an APNs key). Never include private keys. Leave this unset for builds without notifications. For a development device, use the sandbox file via `xcodebuild -xcconfig /absolute/path/to/sandbox.xcconfig ...`. For distribution, set `XCODE_XCCONFIG_FILE=/absolute/path/to/production.xcconfig` on the archive command or as a one-command environment prefix to the distribution script. Do not export it globally. An archive already contains its key; changing it at export time will not repin the app.

From the repository root, with `app` pointing to the built `.app` and `pubkey` obtained independently from the matching service:

```sh
scripts/verify-push.sh "$app" development "$pubkey"  # signed device build
# For distribution, first export to disk (destination=export) before any upload.
d=$(mktemp -d)
ditto -x -k "$ipa" "$d"
scripts/verify-push.sh "$d/Payload/Nosnya.app" production "$pubkey"
```

The signed check requires a local export with an embedded profile. Use `unsigned` instead of the environment only for `CODE_SIGNING_ALLOWED=NO` smoke tests of Info.plist; pass `disabled` instead of the expected public key to require the empty default. An unsigned check cannot confirm APNs capability.

### Keyword alerts

Encrypted settings may include `keywords`, a map of up to three distinct terms per account across installations to `true` (following only) or `false` (everyone). Filters never contain search terms. With active rules the service subscribes to public 1/42 events on the same three relays. The subscriber's latest observed signed public kind 3 controls restricted rules (no fallback when absent); changes may take time to arrive. Matching uses ASCII case-insensitive substrings. Account settings are per installation; the fourth distinct term is rejected.

The service stores no post bodies. `inbox` retains only the most recent 100 matching event IDs and creation times per installation up to seven days, cleared on keyword edits, account change and removal. Installation-signed encrypted inbox requests include owner, session and current registration revision. The client requests the matching IDs and deletions in batches on the three relays. Missing or deleted events may not be shown; relays see IDs but not keywords.

### Mutes

The app adds what it hides to the encrypted settings, from both the synced list and the device-only one: `muted_prefixes` (first 16 hex digits of up to 1000 public keys), `muted_words` (up to 500 trimmed, lowercase words of at most 256 bytes each) and `hide_stranger_links`. Longer words are left out, and words get at most 8,000 escaped bytes. A body over 30,000 bytes drops the oldest people first, then the oldest words, so the registration itself still succeeds. `muted_word` holds words in plain text like `keyword`; both go with the registration.

A post that the app hides or folds sends no alert, whatever the reason for it, and enters neither the unread total nor the inbox. `core/src/mute_rules.rs` is compiled into both sides. A repost also stops when the post embedded in it is muted; a repost without the embedded post cannot be checked. With `hide_stranger_links`, a kind 1 reply or mention with a web link needs its author in the account's latest kind 3. The service reads that list on the same three relays and keeps it in memory only. Until it arrives, for example just after a restart, these posts do notify.

While a remote signer has not decrypted the synced list, the app sends the synced mutes of its last accepted registration, kept on the device encrypted to the installation key. Without that copy it waits for the signer's answer or timeout, then registers with what it can read.

Older apps omit these fields and keep working. Older services reject unknown fields and send no ACK: the previous registration stays active, but the app reports that it cannot sync. Deploy the service first.

### Notification images

`settings.images` opts an installation into image metadata. Old clients default to false. The service requests signed public kind 0 metadata on the existing three sockets in batches, retaining only a bounded memory cache. Alerts can include the actor's display name, avatar and the first supported image URL in a public post. `content-warning` and NSFW markers suppress media. No image files are downloaded by the service. Payloads over the APNs limit fall back to the original alert.

The iOS service extension fetches images directly from public HTTPS hosts (no redirects or cookies), with an overall 5-second extension deadline. Hosts can see the device IP. Automatic image retrieval is configurable in notification settings. iOS controls the communication notification layout. The parent app needs Communication Notifications plus APNs; export a separate provisioning profile for the embedded `io.kojira.nosnya.NotificationService` extension. Verify both signatures and the app's `com.apple.developer.usernotifications.communication` entitlement before distribution.

### Reaction identity and metadata lifetime

For a public kind 7 notification the verified signer is the actor, not the author referenced by the last `p` tag. `aps.alert.title` contains their display name (`display_name`, then `name`, then the first 16 characters of the npub) and `body` is just the reaction. This also works with images disabled, on timeout, or when the notification extension cannot load the avatar. Communication notifications reuse the same name as the sender without prefixing the emoji. Content warnings keep the hidden preview.

Signed public kind 0 names and avatar URLs are cached in memory for 24 hours, up to 2,048 profiles. Newer metadata received during this time replaces a cached profile immediately. The existing author subscriptions and temporary batched lookups remain unchanged; there is no permanent subscription to every cached actor. After expiry, another notification can trigger a fresh lookup. Expired entries are discarded before evicting the entry nearest expiry. Cache hits and duplicate events do not extend the deadline.

### Android notifications (UnifiedPush)

Android phones receive through a distributor app that the user chooses, such as ntfy. No Google service is involved. The service sends standard Web Push: RFC 8030 for delivery, RFC 8291 with RFC 8188 (`aes128gcm`) for the content and RFC 8292 (VAPID, ES256) to identify itself.

Set `VAPID_KEY_FILE` to the path of a P-256 private key in PKCS#8 PEM, outside the repository and readable only by the service:

```sh
umask 077; openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -pkeyopt ec_param_enc:named_curve -out vapid.pem
# The public key that the Android build needs:
openssl pkey -in vapid.pem -pubout -outform DER | tail -c 65 | base64 | tr '+/' '-_' | tr -d '=\n'
```

Keep this key: a distributor may accept messages only from the key that the app registered with. Without it, or with an unusable file (one line on stderr), only Android is off: its registrations get no answer and APNs works as before.

The app puts `web_push` (`endpoint`, `p256dh`, `auth`, as the distributor and the UnifiedPush library give them) into the settings and leaves `token` empty. Everything else is the same: challenge, sequence, session, read receipts, mutes, keywords, author and channel alerts. A new endpoint needs a challenge; new keys for the same endpoint do not. Apps without the field are APNs installations and nothing changes for them. Older services reject the field, so deploy the service first.

**What others can see:** the push server behind the distributor (for example ntfy.sh) sees the endpoint, the time, the address of this service, its VAPID key, the time to live and the approximate size, and it knows the phone's address. It cannot read the text, names, picture addresses, event, channel or account. The text is padded to steps of 512 bytes. The time to live tells challenges, posts and clock notices apart. The distributor app sees the same and which app the message is for.

**Endpoints are chosen by users, so the service must not be led into its own network.** Only `https` URLs with a host name are accepted, on port 443 or from 1024 up, at most 1,024 characters, without user name, password or fragment. Redirects are not followed and no proxy is used. All addresses of the name must be public: loopback, private, link-local, CGNAT (100.64.0.0/10, also used by Tailscale), unique local, multicast, reserved and documentation ranges and IPv6 forms that carry an IPv4 address are refused, and so are this machine's own address and its IPv6 network. The connection uses exactly the addresses that were checked, without a second lookup. Answer bodies are not read. Connecting may take 5 seconds, a whole request 10. A public IPv4 address that a router forwards back to the operator's network cannot be recognized; block that at the router or firewall. Logs never contain endpoints or keys.

**Limits:** at most 64 requests at a time and 16 per host, 4,096 and 1,024 waiting for up to 30 seconds, and 30 messages at once per endpoint, then one every two seconds. Challenges have separate, smaller limits (8, 2 per host, 64 and 16 waiting), because anyone can name an endpoint there. Beyond the limits notifications are dropped. APNs has its own queue and workers. Three requests in a row without an answer pause the host for 15 seconds, up to 4 minutes; a refusal pauses the endpoint for 15 to 60 seconds, or for the time in `Retry-After`, at most a day. Only 404 and 410 remove the matching registration.

**Time to live:** 120 seconds for posts, as long as the service accepts a post as new. Zero would lose alerts whenever the distributor is reconnecting, and NextPush raises it to 10 seconds anyway. Challenges have 60 seconds, the lifetime of the code, and clock notices 86,400. ntfy ignores the value and keeps messages for its own cache time (12 hours by default), so each message also carries `expires` and the app drops late ones.

A body has at most 4,096 bytes. A larger notification loses the post's picture first, then the avatar, then its text ("New activity").

The `web_push` table holds endpoint and keys. `device.token` has only `webpush:` and a hash of the endpoint. Going back to the previous version is safe: it ignores the new table, keeps all registrations and serves iPhones. For Android installations it sends APNs an alert addressed to that placeholder, which is not a valid token. Android registrations made meanwhile get no answer. After returning to this version the kept installations work again.

To test with a distributor on the local network, build with `--features local-distributor`. It accepts `http` and private addresses, and a release build with it does not compile.

### Clock correction and operator alerts

A slow device clock used to make fresh posts look like future ones, so they were dropped without a trace. At start and every 10 minutes the service asks `time.apple.com`, `time.google.com` and `ntp.nict.jp` over SNTP (outbound UDP 123, IPv6 or IPv4). It adopts an offset only when two answers are within 0.5 seconds of each other. After a failure it retries every minute, and it measures again within seconds after the device clock was set or the machine slept. All service timestamps use the corrected time, including registrations, read receipts and APNs tokens. The system clock is never changed. Without an answer the last correction stays in use, or the device clock if there was none. Independently, posts dated up to two minutes ahead are accepted; event IDs are remembered for at least 12 minutes past the post's own time, so they alert once.

Two consecutive offsets of 5 seconds or more in the same direction log one line to stderr with the offset only. If `PUSH_ADMIN_PUBKEY` (optional, 64 hex digits) is set, every installation registered by that account also gets a plain notification in its own language, at most once in 24 hours for the same problem, and one more when the offset is below 2 seconds again. The `clock_alert` table keeps this across restarts. These notices carry no badge or event: the unread count stays, and a tap only opens the app. Like other alerts they show no banner while the app is in the foreground. One hour without a usable measurement is logged once.

`nosnya-push --check-clock` measures once, prints the offset and exits. It reads no keys or database and contacts no relay.
