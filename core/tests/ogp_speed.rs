//! How long link previews take (network). cargo test --release --test ogp_speed -- --ignored --nocapture
use nosnya_core::engine::Engine;

#[test]
#[ignore]
fn ogp_speed() {
    let dir = std::env::temp_dir().join(format!("nosnya-ogps-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    let urls = [
        "https://x.com/jack/status/20", "https://github.com/kojira/nosnya", "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        "https://nostter.app/", "https://www.nhk.or.jp/", "https://zenn.dev/", "https://qiita.com/", "https://note.com/",
        "https://www.yahoo.co.jp/", "https://news.yahoo.co.jp/", "https://www.itmedia.co.jp/", "https://gigazine.net/",
    ];
    let t0 = std::time::Instant::now();
    let mut done = vec![None; urls.len()];
    while t0.elapsed().as_secs() < 30 && done.iter().any(|d| d.is_none()) {
        for (i, u) in urls.iter().enumerate() {
            if done[i].is_none() && e.link_preview(u.to_string()).is_some() {
                done[i] = Some(t0.elapsed());
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    for (u, d) in urls.iter().zip(&done) {
        println!("{:>8} {u}", d.map(|d| format!("{:.2}s", d.as_secs_f32())).unwrap_or("none".into()));
    }
    // a new engine on the same data folder (app restart): from the disk cache, at once
    drop(e);
    let e2 = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    let t1 = std::time::Instant::now();
    let hits = urls.iter().filter(|u| e2.link_preview(u.to_string()).is_some()).count();
    println!("after restart: {hits}/{} from disk in {:?}", urls.len(), t1.elapsed());
    assert!(hits >= urls.len() - 2);
}

/// A cached link preview (memory, then disk) must be instant: rows read it while being drawn.
#[test]
#[ignore]
fn cached_preview_is_instant() {
    let dir = std::env::temp_dir().join(format!("nosnya-ogpc-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    let u = "https://zenn.dev/".to_string();
    for _ in 0..200 { if e.link_preview(u.clone()).is_some() { break; } std::thread::sleep(std::time::Duration::from_millis(50)); }
    let t = std::time::Instant::now();
    for _ in 0..1000 { assert!(e.link_preview(u.clone()).is_some()); }
    println!("memory: {:?} per call", t.elapsed() / 1000);
    drop(e);
    let e2 = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    let t = std::time::Instant::now();
    assert!(e2.link_preview(u.clone()).is_some(), "disk cache read synchronously on the first call");
    println!("disk (first call after restart): {:?}", t.elapsed());
}
