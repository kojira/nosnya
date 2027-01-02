use super::*;
use futures_util::{SinkExt, StreamExt};
use nostr::nips::nip46::{NostrConnectMessage, NostrConnectRequest, NostrConnectResponse, ResponseResult};
use nostr::nips::{nip04, nip44};
use std::sync::atomic::AtomicUsize;
use tokio_tungstenite::tungstenite::Message;

/// As another app writes it: the steps of NIP-51, without our code.
fn sealed(k: &Keys, tags: &[Vec<String>]) -> String {
    nip44::encrypt(k.secret_key(), &k.public_key(), serde_json::to_string(tags).unwrap(), nip44::Version::V2).unwrap()
}

/// As another app reads it.
fn opened(k: &Keys, n: &FeedNote) -> Vec<Vec<String>> {
    serde_json::from_str(&nip44::decrypt(k.secret_key(), &k.public_key(), &n.content).unwrap()).unwrap()
}

fn go(w: &World, ev: &Event, to: Bookmarked) -> Result<(), String> {
    w.e.finish_bookmark(w.e.begin_bookmark(ev.id.to_hex(), to).unwrap()).map_err(|e| e.to_string())
}

fn shift(w: &World, ev: &Event, private: bool) -> Result<(), String> {
    w.e.finish_bookmark(w.e.begin_move_bookmark(format!("e:{}", ev.id.to_hex()), private).unwrap()).map_err(|e| e.to_string())
}

fn is(w: &World, ev: &Event) -> Bookmarked {
    w.e.bookmarked(ev.id.to_hex())
}

fn lists(w: &World) -> Vec<FeedNote> {
    w.sent().into_iter().filter(|n| n.kind == KIND_BOOKMARKS).collect()
}

fn rows(w: &World) -> Vec<(String, bool)> {
    w.e.bookmarks(100).items.into_iter().map(|b| (b.key[2..].to_string(), b.private)).collect()
}

/// What the relay has as the newest list, here as well.
fn have(w: &World, tags: &[Vec<String>], content: &str, at: u64) {
    put(&w.e, &[&w.list(KIND_BOOKMARKS, tags, content, at)]);
}

#[test]
fn private_ones_are_added_moved_and_removed_as_nip51_says() {
    let w = world("bmp-all");
    let (a, b, c) = (post(&w, "a"), post(&w, "b"), post(&w, "c"));
    let odd = [t(&["unknown", "1", "2"]), t(&["word"]), t(&["e", &"ab".repeat(32), "", "", "more"])];
    have(&w, &[t(&["alt", "x"]), e(&a)], &sealed(&w.me, &odd), 100);
    assert_eq!(rows(&w), [("ab".repeat(32), true), (a.id.to_hex(), false)]);
    assert_eq!(w.e.bookmarks(9).private, PrivateBookmarks::Listed);

    go(&w, &b, Bookmarked::Private).unwrap();
    assert_eq!([is(&w, &a), is(&w, &b), is(&w, &c)], [Bookmarked::Public, Bookmarked::Private, Bookmarked::No]);
    assert_eq!(rows(&w), [(b.id.to_hex(), true), ("ab".repeat(32), true), (a.id.to_hex(), false)]);
    // already so: nothing is signed
    go(&w, &b, Bookmarked::Private).unwrap();
    shift(&w, &a, true).unwrap();
    shift(&w, &b, false).unwrap();
    go(&w, &a, Bookmarked::No).unwrap();
    // the private part is the same to the byte when only the public one changes
    go(&w, &c, Bookmarked::Public).unwrap();

    let sent = lists(&w);
    let alt = t(&["alt", "x"]);
    let public: Vec<_> = sent.iter().map(|n| n.tags.clone()).collect();
    assert_eq!(public, [vec![alt.clone(), e(&a)], vec![alt.clone()], vec![alt.clone(), e(&b)], vec![alt.clone(), e(&b)], vec![alt, e(&b), e(&c)]]);
    let private: Vec<_> = sent.iter().map(|n| opened(&w.me, n)).collect();
    let with = |more: &[Vec<String>]| [&odd[..], more].concat();
    assert_eq!(private, [with(&[e(&b)]), with(&[e(&b), e(&a)]), with(&[e(&a)]), with(&[]), with(&[])]);
    assert_eq!(sent[3].content, sent[4].content);
    assert!(sent.iter().all(|n| !n.content.contains("?iv=") && !n.content.contains(&b.id.to_hex())));
}

