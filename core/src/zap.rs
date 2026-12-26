//! Zaps (NIP-57) and Nostr Wallet Connect (NIP-47).
//!
//! Flow: the recipient's lud16 / lud06 -> LNURL-pay endpoint (`allowsNostr`,
//! `nostrPubkey`) -> a signed kind 9734 zap request -> the callback returns a
//! bolt11 invoice -> pay it with NWC (`pay_invoice`), or hand it to a wallet app
//! (`lightning:` URL) on the device.

use std::time::Duration;

use nostr::nips::nip47::{Nip47Ciphers, NostrWalletConnectUri, PayInvoiceRequest, Request, Response};
use nostr::prelude::*;

#[derive(Debug, Clone)]
pub struct PayEndpoint {
    pub callback: String,
    pub min_msat: u64,
    pub max_msat: u64,
    pub allows_nostr: bool,
    pub nostr_pubkey: Option<String>,
    pub lnurl: String,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().tls_config(crate::tls::ureq_tls()).timeout_global(Some(Duration::from_secs(15))).http_status_as_error(false).build().into()
}

fn get_json(url: &str) -> Result<serde_json::Value, String> {
    let mut r = agent().get(url).call().map_err(|e| format!("通信できませんでした: {e}"))?;
    let status = r.status().as_u16();
    let body = r.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let v: serde_json::Value = serde_json::from_str(&body).map_err(|_| format!("応答を読めませんでした（HTTP {status}）"))?;
    if v.get("status").and_then(|s| s.as_str()) == Some("ERROR") {
        return Err(v.get("reason").and_then(|s| s.as_str()).unwrap_or("エラー").to_string());
    }
    Ok(v)
}

/// lud16 (name@domain) or lud06 (lnurl1...) -> the LNURL-pay URL.
pub fn lnurl_pay_url(lud: &str) -> Result<String, String> {
    let lud = lud.trim();
    if let Some((name, domain)) = lud.split_once('@') {
        if name.is_empty() || domain.is_empty() {
            return Err("ライトニングアドレスが正しくありません".into());
        }
        let scheme = if domain.ends_with(".onion") || domain.starts_with("localhost") || domain.starts_with("127.0.0.1") { "http" } else { "https" };
        return Ok(format!("{scheme}://{domain}/.well-known/lnurlp/{name}"));
    }
    let lower = lud.to_lowercase();
    if lower.starts_with("lnurl1") {
        let (_, data) = bech32_decode(&lower).ok_or("LNURL を読めませんでした")?;
        return String::from_utf8(data).map_err(|_| "LNURL を読めませんでした".into());
    }
    if lower.starts_with("https://") || lower.starts_with("http://") {
        return Ok(lud.to_string());
    }
    Err("ライトニングアドレスが正しくありません".into())
}

/// Minimal bech32 decoder (LNURL strings are longer than the 90-char BIP-173 limit).
fn bech32_decode(s: &str) -> Option<(String, Vec<u8>)> {
    const CHARSET: &str = "qpzry9x8gf2tvdw0s3jn54khce6mua7l";
    let pos = s.rfind('1')?;
    let hrp = s[..pos].to_string();
    let data: Vec<u8> = s[pos + 1..].chars().map(|c| CHARSET.find(c).map(|i| i as u8)).collect::<Option<_>>()?;
    if data.len() < 6 {
        return None;
    }
    let data = &data[..data.len() - 6];
    let mut acc: u32 = 0;
    let mut bits = 0;
    let mut out = vec![];
    for v in data {
        acc = (acc << 5) | *v as u32;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    Some((hrp, out))
}

fn bech32_encode(hrp: &str, data: &[u8]) -> String {
    const CHARSET: &[u8] = b"qpzry9x8gf2tvdw0s3jn54khce6mua7l";
    let mut five = vec![];
    let mut acc: u32 = 0;
    let mut bits = 0;
    for b in data {
        acc = (acc << 8) | *b as u32;
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            five.push(((acc >> bits) & 31) as u8);
        }
    }
    if bits > 0 {
        five.push(((acc << (5 - bits)) & 31) as u8);
    }
    let polymod = |values: &[u8]| -> u32 {
        let gen = [0x3b6a57b2u32, 0x26508e6d, 0x1ea119fa, 0x3d4233dd, 0x2a1462b3];
        let mut chk: u32 = 1;
        for v in values {
            let b = chk >> 25;
            chk = ((chk & 0x1ffffff) << 5) ^ *v as u32;
            for (i, g) in gen.iter().enumerate() {
                if (b >> i) & 1 == 1 {
                    chk ^= g;
                }
            }
        }
        chk
    };
    let mut v: Vec<u8> = hrp.bytes().map(|c| c >> 5).collect();
    v.push(0);
    v.extend(hrp.bytes().map(|c| c & 31));
    v.extend(&five);
    v.extend([0u8; 6]);
    let m = polymod(&v) ^ 1;
    let mut s = format!("{hrp}1");
    for b in &five {
        s.push(CHARSET[*b as usize] as char);
    }
    for i in 0..6 {
        s.push(CHARSET[((m >> (5 * (5 - i))) & 31) as usize] as char);
    }
    s
}

