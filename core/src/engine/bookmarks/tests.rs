use super::super::badge_edit::tests::{world, World};
use super::super::badges::tests::*;
use super::super::profile_refresh::tests::{relay, until};
use super::*;

fn say(k: &Keys, kind: u32, text: &str, tags: &[Vec<String>], at: u64) -> Event {
    let tags: Vec<Tag> = tags.iter().map(|t| Tag::parse(t.iter().map(String::as_str)).unwrap()).collect();
    EventBuilder::new(Kind::from(kind as u16), text).tags(tags).custom_created_at(Timestamp::from(at)).finalize(k).unwrap()
}

/// A post of somebody, here and on the relay.
fn post(w: &World, text: &str) -> Event {
    let ev = say(&Keys::generate(), 1, text, &[], 100);
    w.relay.lock().unwrap().push(ev.clone());
    put(&w.e, &[&ev]);
    ev
}

fn e(ev: &Event) -> Vec<String> {
    t(&["e", &ev.id.to_hex(), "", &ev.pubkey.to_hex()])
}

fn set(w: &World, ev: &Event, on: bool) -> Result<(), NosnyaError> {
    w.e.finish_bookmark(w.e.begin_bookmark(ev.id.to_hex(), to(on))?)
}

fn to(on: bool) -> Bookmarked {
    if on { Bookmarked::Public } else { Bookmarked::No }
}

fn marked(w: &World, ev: &Event) -> bool {
    w.e.bookmarked(ev.id.to_hex()) != Bookmarked::No
}

fn states(e: &Engine) -> Vec<BookmarkState> {
    e.bookmarks(100).items.into_iter().map(|b| b.state).collect()
}

#[test]
fn an_edit_leaves_everything_else_as_it_was() {
    let w = world("bm-keep");
    let (a, b) = (post(&w, "a"), post(&w, "b"));
    let old = [
        t(&["a", "30023:x:y", "wss://r.example", "more"]),
        t(&["e", &a.id.to_hex(), "wss://h.example", "", "x"]),
        t(&["unknown", "1", "2"]),
        t(&["word"]),
        t(&["e", "broken"]),
        t(&["e", &"ab".repeat(32)]),
    ];
    let ahead = Timestamp::now().as_secs() + 500;
    w.list(KIND_BOOKMARKS, &old, "secret?iv=1", ahead);
    set(&w, &b, true).unwrap();
    assert!(marked(&w, &a) && marked(&w, &b));
    // already so: nothing is signed
    set(&w, &b, true).unwrap();
    set(&w, &a, true).unwrap();
    // the private part cannot be read: the public one goes, and we are told
    assert_eq!(set(&w, &a, false).unwrap_err().to_string(), ONLY_PUBLIC_OFF);
    assert_eq!(set(&w, &a, false).unwrap_err().to_string(), PRIVATE_UNREAD);
    let sent = w.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].tags, [&old[..], &[e(&b)]].concat());
    assert_eq!(sent[1].tags, [&old[..1], &old[2..], &[e(&b)]].concat());
    assert!(sent.iter().all(|n| n.content == "secret?iv=1" && n.kind == KIND_BOOKMARKS));
    assert_eq!([sent[0].created_at, sent[1].created_at], [ahead + 1, ahead + 2]);
    assert_eq!(w.e.bookmarks(10).private, PrivateBookmarks::Unread);
}

#[test]
fn the_first_bookmark_makes_the_list() {
    let w = world("bm-first");
    let a = post(&w, "a");
    set(&w, &a, true).unwrap();
    assert_eq!(w.sent().iter().map(|n| (n.kind, n.tags.clone(), n.content.clone())).collect::<Vec<_>>(), [(KIND_BOOKMARKS, vec![e(&a)], String::new())]);
    assert_eq!(w.e.bookmarks(10).private, PrivateBookmarks::Listed);
}

