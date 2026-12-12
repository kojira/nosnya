# Nosnya push — local integration

The notification service is a separate Rust binary. It watches **only** `wss://x.kojira.io/`, `wss://n.kojira.io/` and `wss://r.kojira.io/` (the last requires a Japanese source IP). A reply/mention (`p` on kind 1 or 42) or selected channel message (`root` on kind 42) has to reach at least one of those relays. Events available only elsewhere do not trigger alerts. Normal app routing remains independent: NIP-65 `read` is for receiving replies, `write` for publishing one's own posts. Push does not change those lists or ask the app to broadcast anything. Opening the event uses normal app retrieval, so the event might not be available on the user's relays.

## Local test

From this directory, with `nak` on PATH:

```sh
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked -- --include-ignored
```

The integration test starts three disposable loopback `nak serve` processes, an HTTP API and a local APNs sink on ephemeral ports. It rejects a signed request attempting to add a fourth endpoint. For manual testing set `APNS_MODE=mock` and `PUSH_URL=https://example.invalid/register` and run `cargo run --locked` in a protected disposable directory (use `--manifest-path` if needed). Mock mode **only** uses loopback: relay ports 17881–17883, HTTP APNs sink 8788. The API listener is `127.0.0.1:8787`; `PUSH_URL` is the exact public HTTPS URL bound to the authorization proof, not a destination for the daemon.

## Registration and delivery

- `POST /register`: NIP-98 `Authorization: Nostr <base64(event JSON)>` signed by the account, bound to POST, URL and SHA-256 of the exact request body. Only within 60 seconds, once per event. Body: `token` (hex APNs token), `secret` (random installation capability, 32 bytes lowercase hex), `nonce` (fresh random 32 bytes lowercase hex), `language` (`ja`/`en`) and `channels` (at most 256 channel IDs). No relay field. Successful requests return 204.
- `POST /revoke`: JSON containing only `secret`; idempotent even after logout. The device holds the capability in Keychain. Failed revocations are retried on foreground. Already dispatched notifications cannot be recalled.
- Keep `registrations.sqlite` private: it links account public keys, device tokens and selected channels. It also contains hashed installation capabilities, proof and deduplication IDs, not post bodies. Use a dedicated unprivileged account, restricted working directory and `umask 077`. Do not log bodies, authorization headers or APNs request paths. The payload contains a generic localized alert, event ID, optional channel and registration revision. Mute lists are not uploaded; muted users may trigger a generic alert.
- One connection per monitored relay, subscriptions batched by 200 targets, indexed fan-out, queue of 4096 and at most 16 APNs workers. Best effort: 120-second event window, short subscription rebuild gaps, relay subscription limits, queue saturation and failed sends can cause missed alerts. HTTP 410 removes that revision. No durable notification queue. Add rate limits before exposing any API; registration authenticates the Nostr account, not device attestation.

## Real device prerequisites (not enabled by default)

1. Configure HTTPS reverse proxy for `/register` and `/revoke`; avoid request logging and redirects. Use separate databases for sandbox and production. Set `PUSH_URL` to the HTTPS registration URL. Keep the APNs `.p8` outside the repo; supply `APNS_KEY_FILE`, `APNS_KEY_ID`, `APNS_TEAM_ID`, `APNS_MODE=sandbox` or `production`. The APNs topic is the app bundle ID.
2. Enable Push Notifications for the App ID, update provisioning profiles, add the appropriate `aps-environment` entitlement to the app via XcodeGen, and set the `NOSNYA_PUSH_URL` build setting to the matching registration URL. Development uses sandbox; Ad Hoc and TestFlight use production. Without a URL the settings link is absent and the app requests no token. No silent background mode is required.
3. Test permissions, revocation, account switching, expired tokens and notification taps on a physical device before rollout. No production endpoint, credentials or Apple account changes are part of this local implementation.