/// Fetch the LNURL-pay parameters.
pub fn pay_endpoint(lud: &str) -> Result<PayEndpoint, String> {
    let url = lnurl_pay_url(lud)?;
    let v = get_json(&url)?;
    let callback = v.get("callback").and_then(|c| c.as_str()).ok_or("ライトニングアドレスの応答に callback がありません")?.to_string();
    Ok(PayEndpoint {
        callback,
        min_msat: v.get("minSendable").and_then(|x| x.as_u64()).unwrap_or(1000),
        max_msat: v.get("maxSendable").and_then(|x| x.as_u64()).unwrap_or(u64::MAX),
        allows_nostr: v.get("allowsNostr").and_then(|x| x.as_bool()).unwrap_or(false),
        nostr_pubkey: v.get("nostrPubkey").and_then(|x| x.as_str()).map(str::to_string),
        lnurl: bech32_encode("lnurl", url.as_bytes()),
    })
}

/// Unsigned kind 9734 zap request (NIP-57).
pub fn zap_request(recipient: &str, event_id: Option<&str>, amount_msat: u64, comment: &str, relays: &[String], lnurl: &str) -> Result<EventBuilder, String> {
    let pk = PublicKey::parse(recipient).map_err(|e| e.to_string())?;
    let mut tags = vec![
        Tag::parse(["p", pk.to_hex().as_str()]).map_err(|e| e.to_string())?,
        Tag::parse(["amount", amount_msat.to_string().as_str()]).map_err(|e| e.to_string())?,
        Tag::parse(["lnurl", lnurl]).map_err(|e| e.to_string())?,
    ];
    let mut r = vec!["relays".to_string()];
    r.extend(relays.iter().take(8).cloned());
    tags.push(Tag::parse(r).map_err(|e| e.to_string())?);
    if let Some(id) = event_id {
        tags.push(Tag::parse(["e", id]).map_err(|e| e.to_string())?);
    }
    Ok(EventBuilder::new(Kind::ZapRequest, comment).tags(tags))
}

/// Ask the LNURL callback for an invoice. `zap_request_json`: signed kind 9734 (None = plain LNURL payment).
pub fn fetch_invoice(ep: &PayEndpoint, amount_msat: u64, zap_request_json: Option<&str>, comment: &str) -> Result<String, String> {
    if amount_msat < ep.min_msat || amount_msat > ep.max_msat {
        return Err(format!("金額は {}〜{} sats の間で指定してください", ep.min_msat.div_ceil(1000), ep.max_msat / 1000));
    }
    let mut u = url::Url::parse(&ep.callback).map_err(|e| e.to_string())?;
    {
        let mut q = u.query_pairs_mut();
        q.append_pair("amount", &amount_msat.to_string());
        if let Some(z) = zap_request_json {
            q.append_pair("nostr", z);
            q.append_pair("lnurl", &ep.lnurl);
        } else if !comment.is_empty() {
            q.append_pair("comment", comment);
        }
    }
    let v = get_json(u.as_str())?;
    v.get("pr").and_then(|p| p.as_str()).map(str::to_string).ok_or_else(|| "請求書を受け取れませんでした".into())
}

/// All the bitcoin there will ever be, in msat. No invoice can ask for more.
const MAX_MSAT: u64 = 21_000_000 * 100_000_000_000;

/// A bolt11 invoice whose amount cannot be read (not an invoice, or an impossible amount).
#[derive(Debug, PartialEq)]
pub struct BadInvoice;