#[test]
fn nothing_is_saved_without_most_write_relays() {
    let w = world("bm-unread");
    let (a, b) = (post(&w, "a"), post(&w, "b"));
    put(&w.e, &[&event(&w.me, KIND_BOOKMARKS, &[e(&b)], 100)]);
    let up = w.e.pool.urls()[0].clone();
    let relays = [t(&["r", &up]), t(&["r", "ws://127.0.0.1:1"]), t(&["r", "ws://127.0.0.1:2"])];
    put(&w.e, &[&event(&w.me, 10002, &relays, Timestamp::now().as_secs())]);
    for (ev, on) in [(&a, true), (&b, false)] {
        assert_eq!(set(&w, ev, on).unwrap_err().to_string(), NOT_READ);
        assert_eq!(marked(&w, ev), !on);
    }
    assert!(w.sent().iter().all(|n| n.kind != KIND_BOOKMARKS));
}

#[test]
fn a_change_goes_onto_what_another_device_saved() {
    let w = world("bm-stale");
    let (a, b, c) = (post(&w, "a"), post(&w, "b"), post(&w, "c"));
    put(&w.e, &[&event(&w.me, KIND_BOOKMARKS, &[e(&a)], 100)]);
    w.list(KIND_BOOKMARKS, &[e(&b)], "", 200);
    set(&w, &c, true).unwrap();
    assert_eq!(w.sent()[0].tags, [e(&b), e(&c)]);
}

#[test]
fn quick_taps_are_all_kept_in_order() {
    let w = world("bm-quick");
    let posts: Vec<Event> = (0..6).map(|i| post(&w, &i.to_string())).collect();
    let mut tickets: Vec<u64> = posts.iter().map(|p| w.e.begin_bookmark(p.id.to_hex(), Bookmarked::Public).unwrap()).collect();
    // on and off again before anything is saved
    tickets.push(w.e.begin_bookmark(posts[2].id.to_hex(), Bookmarked::No).unwrap());
    assert!(marked(&w, &posts[5]) && !marked(&w, &posts[2]));
    std::thread::scope(|s| {
        // whichever thread comes first
        for ticket in tickets.iter().rev() {
            let e = &w.e;
            s.spawn(move || e.finish_bookmark(*ticket).unwrap());
        }
    });
    let sent = w.sent();
    assert_eq!(sent.len(), 7);
    assert_eq!(sent[6].tags, [0, 1, 3, 4, 5].map(|i| e(&posts[i])));
    assert!(sent.windows(2).all(|w| w[1].created_at > w[0].created_at));
    assert!(w.e.bookmarks.queue.lock().unwrap().is_empty() && w.e.bookmarks.done.lock().unwrap().is_empty());
}

#[test]
fn a_refusal_takes_the_mark_back() {
    let w = world("bm-refuse");
    let (a, b) = (post(&w, "a"), post(&w, "b"));
    // by the signer
    let ticket = w.e.begin_bookmark(a.id.to_hex(), Bookmarked::Public).unwrap();
    assert!(marked(&w, &a));
    assert!(w.e.finish_edit(ticket, |_, _| Err(NosnyaError::Msg("no".into()))).is_err());
    assert!(!marked(&w, &a) && w.sent().is_empty());
    // by the relay: not sent again later either
    w.takes.store(false, Ordering::Release);
    assert_eq!(set(&w, &a, true).unwrap_err().to_string(), NOT_ACCEPTED);
    assert!(!marked(&w, &a));
    assert_eq!(w.e.pool.pending_deliveries(), 0);
    w.takes.store(true, Ordering::Release);
    set(&w, &b, true).unwrap();
    assert_eq!(w.sent().last().unwrap().tags, [e(&b)]);
}

#[test]
fn another_account_is_never_written_to() {
    let w = world("bm-switch");
    let a = post(&w, "a");
    let other = Keys::generate();
    let switch = || w.e.set_mute_session(Some(Signer::Local(other.clone())));
    let (first, second) = (w.e.begin_bookmark(a.id.to_hex(), Bookmarked::Public).unwrap(), w.e.begin_bookmark(a.id.to_hex(), Bookmarked::No).unwrap());
    // while the signer is asked
    let result = w.e.finish_edit(first, |b, signer| {
        switch();
        let Signer::Local(keys) = signer else { unreachable!() };
        Ok(b.finalize(keys)?)
    });
    assert_eq!(result.unwrap_err().to_string(), SWITCHED);
    // and before its turn
    assert_eq!(w.e.finish_bookmark(second).unwrap_err().to_string(), SWITCHED);
    assert!(!marked(&w, &a));
    assert!(w.sent().iter().all(|n| n.kind != KIND_BOOKMARKS));
    set(&w, &a, true).unwrap();
    assert!(w.sent().iter().filter(|n| n.kind == KIND_BOOKMARKS).all(|n| n.pubkey == hex_of(&other)));
    *w.e.keys.lock().unwrap() = Some(Signer::ReadOnly(w.me.public_key()));
    assert!(!w.e.can_bookmark(a.id.to_hex()) && set(&w, &a, false).is_err());
}

