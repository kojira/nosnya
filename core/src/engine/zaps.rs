//! Zap receipts (NIP-57 kind 9735). A receipt is signed by the recipient's
//! wallet server; who paid and what they wrote is in the zap request (kind 9734)
//! inside its `description` tag. Totals, notifications and the breakdown all
//! read receipts here, so a receipt that does not check out counts nowhere.
use super::*;
use crate::store::FeedNote;
use std::collections::HashSet;

/// Longest `description` we parse and verify.
const DESCRIPTION_MAX: usize = 32 * 1024;
/// Longest comment handed to the app (characters).
const COMMENT_MAX: usize = 1000;
/// Receipts read for one note.
const RECEIPTS_MAX: u32 = 2000;
const CACHE_RECEIPTS_MAX: usize = 10_000;

/// What a receipt says, once checked.
#[derive(Debug, PartialEq)]
pub(super) struct ZapReceipt {
    pub sender: String,
    /// None: the invoice names no amount
    pub msat: Option<u64>,
    pub comment: String,
    pub target: Option<String>,
    pub anonymous: bool,
    pub(super) invoice: String,
}

/// receipt id -> what it says (None: it does not check out)
pub(super) type ReceiptCache = Mutex<HashMap<String, Option<Arc<ZapReceipt>>>>;

/// The Zap of a notification row.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct ZapInfo {
    /// None: the invoice names no amount
    pub msat: Option<u64>,
    /// sent without a name: `pubkey` is a throwaway key
    pub anonymous: bool,
}

/// One Zap on a note (for the "who zapped" list).
#[derive(uniffi::Record, Clone, PartialEq)]
pub struct Zapper {
    /// the receipt's id: one person may zap several times
    pub id: String,
    pub pubkey: String,
    pub name: String,
    pub picture: Option<String>,
    pub zap: ZapInfo,
    pub comment: String,
    pub created_at: u64,
    pub mine: bool,
}

/// Whole sats of several Zaps: added up in msat first, so parts of a sat count.
#[uniffi::export]
pub fn zap_sum_sats(msats: Vec<u64>) -> u64 {
    msats.into_iter().fold(0u64, u64::saturating_add) / 1000
}

fn values<'a>(tags: &'a [Vec<String>], name: &'a str) -> impl DoubleEndedIterator<Item = &'a str> {
    tags.iter().filter(move |t| t.first().is_some_and(|k| k == name)).filter_map(|t| t.get(1).map(String::as_str))
}

pub(super) fn read_receipt(n: &FeedNote) -> Option<ZapReceipt> {
    if n.kind != 9735 {
        return None;
    }
    let description = values(&n.tags, "description").next().filter(|d| d.len() <= DESCRIPTION_MAX)?;
    let invoice = values(&n.tags, "bolt11").next()?.to_lowercase();
    let msat = crate::zap::invoice_msat(&invoice).ok()?;
    let request = Event::from_json(description).ok().filter(|e| e.kind == Kind::ZapRequest)?;
    let tags: Vec<Vec<String>> = request.tags.iter().map(|t| t.as_slice().to_vec()).collect();
    let recipient = values(&n.tags, "p").next()?;
    let target = values(&n.tags, "e").next_back();
    if values(&tags, "p").next() != Some(recipient) || values(&tags, "e").next_back() != target {
        return None;
    }
    if let (Some(asked), Some(paid)) = (values(&tags, "amount").next(), msat) {
        if asked.parse::<u64>() != Ok(paid) {
            return None;
        }
    }
    // the costly part last
    request.verify().ok()?;
    Some(ZapReceipt {
        sender: request.pubkey.to_hex(),
        msat,
        comment: request.content.trim().to_string(),
        target: target.map(str::to_string),
        anonymous: tags.iter().any(|t| t.first().is_some_and(|k| k == "anon")),
        invoice,
    })
}