#[test]
fn an_empty_private_part_leaves_no_content() {
    let w = world("bmp-empty");
    let a = post(&w, "a");
    go(&w, &a, Bookmarked::Private).unwrap();
    go(&w, &a, Bookmarked::No).unwrap();
    let sent = lists(&w);
    assert!(sent[0].tags.is_empty() && opened(&w.me, &sent[0]) == [e(&a)]);
    assert!(sent[1].tags.is_empty() && sent[1].content.is_empty());
}

#[test]
fn what_older_apps_wrote_is_read_and_written_anew() {
    let w = world("bmp-nip04");
    let (a, b) = (post(&w, "a"), post(&w, "b"));
    let old = nip04::encrypt(w.me.secret_key(), &w.me.public_key(), serde_json::to_string(&[e(&a)]).unwrap()).unwrap();
    assert!(old.contains("?iv="));
    have(&w, &[], &old, 100);
    assert_eq!(is(&w, &a), Bookmarked::Private);
    go(&w, &b, Bookmarked::Private).unwrap();
    assert_eq!(opened(&w.me, &lists(&w)[0]), [e(&a), e(&b)]);
}

#[test]
fn an_unreadable_private_part_is_never_replaced() {
    let w = world("bmp-broken");
    let (a, b) = (post(&w, "a"), post(&w, "b"));
    let seal = |text: &str| nip44::encrypt(w.me.secret_key(), &w.me.public_key(), text, nip44::Version::V2).unwrap();
    let broken = ["junk".to_string(), "junk?iv=AAAA".into(), sealed(&Keys::generate(), &[e(&b)]), seal("not json"), seal("{\"e\":1}"), seal("[[]]"), seal("[[\"e\",1]]")];
    for (i, content) in broken.iter().enumerate() {
        have(&w, &[e(&a)], content, 100 + i as u64);
        assert_eq!(w.e.bookmarks(9).private, PrivateBookmarks::Unread);
        for r in [go(&w, &b, Bookmarked::Private), go(&w, &b, Bookmarked::No), shift(&w, &a, true), shift(&w, &b, false)] {
            assert_eq!(r.unwrap_err(), PRIVATE_UNREAD);
        }
        assert_eq!([is(&w, &a), is(&w, &b)], [Bookmarked::Public, Bookmarked::No]);
    }
    assert!(lists(&w).is_empty());
    // a public one can still be added; the rest is kept
    go(&w, &b, Bookmarked::Public).unwrap();
    let sent = lists(&w);
    assert_eq!((&sent[0].tags, &sent[0].content), (&vec![e(&a), e(&b)], broken.last().unwrap()));
}

#[test]
fn one_in_both_parts_is_public_and_comes_off_both() {
    let w = world("bmp-both");
    let a = post(&w, "a");
    let both = |at| have(&w, &[e(&a)], &sealed(&w.me, &[e(&a)]), at);
    both(100);
    assert_eq!((is(&w, &a), rows(&w)), (Bookmarked::Public, vec![(a.id.to_hex(), false)]));
    go(&w, &a, Bookmarked::No).unwrap();
    let now = Timestamp::now().as_secs();
    both(now + 100);
    shift(&w, &a, true).unwrap();
    both(now + 200);
    shift(&w, &a, false).unwrap();
    let sent = lists(&w);
    assert!(sent[0].tags.is_empty() && sent[0].content.is_empty());
    assert!(sent[1].tags.is_empty() && opened(&w.me, &sent[1]) == [e(&a)]);
    assert!(sent[2].tags == [e(&a)] && sent[2].content.is_empty());
}

#[test]
fn making_one_public_leaves_private_additions_behind() {
    let w = world("bmp-public");
    let a = post(&w, "a");
    let tag = t(&["e", &a.id.to_hex(), "ws://192.168.0.9/", &a.pubkey.to_hex(), "my note"]);
    have(&w, &[], &sealed(&w.me, &[tag]), 100);
    shift(&w, &a, false).unwrap();
    assert_eq!(lists(&w)[0].tags, [e(&a)]);
}