#[test]
fn a_list_that_would_be_too_big_is_refused_whole() {
    let w = world("bm-big");
    let a = post(&w, "a");
    let old: Vec<Vec<String>> = (0..1750).map(|i| t(&["e", &format!("{i:064x}")])).collect();
    w.list(KIND_BOOKMARKS, &old, "", 100);
    let one_more = t(&["x", &"y".repeat(3000)]);
    w.list(KIND_BOOKMARKS, &[&old[..], &[one_more]].concat(), "", 200);
    assert_eq!(set(&w, &a, true).unwrap_err().to_string(), TOO_BIG);
    assert!(!marked(&w, &a) && w.sent().is_empty());
}

#[test]
fn what_is_bookmarked_is_the_original_and_an_article_by_address() {
    let w = world("bm-target");
    let (a, who) = (post(&w, "a"), Keys::generate());
    let repost = say(&who, 6, "", &[t(&["e", &a.id.to_hex()])], 110);
    let message = say(&who, 42, "hi", &[t(&["e", &"cd".repeat(32), "", "root"])], 110);
    let article = say(&who, 30023, "text", &[t(&["d", "my:post"]), t(&["title", "Title"])], 110);
    put(&w.e, &[&repost, &message, &article]);
    for ev in [&repost, &message, &article] {
        set(&w, ev, true).unwrap();
        assert!(marked(&w, ev));
    }
    assert!(marked(&w, &a));
    let address = t(&["a", &format!("30023:{}:my:post", hex_of(&who))]);
    assert_eq!(w.sent().last().unwrap().tags, [e(&a), e(&message), address]);
    let b = w.e.bookmarks(100);
    assert_eq!(b.items.iter().map(|i| i.state).collect::<Vec<_>>(), [BookmarkState::Address, BookmarkState::Post, BookmarkState::Post]);
    assert_eq!(b.items[0].address.as_ref().unwrap().title, "Title");
    // taken off by the key of the row
    w.e.finish_bookmark(w.e.begin_remove_bookmark(b.items[0].key.clone()).unwrap()).unwrap();
    assert!(!marked(&w, &article));
    assert!(w.e.begin_bookmark("ef".repeat(32), Bookmarked::Public).is_err());
}

#[test]
fn rows_never_show_what_is_muted_or_deleted() {
    let engine = engine("bm-rows");
    let (me, who, muted) = (Keys::generate(), Keys::generate(), Keys::generate());
    *engine.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
    let (ok, gone) = (say(&who, 1, "ok", &[], 100), say(&who, 1, "gone", &[], 100));
    let (spam, word) = (say(&muted, 1, "spam", &[], 100), say(&who, 1, "a badword", &[], 100));
    let article = say(&who, 30023, "old", &[t(&["d", "x"])], 100);
    let odd = say(&who, 1063, "file", &[], 100);
    let at = format!("30023:{}:x", hex_of(&who));
    let deletions = [event(&who, 5, &[t(&["e", &gone.id.to_hex()])], 200), event(&who, 5, &[t(&["a", &at])], 200), event(&muted, 5, &[t(&["e", &ok.id.to_hex()])], 200)];
    put(&engine, &[&ok, &gone, &spam, &word, &article, &odd]);
    put(&engine, &deletions.iter().collect::<Vec<_>>());
    let list = [
        t(&["t", "nostr"]),
        t(&["a", &format!("30023:{}:unseen", hex_of(&muted))]),
        t(&["a", &at]),
        e(&odd),
        t(&["e", &"ab".repeat(32)]),
        e(&word),
        e(&spam),
        e(&gone),
        e(&ok),
    ];
    put(&engine, &[&event(&me, KIND_BOOKMARKS, &list, 100)]);
    engine.set_muted_local(hex_of(&muted), true).unwrap();
    engine.set_muted_word_local("badword".into(), true).unwrap();
    use BookmarkState::*;
    assert_eq!(states(&engine), [Post, Deleted, Hidden, Hidden, Missing, Other, Deleted, Hidden, Other]);
    let b = engine.bookmarks(100);
    assert!(b.items.iter().all(|i| (i.state == Post) == i.row.is_some() && i.address.is_none()));
    assert_eq!([b.items[5].label.as_str(), b.items[8].label.as_str()], ["kind 1063", "#nostr"]);
    assert!(b.items.iter().filter(|i| i.state != Other).all(|i| i.label.is_empty()));
    let b = engine.bookmarks(2);
    assert_eq!((b.items.len(), b.more), (2, true));
    // shown again at once, and a version written after the deletion counts
    engine.set_muted_local(hex_of(&muted), false).unwrap();
    put(&engine, &[&say(&who, 30023, "new", &[t(&["d", "x"])], 300)]);
    assert_eq!(states(&engine), [Post, Deleted, Post, Hidden, Missing, Other, Address, Missing, Other]);
}