impl ZapReceipt {
    pub(super) fn info(&self) -> ZapInfo {
        ZapInfo { msat: self.msat, anonymous: self.anonymous }
    }

    pub(super) fn shown_comment(&self) -> String {
        self.comment.chars().take(COMMENT_MAX).collect()
    }
}

impl Engine {
    /// What a receipt says; checked once per id (it carries a signature).
    pub(super) fn zap_receipt(&self, n: &FeedNote) -> Option<Arc<ZapReceipt>> {
        if let Some(r) = self.zap_receipts.lock().unwrap().get(&n.id) {
            return r.clone();
        }
        let r = read_receipt(n).map(Arc::new);
        let mut cache = self.zap_receipts.lock().unwrap();
        if cache.len() >= CACHE_RECEIPTS_MAX {
            cache.clear();
        }
        cache.insert(n.id.clone(), r.clone());
        r
    }

    /// Receipts as Zaps by their senders: `pubkey` and `content` become the
    /// sender's key and comment. Withdrawn ones, and further receipts for the same
    /// invoice, are dropped; so are ones that do not check out, unless
    /// `keep_unread` (an event opened by its id is shown as it is).
    /// Other kinds pass through.
    pub(super) fn zaps_by_sender(&self, notes: Vec<FeedNote>, keep_unread: bool) -> (Vec<FeedNote>, HashMap<String, Arc<ZapReceipt>>) {
        let mut zaps = HashMap::new();
        let mut invoices = HashSet::new();
        let notes = notes
            .into_iter()
            .filter_map(|mut n| {
                if n.kind != 9735 {
                    return Some(n);
                }
                if self.is_deleted(&n.id, &n.pubkey) {
                    return None;
                }
                let Some(z) = self.zap_receipt(&n) else { return keep_unread.then_some(n) };
                if !invoices.insert(z.invoice.clone()) {
                    return None;
                }
                n.pubkey = z.sender.clone();
                n.content = z.comment.clone();
                zaps.insert(n.id.clone(), z);
                Some(n)
            })
            .collect();
        (notes, zaps)
    }

    /// The Zaps on a note that count, oldest first.
    fn zaps_on(&self, id: &str) -> Vec<(FeedNote, Arc<ZapReceipt>)> {
        let notes = self.store.feed(&serde_json::json!({"kinds": [9735], "#e": [id]}), RECEIPTS_MAX, None).unwrap_or_default();
        let mutes = self.mutes();
        let (notes, mut zaps) = self.zaps_by_sender(notes, false);
        notes
            .into_iter()
            .filter(|n| !mutes.hides(&n.pubkey, &n.content))
            .filter_map(|n| zaps.remove(&n.id).map(|z| (n, z)))
            .filter(|(_, z)| z.target.as_deref() == Some(id))
            .collect()
    }
}

#[uniffi::export]
impl Engine {
    /// Zaps on a note: how many, total sats, did I zap.
    pub fn note_zaps(&self, id: String) -> ZapTotal {
        let me = self.my_pubkey();
        let zaps = self.zaps_on(&id);
        ZapTotal {
            count: zaps.len() as u32,
            sats: zap_sum_sats(zaps.iter().filter_map(|(_, z)| z.msat).collect()),
            mine: me.is_some() && zaps.iter().any(|(_, z)| Some(&z.sender) == me.as_ref()),
        }
    }

    /// Who zapped a note, largest first, then newest first. One row per Zap.
    pub fn note_zappers(&self, id: String) -> Vec<Zapper> {
        let me = self.my_pubkey();
        let mut zaps = self.zaps_on(&id);
        self.fetch_profiles(zaps.iter().filter(|(_, z)| !z.anonymous).map(|(_, z)| z.sender.as_str()));
        zaps.sort_by_key(|(n, z)| std::cmp::Reverse((z.msat, n.created_at)));
        zaps.into_iter()
            .map(|(n, z)| Zapper {
                id: n.id,
                name: self.zapper_name(&z),
                picture: if z.anonymous { None } else { self.picture_of(&z.sender) },
                zap: z.info(),
                comment: z.shown_comment(),
                created_at: n.created_at,
                mine: me.as_ref() == Some(&z.sender),
                pubkey: n.pubkey,
            })
            .collect()
    }
}