#[test]
fn quick_private_taps_are_all_kept() {
    let w = world("bmp-quick");
    let posts: Vec<Event> = (0..4).map(|i| post(&w, &i.to_string())).collect();
    let mut tickets: Vec<u64> = posts.iter().map(|p| w.e.begin_bookmark(p.id.to_hex(), Bookmarked::Private).unwrap()).collect();
    tickets.push(w.e.begin_bookmark(posts[1].id.to_hex(), Bookmarked::No).unwrap());
    tickets.push(w.e.begin_move_bookmark(format!("e:{}", posts[2].id.to_hex()), false).unwrap());
    assert_eq!([0, 1, 2].map(|i| is(&w, &posts[i])), [Bookmarked::Private, Bookmarked::No, Bookmarked::Public]);
    std::thread::scope(|s| {
        for ticket in tickets.iter().rev() {
            let e = &w.e;
            s.spawn(move || e.finish_bookmark(*ticket).unwrap());
        }
    });
    let last = lists(&w).pop().unwrap();
    assert_eq!((last.tags.clone(), opened(&w.me, &last)), (vec![e(&posts[2])], vec![e(&posts[0]), e(&posts[3])]));
}

#[test]
fn a_private_change_needs_most_write_relays_and_room() {
    let w = world("bmp-limits");
    let a = post(&w, "a");
    // would fit into an event, but not into NIP-44
    w.list(KIND_BOOKMARKS, &[], &sealed(&w.me, &[t(&["x", &"y".repeat(MAX_PLAIN - 60)])]), 100);
    assert_eq!(go(&w, &a, Bookmarked::Private).unwrap_err(), TOO_BIG);
    // the other way round: too big once it is encrypted
    w.list(KIND_BOOKMARKS, &[t(&["x", &"y".repeat(60_000)])], &sealed(&w.me, &[t(&["x", &"y".repeat(50_000)])]), 200);
    assert_eq!(go(&w, &a, Bookmarked::Private).unwrap_err(), TOO_BIG);
    let up = w.e.pool.urls()[0].clone();
    let relays = [t(&["r", &up]), t(&["r", "ws://127.0.0.1:1"]), t(&["r", "ws://127.0.0.1:2"])];
    put(&w.e, &[&event(&w.me, 10002, &relays, Timestamp::now().as_secs())]);
    assert_eq!(go(&w, &a, Bookmarked::Private).unwrap_err(), NOT_READ);
    assert!(lists(&w).is_empty() && is(&w, &a) == Bookmarked::No);
}

#[test]
fn nothing_private_stays_after_a_logout_or_for_a_view_only_login() {
    let w = world("bmp-logout");
    let a = post(&w, "a");
    have(&w, &[], &sealed(&w.me, &[e(&a)]), 100);
    assert_eq!(rows(&w).len(), 1);
    w.e.keep_bookmarks(&HashSet::from([w.me.public_key().to_bytes()]));
    let key = w.e.store.note_key(&a.id.to_hex()).unwrap();
    assert!(w.e.shown.used(key).is_some());
    let waiting = w.e.begin_bookmark(a.id.to_hex(), Bookmarked::No).unwrap();
    w.e.logout();
    let work = &w.e.bookmarks;
    assert!(work.parts.lock().unwrap().known.is_empty() && work.cache.lock().unwrap().is_none() && w.e.shown.used(key).is_none());
    assert_eq!((rows(&w).len(), is(&w, &a)), (0, Bookmarked::No));
    for other in [Signer::Local(Keys::generate()), Signer::ReadOnly(w.me.public_key())] {
        w.e.set_mute_session(Some(other));
        assert_eq!((rows(&w).len(), is(&w, &a)), (0, Bookmarked::No));
    }
    assert_eq!(w.e.bookmarks(9).private, PrivateBookmarks::NoKey);
    assert_eq!(w.e.finish_bookmark(waiting).unwrap_err().to_string(), SWITCHED);
    w.e.set_mute_session(Some(Signer::Local(w.me.clone())));
    assert_eq!(is(&w, &a), Bookmarked::Private);
    assert!(lists(&w).is_empty());
}

#[test]
fn which_posts_are_private_is_not_written_down() {
    let w = world("bmp-shown");
    let (a, b) = (post(&w, "a"), post(&w, "b"));
    have(&w, &[e(&b)], &sealed(&w.me, &[e(&a)]), 100);
    w.e.keep_bookmarks(&HashSet::from([w.me.public_key().to_bytes()]));
    w.e.shown.settle(&w.e.store);
    w.e.shown.save();
    let file = crate::shown::Shown::open(std::path::Path::new(&w.e.data_dir), &w.e.store);
    let used = |ev: &Event| file.used(w.e.store.note_key(&ev.id.to_hex()).unwrap());
    assert!(used(&b).is_some() && used(&a).is_none());
}