/// Amount (msat) in a bolt11 invoice's human-readable part; None when it names no amount.
pub fn invoice_msat(invoice: &str) -> Result<Option<u64>, BadInvoice> {
    let s = invoice.to_lowercase();
    let s = s.strip_prefix("lightning:").unwrap_or(&s);
    let hrp = &s[..s.rfind('1').ok_or(BadInvoice)?];
    let rest = ["lnbcrt", "lntbs", "lntb", "lnbc"].iter().find_map(|p| hrp.strip_prefix(p)).ok_or(BadInvoice)?;
    if rest.is_empty() {
        return Ok(None);
    }
    // 1 BTC = 1e11 msat
    let (num, mult) = match rest.as_bytes()[rest.len() - 1] {
        b'm' => (&rest[..rest.len() - 1], 100_000_000),
        b'u' => (&rest[..rest.len() - 1], 100_000),
        b'n' => (&rest[..rest.len() - 1], 100),
        b'p' => (rest[..rest.len() - 1].strip_suffix('0').ok_or(BadInvoice)?, 1), // tenths of a msat
        _ => (rest, 100_000_000_000),
    };
    if !num.bytes().all(|b| b.is_ascii_digit()) {
        return Err(BadInvoice);
    }
    let msat = num.parse::<u64>().ok().and_then(|n| n.checked_mul(mult)).filter(|m| *m <= MAX_MSAT).ok_or(BadInvoice)?;
    Ok(Some(msat))
}

/// Amount (msat) encoded in a bolt11 invoice's human-readable part, if any.
pub fn bolt11_msat(invoice: &str) -> Option<u64> {
    invoice_msat(invoice).ok().flatten()
}

// ---- NIP-47 ----

pub fn parse_nwc(uri: &str) -> Result<NostrWalletConnectUri, String> {
    NostrWalletConnectUri::parse(uri.trim()).map_err(|_| "接続文字列（nostr+walletconnect://…）を読めませんでした".to_string())
}

/// Send one NWC request to the wallet's relay and wait for its response.
pub async fn nwc_call(uri: &NostrWalletConnectUri, req: Request, timeout: Duration) -> Result<Response, String> {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let relay = uri.relays.first().ok_or("接続文字列にリレーがありません")?.to_string();
    // NIP-44 if the wallet says so in its info event, else NIP-04
    let (mut ws, _) = tokio::time::timeout(Duration::from_secs(10), crate::tls::connect_ws(relay.as_str()))
        .await
        .map_err(|_| "ウォレットのリレーにつながりません（時間切れ）")?
        .map_err(|e| format!("ウォレットのリレーにつながりません: {e}"))?;
    let info_filter = serde_json::json!({"kinds": [13194], "authors": [uri.public_key.to_hex()], "limit": 1});
    ws.send(Message::text(format!("[\"REQ\",\"i\",{info_filter}]"))).await.map_err(|e| e.to_string())?;
    let mut cipher = Nip47Ciphers::NIP04;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    while let Ok(Some(Ok(m))) = tokio::time::timeout_at(deadline, ws.next()).await {
        let Message::Text(t) = m else { continue };
        if t.starts_with("[\"EOSE\"") {
            break;
        }
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(t.as_str()) {
            if let Some(tags) = v.get(2).and_then(|e| e.get("tags")).and_then(|t| t.as_array()) {
                for tg in tags {
                    if tg.get(0).and_then(|x| x.as_str()) == Some("encryption") && tg.get(1).and_then(|x| x.as_str()).unwrap_or("").contains("nip44_v2") {
                        cipher = Nip47Ciphers::NIP44V2;
                    }
                }
            }
        }
    }
    let ev = req.to_event(uri, cipher).map_err(|e| e.to_string())?;
    let me = Keys::new(uri.secret.clone()).public_key();
    let sub = serde_json::json!({"kinds": [23195], "authors": [uri.public_key.to_hex()], "#p": [me.to_hex()], "#e": [ev.id.to_hex()]});
    ws.send(Message::text(format!("[\"REQ\",\"r\",{sub}]"))).await.map_err(|e| e.to_string())?;
    ws.send(Message::text(format!("[\"EVENT\",{}]", ev.as_json()))).await.map_err(|e| e.to_string())?;
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        let m = match tokio::time::timeout_at(deadline, ws.next()).await {
            Ok(Some(Ok(m))) => m,
            Ok(_) => return Err("ウォレットのリレーとの接続が切れました".into()),
            Err(_) => return Err("ウォレットから応答がありません（時間切れ）".into()),
        };
        let Message::Text(t) = m else { continue };
        let v: serde_json::Value = match serde_json::from_str(t.as_str()) {
            Ok(v) => v,
            Err(_) => continue,
        };
        match v.get(0).and_then(|x| x.as_str()) {
            Some("OK") if v.get(2).and_then(|x| x.as_bool()) == Some(false) => {
                return Err(format!("ウォレットのリレーが受け付けませんでした: {}", v.get(3).and_then(|x| x.as_str()).unwrap_or("")));
            }
            Some("EVENT") => {
                let Some(e) = v.get(2) else { continue };
                let Ok(event) = Event::from_json(e.to_string()) else { continue };
                // the response is encrypted the same way the wallet chose; try both
                let r = Response::from_event(uri, &event, cipher).or_else(|_| Response::from_event(uri, &event, if cipher == Nip47Ciphers::NIP04 { Nip47Ciphers::NIP44V2 } else { Nip47Ciphers::NIP04 }));
                let _ = ws.close(None).await;
                return r.map_err(|e| format!("ウォレットの応答を読めませんでした: {e}"));
            }
            _ => {}
        }
    }
}