impl Engine {
    pub(super) fn zapper_name(&self, z: &ZapReceipt) -> String {
        if z.anonymous { "匿名".into() } else { self.name_of(&z.sender) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "1pvjluezpp5";

    /// A made-up invoice; the part after the last "1" never has a "1" (bech32).
    fn invoice(amount: &str, n: u64) -> String {
        format!("lnbc{amount}{BODY}{}", n.to_string().replace('1', "x"))
    }

    fn tag(v: &[&str]) -> Tag {
        Tag::parse(v.iter().copied()).unwrap()
    }

    struct Zaps {
        e: Arc<Engine>,
        me: Keys,
        wallet: Keys,
        note: String,
        at: std::cell::Cell<u64>,
    }

    impl Zaps {
        fn new() -> Self {
            let me = Keys::generate();
            let dir = std::env::temp_dir().join(format!("nosnya-zaps-{}", me.public_key()));
            let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
            e.set_fallback_relays(vec!["ws://localhost:1/".into()]);
            e.configure_cluster(false);
            *e.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
            let ev = EventBuilder::new(Kind::TextNote, "zapped post").finalize(&me).unwrap();
            e.store.ingest_own_event(&ev.as_json()).unwrap();
            let at = std::cell::Cell::new(Timestamp::now().as_secs() - 1000);
            Zaps { e, me, wallet: Keys::generate(), note: ev.id.to_hex(), at }
        }

        fn request(&self, from: &Keys, comment: &str, tags: &[&[&str]]) -> String {
            let me = self.me.public_key().to_hex();
            let b = EventBuilder::new(Kind::ZapRequest, comment).tag(tag(&["p", &me])).tags(tags.iter().map(|t| tag(t)));
            b.finalize(from).unwrap().as_json()
        }

        /// Stores a receipt; each is one second newer than the last.
        fn receipt(&self, invoice: &str, description: &str, tags: &[&[&str]]) -> String {
            self.at.set(self.at.get() + 1);
            let me = self.me.public_key().to_hex();
            let b = EventBuilder::new(Kind::ZapReceipt, "")
                .tag(tag(&["p", &me]))
                .tag(tag(&["bolt11", invoice]))
                .tag(tag(&["description", description]))
                .tags(tags.iter().map(|t| tag(t)))
                .custom_created_at(Timestamp::from(self.at.get()));
            let ev = b.finalize(&self.wallet).unwrap();
            self.e.store.ingest_own_event(&ev.as_json()).unwrap();
            ev.id.to_hex()
        }

        /// A good Zap on the note.
        fn zap(&self, from: &Keys, amount: &str, comment: &str) -> String {
            let e: &[&str] = &["e", &self.note];
            self.receipt(&invoice(amount, self.at.get()), &self.request(from, comment, &[e]), &[e])
        }

        fn notifications(&self) -> Vec<FeedRow> {
            self.e.feed("notifications".into(), 100, None)
        }

        fn total(&self) -> (u32, u64, bool) {
            let t = self.e.note_zaps(self.note.clone());
            (t.count, t.sats, t.mine)
        }

        /// Totals, breakdown, notifications and the badge agree on the count.
        fn check_count(&self, n: usize) {
            assert_eq!(self.total().0 as usize, n);
            assert_eq!(self.e.note_zappers(self.note.clone()).len(), n);
            assert_eq!(self.notifications().len(), n);
            assert_eq!(self.e.unread_notifications(0) as usize, n);
        }
    }

    #[test]
    fn zap_shows_sender_amount_comment_and_post() {
        let z = Zaps::new();
        let from = Keys::generate();
        z.zap(&from, "10u", "thanks https://example.com/a.png");
        z.check_count(1);
        assert_eq!(z.total(), (1, 1000, false));
        let r = z.notifications().remove(0);
        assert_eq!(r.pubkey, from.public_key().to_hex());
        assert_eq!(r.zap, Some(ZapInfo { msat: Some(1_000_000), anonymous: false }));
        assert_eq!(r.content, "thanks https://example.com/a.png");
        assert!(r.segments.is_empty()); // nothing of a stranger's is loaded
        assert_eq!(r.target.as_deref(), Some(z.note.as_str()));
        assert_eq!(r.target_content.as_deref(), Some("zapped post"));
        assert!(z.e.asked_profiles.lock().unwrap().contains(&from.public_key().to_hex()));
        assert!(!z.e.asked_profiles.lock().unwrap().contains(&z.wallet.public_key().to_hex()));
    }

    #[test]
    fn receipts_that_do_not_check_out_count_nowhere() {
        let z = Zaps::new();
        let from = Keys::generate();
        let other = "a".repeat(64);
        let e: &[&str] = &["e", &z.note];
        let inv = |n: u64| invoice("10u", n);
        let good = z.request(&from, "hi", &[e]);
        let mut v: serde_json::Value = serde_json::from_str(&good).unwrap();
        v["content"] = "changed".into();
        z.receipt(&inv(1), &v.to_string(), &[e]);
        let mut v: serde_json::Value = serde_json::from_str(&good).unwrap();
        v["sig"] = "0".repeat(128).into();
        z.receipt(&inv(2), &v.to_string(), &[e]);
        // someone else's name on a request they did not sign
        let mut v: serde_json::Value = serde_json::from_str(&good).unwrap();
        v["pubkey"] = z.me.public_key().to_hex().into();
        z.receipt(&inv(3), &v.to_string(), &[e]);
        // another recipient, another post, a post only one side names, another amount
        let p = EventBuilder::new(Kind::ZapRequest, "").tag(tag(&["p", &other])).tag(tag(e)).finalize(&from).unwrap();
        z.receipt(&inv(4), &p.as_json(), &[e]);
        z.receipt(&inv(5), &z.request(&from, "", &[&["e", &other]]), &[e]);
        z.receipt(&inv(6), &z.request(&from, "", &[]), &[e]);
        z.receipt(&inv(7), &z.request(&from, "", &[e]), &[]);
        z.receipt(&inv(8), &z.request(&from, "", &[e, &["amount", "999"]]), &[e]);
        z.receipt(&inv(9), &z.request(&from, "", &[e, &["amount", "x"]]), &[e]);
        // not a zap request, not an event
        let note = EventBuilder::new(Kind::TextNote, "").tag(tag(&["p", &z.me.public_key().to_hex()])).tag(tag(e)).finalize(&from).unwrap();
        z.receipt(&inv(10), &note.as_json(), &[e]);
        for (i, bad) in ["", "{", "[]", "null", "{\"kind\":9734}"].iter().enumerate() {
            z.receipt(&inv(20 + i as u64), bad, &[e]);
        }
        // too long, and invoices that cannot be
        z.receipt(&inv(30), &z.request(&from, &"x".repeat(DESCRIPTION_MAX), &[e]), &[e]);
        for bad in ["", "hello", "lnbc18446744073709551615m1x", "lnbc99999999999999999999999991x", "lnbc21000001000m1x"] {
            z.receipt(bad, &good, &[e]);
        }
        // all of them were stored, and were refused by the check
        let stored = z.e.store.feed(&serde_json::json!({"kinds": [9735]}), 100, None).unwrap();
        assert_eq!(stored.len(), 21);
        z.check_count(0);
        assert_eq!(z.total(), (0, 0, false));
        // the same request and invoices without the fault count
        z.receipt(&inv(1), &good, &[e]);
        z.receipt(&inv(8), &z.request(&from, "", &[e, &["amount", "1000000"]]), &[e]);
        z.check_count(2);
    }

    #[test]
    fn breakdown_is_largest_then_newest_and_sums_parts_of_a_sat() {
        let z = Zaps::new();
        let (a, b) = (Keys::generate(), Keys::generate());
        let small = z.zap(&a, "5n", ""); // half a sat
        let none = z.zap(&b, "", "no amount");
        let old = z.zap(&a, "10u", "first");
        let new = z.zap(&a, "10u", "second");
        let half = z.zap(&b, "5n", "");
        let mine = z.zap(&z.me, "20u", "");
        let rows = z.e.note_zappers(z.note.clone());
        let ids: Vec<_> = rows.iter().map(|r| r.id.clone()).collect();
        assert_eq!(ids, [mine, new, old, half, small, none]);
        assert_eq!(rows.last().unwrap().zap.msat, None);
        assert_eq!(rows.iter().map(|r| r.mine).collect::<Vec<_>>(), [true, false, false, false, false, false]);
        assert_eq!(z.total(), (6, 4001, true));
        // our own Zap is not news to us
        assert_eq!(z.notifications().len(), 5);
        assert_eq!(z.e.unread_notifications(0), 5);
        assert_eq!(zap_sum_sats(vec![u64::MAX, u64::MAX]), u64::MAX / 1000);
    }

    #[test]
    fn one_invoice_counts_once() {
        let z = Zaps::new();
        let e: &[&str] = &["e", &z.note];
        let d = z.request(&Keys::generate(), "", &[e]);
        z.receipt(&format!("lnbc10u{BODY}"), &d, &[e]);
        z.receipt(&format!("LNBC10U{}", BODY.to_uppercase()), &d, &[e]);
        z.check_count(1);
        assert_eq!(z.total().1, 1000);
    }

    #[test]
    fn anonymous_zap_has_no_name_and_no_profile_request() {
        let z = Zaps::new();
        let once = Keys::generate();
        let e: &[&str] = &["e", &z.note];
        z.receipt(&format!("lnbc10u{BODY}"), &z.request(&once, "secret", &[e, &["anon"]]), &[e]);
        z.check_count(1);
        let r = z.notifications().remove(0);
        assert_eq!((r.author.as_str(), r.picture, r.zap.unwrap().anonymous), ("匿名", None, true));
        assert_eq!(z.e.note_zappers(z.note.clone())[0].name, "匿名");
        assert!(!z.e.asked_profiles.lock().unwrap().contains(&once.public_key().to_hex()));
    }

    #[test]
    fn muted_senders_and_words_leave_everything_until_unmuted() {
        let z = Zaps::new();
        let (a, b) = (Keys::generate(), Keys::generate());
        z.zap(&a, "10u", "hello");
        z.zap(&b, "20u", "buy SPAM now");
        z.check_count(2);
        z.e.set_muted_local(a.public_key().to_hex(), true).unwrap();
        z.check_count(1);
        assert_eq!(z.total().1, 2000);
        z.e.set_muted_local(a.public_key().to_hex(), false).unwrap();
        z.e.local_mutes.lock().unwrap().words.push("spam".into());
        z.e.mutes_changed();
        z.check_count(1);
        assert_eq!(z.total().1, 1000);
    }

    #[test]
    fn profile_zap_is_a_notification_without_a_post() {
        let z = Zaps::new();
        let from = Keys::generate();
        z.receipt(&format!("lnbc210n{BODY}"), &z.request(&from, "nice", &[&["amount", "21000"]]), &[]);
        let r = z.notifications().remove(0);
        assert_eq!((r.pubkey, r.target, r.content.as_str()), (from.public_key().to_hex(), None, "nice"));
        assert_eq!(z.e.unread_notifications(0), 1);
        assert_eq!(z.total().0, 0);
    }
}