// what the signer does when asked to decrypt or encrypt
const ANSWERS: usize = 0;
const REFUSES: usize = 1;
const SILENT: usize = 2;
/// encrypts something else than it was given
const WRONG: usize = 3;

struct FakeSigner {
    mood: Arc<AtomicUsize>,
    asked: Arc<Mutex<Vec<&'static str>>>,
}

impl FakeSigner {
    fn is(&self, mood: usize) {
        self.mood.store(mood, Ordering::Release);
    }

    /// what it was asked for since the last call
    fn asked(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

/// Logs `w` in with a remote signer that holds its key; it is given `patience` to answer.
fn remote(w: &World, patience: Duration) -> FakeSigner {
    let listener = w.rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let url = format!("ws://{}/", listener.local_addr().unwrap());
    let signer = FakeSigner { mood: Arc::default(), asked: Arc::default() };
    let (mood, asked, me) = (signer.mood.clone(), signer.asked.clone(), w.me.clone());
    w.rt.spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let Ok(mut ws) = tokio_tungstenite::accept_async(tcp).await else { continue };
            while let Some(Ok(m)) = ws.next().await {
                let Message::Text(m) = m else { continue };
                let v: serde_json::Value = serde_json::from_str(m.as_str()).unwrap();
                if v[0] != "EVENT" {
                    continue;
                }
                let ev = Event::from_json(v[1].to_string()).unwrap();
                let msg = NostrConnectMessage::from_json(me.nip44_decrypt(&ev.pubkey, &ev.content).unwrap()).unwrap();
                let id = msg.id().to_string();
                let mood = mood.load(Ordering::Acquire);
                let (name, result) = match msg.to_request().unwrap() {
                    NostrConnectRequest::SignEvent(u) => ("sign", ResponseResult::SignEvent(Box::new(u.finalize(&me).unwrap()))),
                    NostrConnectRequest::Nip44Encrypt { text, .. } => {
                        let text = if mood == WRONG { "[]".to_string() } else { text };
                        ("encrypt", ResponseResult::Nip44Encrypt { ciphertext: me.nip44_encrypt(&me.public_key(), &text).unwrap() })
                    }
                    NostrConnectRequest::Nip44Decrypt { ciphertext, .. } => ("decrypt", ResponseResult::Nip44Decrypt { plaintext: me.nip44_decrypt(&me.public_key(), &ciphertext).unwrap() }),
                    NostrConnectRequest::Nip04Decrypt { ciphertext, .. } => ("decrypt04", ResponseResult::Nip04Decrypt { plaintext: me.nip04_decrypt(&me.public_key(), &ciphertext).unwrap() }),
                    other => panic!("{other:?}"),
                };
                asked.lock().unwrap().push(name);
                let response = match mood {
                    SILENT if name != "sign" => continue,
                    REFUSES if name != "sign" => NostrConnectResponse::with_error("denied"),
                    _ => NostrConnectResponse::with_result(result),
                };
                let text = NostrConnectMessage::response(id, response).as_json();
                let back = EventBuilder::new(Kind::NostrConnect, me.nip44_encrypt(&ev.pubkey, &text).unwrap()).tag(Tag::public_key(ev.pubkey)).finalize(&me).unwrap();
                let _ = ws.send(Message::text(format!("[\"EVENT\",\"nip46\",{}]", back.as_json()))).await;
            }
        }
    });
    let session = crate::nip46::Session {
        client_secret: Keys::generate().secret_key().to_secret_hex(),
        signer_pubkey: hex_of(&w.me),
        user_pubkey: hex_of(&w.me),
        relays: vec![url],
    };
    let mut r = crate::nip46::restore(w.e.rt.handle(), &session).unwrap();
    r.patience = patience;
    w.e.set_mute_session(Some(Signer::Remote(Arc::new(r))));
    signer
}

const PATIENT: Duration = Duration::from_secs(30);

fn settled(w: &World) {
    until("read", || !w.e.bookmarks(9).loading && w.e.bookmarks(9).private != PrivateBookmarks::Reading);
}