#[test]
fn posts_not_here_are_looked_for_where_the_list_says() {
    let w = world("bm-open");
    let who = Keys::generate();
    let (near, far) = (say(&who, 1, "near", &[], 100), say(&who, 1, "far", &[], 100));
    let article = say(&who, 30023, "text", &[t(&["d", "x"])], 100);
    let (url, _) = relay(&w.rt, Arc::new(Mutex::new(vec![far.clone()])));
    w.relay.lock().unwrap().extend([near.clone(), article]);
    w.list(KIND_BOOKMARKS, &[t(&["a", &format!("30023:{}:x", hex_of(&who))]), e(&near), t(&["e", &far.id.to_hex(), &url]), t(&["e", &"ab".repeat(32)])], "", 100);
    let pool = w.e.pool.urls();
    w.e.open_bookmarks(50, false);
    assert!(w.e.bookmarks(50).loading);
    until("done", || !w.e.bookmarks(50).loading);
    use BookmarkState::*;
    until("rows", || states(&w.e) == [Missing, Post, Post, Address]);
    assert_eq!(w.e.pool.urls(), pool);
}

/// Bookmarked posts outlive others when room is made, and come back when they are gone.
#[test]
fn bookmarked_posts_are_deleted_last() {
    const LIMIT: usize = 8 << 20;
    let dir = std::env::temp_dir().join(format!("nosnya-bm-prune-{}", Keys::generate().public_key()));
    let e = Engine::open(dir.to_string_lossy().into_owned(), LIMIT).unwrap();
    let (me, them) = (Keys::generate(), Keys::generate());
    *e.keys.lock().unwrap() = Some(Signer::Local(me.clone()));
    let (kept, article) = (say(&them, 1, "kept", &[], 100), say(&them, 30023, "kept", &[t(&["d", "x"])], 100));
    let plain = say(&them, 1, "plain", &[], 100);
    put(&e, &[&kept, &article, &plain]);
    let list = [t(&["e", &kept.id.to_hex()]), t(&["a", &format!("30023:{}:x", hex_of(&them))])];
    put(&e, &[&event(&me, KIND_BOOKMARKS, &list, 100)]);
    let mut i = 0;
    while !crate::prune::is_due(&e.store) {
        for _ in 0..200 {
            i += 1;
            let ev = say(&them, 1, &format!("{i} {}", "filler ".repeat(80)), &[], 1000 + i);
            e.store.ingest_from(&format!("[\"EVENT\",\"x\",{}]", ev.as_json()), "wss://relay.example/").unwrap();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let own = HashSet::from([me.public_key().to_bytes()]);
    e.keep_bookmarks(&own);
    assert!(crate::prune::run(&e.store, &e.shown, || Some(own.clone())) > 0);
    assert!(!e.store.has_note(&plain.id.to_hex()));
    assert!(e.store.has_note(&kept.id.to_hex()) && e.store.has_note(&article.id.to_hex()));
    drop(e);
    let _ = std::fs::remove_dir_all(dir);
}

mod private;