pub async fn nwc_pay(uri: &NostrWalletConnectUri, invoice: &str) -> Result<String, String> {
    let r = nwc_call(uri, Request::pay_invoice(PayInvoiceRequest::new(invoice)), Duration::from_secs(60)).await?;
    if let Some(e) = &r.error {
        return Err(format!("ウォレットが支払えませんでした: {}", e.message));
    }
    r.to_pay_invoice().map(|p| p.preimage).map_err(|e| e.to_string())
}

/// Balance in msat.
pub async fn nwc_balance(uri: &NostrWalletConnectUri) -> Result<u64, String> {
    let r = nwc_call(uri, Request::get_balance(), Duration::from_secs(20)).await?;
    if let Some(e) = &r.error {
        return Err(e.message.clone());
    }
    r.to_get_balance().map(|b| b.balance).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lud16_url() {
        assert_eq!(lnurl_pay_url("kojira@walletofsatoshi.com").unwrap(), "https://walletofsatoshi.com/.well-known/lnurlp/kojira");
        assert!(lnurl_pay_url("nope").is_err());
    }

    #[test]
    fn lnurl_roundtrip() {
        let url = "https://example.com/.well-known/lnurlp/alice";
        let enc = bech32_encode("lnurl", url.as_bytes());
        assert!(enc.starts_with("lnurl1"));
        assert_eq!(lnurl_pay_url(&enc).unwrap(), url);
        // LUD-01 example
        let ex = "LNURL1DP68GURN8GHJ7UM9WFMXJCM99E3K7MF0V9CXJ0M385EKVCENXC6R2C35XVUKXEFCV5MKVV34X5EKZD3EV56NYD3HXQURZEPEXEJXXEPNXSCRVWFNV9NXZCN9XQ6XYEFHVGCXXCMYXYMNSERXFQ5FNS";
        assert!(lnurl_pay_url(ex).unwrap().starts_with("https://service.com/api"));
    }

    #[test]
    fn invoice_amount() {
        assert_eq!(bolt11_msat("lnbc210n1pj..."), Some(21_000));
        assert_eq!(bolt11_msat("lnbc1m1xyz"), Some(100_000_000));
        assert_eq!(bolt11_msat("lnbc2500u1xyz"), Some(250_000_000));
        assert_eq!(bolt11_msat("lnbc1xyz"), None);
        assert_eq!(invoice_msat("lnbc1xyz"), Ok(None));
        assert_eq!(invoice_msat("LIGHTNING:LNBC10U1XYZ"), Ok(Some(1_000_000)));
        assert_eq!(invoice_msat("lnbc210p1xyz"), Ok(Some(21)));
        let huge = format!("lnbc{}1xyz", u64::MAX);
        for bad in ["", "1", "lnbc", "hello", "lnbcm1x", "lnbc+5m1x", "lnbc15p1x", "lnbcあ1x", "lnbc21000001000m1x", "lnbc999999999999999999999991x", huge.as_str()] {
            assert_eq!(invoice_msat(bad), Err(BadInvoice), "{bad}");
        }
    }

    #[test]
    fn zap_request_tags() {
        let me = Keys::generate();
        let to = Keys::generate().public_key().to_hex();
        let ev = zap_request(&to, Some(&"a".repeat(64)), 21000, "nice", &["wss://yabu.me".into()], "lnurl1xyz").unwrap().finalize(&me).unwrap();
        assert_eq!(ev.kind, Kind::ZapRequest);
        let tags: Vec<Vec<String>> = ev.tags.iter().map(|t| t.as_slice().to_vec()).collect();
        assert!(tags.contains(&vec!["amount".into(), "21000".into()]));
        assert!(tags.contains(&vec!["relays".into(), "wss://yabu.me".into()]));
        assert!(tags.iter().any(|t| t[0] == "e"));
        assert_eq!(ev.content, "nice");
    }
}