#[test]
fn a_remote_signer_is_asked_once_and_only_for_the_list() {
    let w = world("bmp-remote");
    let (a, b, c) = (post(&w, "a"), post(&w, "b"), post(&w, "c"));
    let s = remote(&w, PATIENT);
    have(&w, &[e(&b)], &sealed(&w.me, &[e(&a)]), 100);
    // rows and menus never ask
    assert_eq!((is(&w, &a), w.e.bookmarks(9).private), (Bookmarked::No, PrivateBookmarks::Unread));
    std::thread::sleep(Duration::from_millis(300));
    assert!(s.asked().is_empty());
    for _ in 0..3 {
        w.e.open_bookmarks(50, false);
    }
    until("private", || w.e.bookmarks(9).private == PrivateBookmarks::Listed);
    settled(&w);
    w.e.open_bookmarks(50, true);
    settled(&w);
    assert_eq!((is(&w, &a), rows(&w).len(), s.asked()), (Bookmarked::Private, 2, vec!["decrypt"]));
    // a public change keeps what is known, and a private one knows what it wrote
    go(&w, &c, Bookmarked::Public).unwrap();
    go(&w, &b, Bookmarked::No).unwrap();
    assert_eq!(s.asked(), ["sign", "sign"]);
    shift(&w, &c, true).unwrap();
    go(&w, &a, Bookmarked::No).unwrap();
    assert_eq!(s.asked(), ["encrypt", "decrypt", "sign", "encrypt", "decrypt", "sign"]);
    assert_eq!(opened(&w.me, &lists(&w)[3]), [e(&c)]);
}

#[test]
fn a_refusal_is_final_until_the_next_tap() {
    let w = world("bmp-refused");
    let (a, b, c) = (post(&w, "a"), post(&w, "b"), post(&w, "c"));
    let s = remote(&w, PATIENT);
    have(&w, &[e(&b)], &sealed(&w.me, &[e(&a)]), 100);
    s.is(REFUSES);
    w.e.open_bookmarks(50, false);
    until("asked", || !s.asked.lock().unwrap().is_empty());
    settled(&w);
    w.e.open_bookmarks(50, true);
    settled(&w);
    assert_eq!((w.e.bookmarks(9).private, s.asked()), (PrivateBookmarks::Unread, vec!["decrypt"]));
    // two taps made before the answer: one question
    let taps = [&a, &c].map(|p| w.e.begin_bookmark(p.id.to_hex(), Bookmarked::Private).unwrap());
    for tap in taps {
        assert_eq!(w.e.finish_bookmark(tap).unwrap_err().to_string(), PRIVATE_UNREAD);
    }
    assert_eq!(s.asked(), ["decrypt"]);
    // only the public one can be taken off, and that is said
    assert_eq!(go(&w, &b, Bookmarked::No).unwrap_err(), ONLY_PUBLIC_OFF);
    assert_eq!(s.asked(), ["decrypt", "sign"]);
    let sent = lists(&w);
    assert!(sent.len() == 1 && sent[0].tags.is_empty() && opened(&w.me, &sent[0]) == [e(&a)]);
    // the row that says there are more
    s.is(ANSWERS);
    w.e.read_private_bookmarks();
    until("private", || is(&w, &a) == Bookmarked::Private);
    // it reads, but does not encrypt
    for mood in [REFUSES, WRONG] {
        s.is(mood);
        assert_eq!(go(&w, &c, Bookmarked::Private).unwrap_err(), NOT_ENCRYPTED);
    }
    assert_eq!((lists(&w).len(), is(&w, &c)), (1, Bookmarked::No));
}

#[test]
fn a_silent_signer_changes_nothing() {
    let w = world("bmp-silent");
    let (a, b) = (post(&w, "a"), post(&w, "b"));
    let s = remote(&w, Duration::from_secs(3));
    have(&w, &[], &nip04::encrypt(w.me.secret_key(), &w.me.public_key(), serde_json::to_string(&[e(&a)]).unwrap()).unwrap(), 100);
    s.is(SILENT);
    assert_eq!(go(&w, &b, Bookmarked::Private).unwrap_err(), PRIVATE_UNREAD);
    let before = s.asked().len();
    assert!(before > 0);
    // logged out while it thinks
    let tap = w.e.begin_bookmark(b.id.to_hex(), Bookmarked::Private).unwrap();
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| w.e.finish_bookmark(tap).unwrap_err().to_string());
        until("asked again", || !s.asked.lock().unwrap().is_empty());
        w.e.logout();
        assert_eq!(waiting.join().unwrap(), SWITCHED);
    });
    assert!(lists(&w).is_empty());
    assert!(s.asked().iter().all(|a| *a == "decrypt04"));
}
