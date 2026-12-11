//! Upload to a real Blossom server with a throwaway key. Leaves a ~70 byte
//! blob behind (share.yabu.me refuses deletes from these keys); run rarely.
//! cargo test --test blossom -- --ignored --nocapture
use nosnya_core::engine::Engine;
use nostr::prelude::*;

#[test]
#[ignore]
fn upload_to_share_yabu_me() {
    let dir = std::env::temp_dir().join(format!("nosnya-bl-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    let nsec = e.generate_key().unwrap();
    // a 1x1 PNG with a pixel colour unique to this run, so the blob is new and ours
    let png = {
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u32;
        let raw = [0u8, (seed & 0xff) as u8, ((seed >> 8) & 0xff) as u8, ((seed >> 16) & 0xff) as u8];
        let mut z = flate2_like(&raw);
        let chunk = |t: &[u8], d: &[u8]| {
            let mut c = (d.len() as u32).to_be_bytes().to_vec();
            c.extend_from_slice(t);
            c.extend_from_slice(d);
            c.extend_from_slice(&crc32([t, d].concat().as_slice()).to_be_bytes());
            c
        };
        let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
        p.extend(chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 2, 0, 0, 0]));
        p.extend(chunk(b"IDAT", &z.split_off(0)));
        p.extend(chunk(b"IEND", &[]));
        p
    };
    let blob = e.upload_media(png.clone(), "image/png".into(), "https://share.yabu.me".into()).unwrap();
    println!("uploaded {} size {} sha {}", blob.url, blob.size, blob.sha256);
    assert!(blob.url.starts_with("https://"));
    let got = ureq::get(&blob.url).call().unwrap().body_mut().read_to_vec().unwrap();
    assert!(!got.is_empty());
    // clean up (BUD-02 delete)
    let keys = Keys::parse(&nsec).unwrap();
    let orig = nosnya_core::blossom::sha256_hex(&png);
    let auth = EventBuilder::new(Kind::Custom(24242), "delete")
        .tags([Tag::parse(["t", "delete"]).unwrap(), Tag::parse(["x", blob.sha256.as_str()]).unwrap(), Tag::parse(["x", orig.as_str()]).unwrap(), Tag::parse(["expiration", (Timestamp::now().as_secs() + 300).to_string().as_str()]).unwrap()])
        .finalize(&keys)
        .unwrap();
    use base64::Engine as _;
    let tok = base64::engine::general_purpose::STANDARD.encode(auth.as_json());
    for h in [&blob.sha256, &orig] {
        let r = ureq::delete(&format!("https://share.yabu.me/{h}")).header("Authorization", &format!("Nostr {tok}")).config().http_status_as_error(false).build().call();
        println!("delete {}: {:?}", &h[..8], r.map(|mut r| (r.status(), r.headers().get("x-reason").cloned(), r.body_mut().read_to_string().unwrap_or_default())));
    }
}

/// zlib stream with one stored (uncompressed) block.
fn flate2_like(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01, 0x01];
    out.extend_from_slice(&(data.len() as u16).to_le_bytes());
    out.extend_from_slice(&(!(data.len() as u16)).to_le_bytes());
    out.extend_from_slice(data);
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    out.extend_from_slice(&((b << 16) | a).to_be_bytes());
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xffff_ffffu32;
    for &x in data {
        c ^= x as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

/// Uploads a file given by NOSNYA_UPLOAD (+ NOSNYA_UPLOAD_MIME) to share.yabu.me with a throwaway key.
#[test]
#[ignore]
fn upload_file_env() {
    let (Ok(path), Ok(mime)) = (std::env::var("NOSNYA_UPLOAD"), std::env::var("NOSNYA_UPLOAD_MIME")) else { return };
    let dir = std::env::temp_dir().join(format!("nosnya-bl2-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    e.generate_key().unwrap();
    let data = std::fs::read(path).unwrap();
    let t0 = std::time::Instant::now();
    let server = std::env::var("NOSNYA_SERVER").unwrap_or_else(|_| "https://share.yabu.me".into());
    match e.upload_media(data, mime, server) {
        Ok(b) => println!("OK {} {} bytes type {} in {:?}", b.url, b.size, b.mime, t0.elapsed()),
        Err(err) => println!("ERR {err:?} after {:?}", t0.elapsed()),
    }
}

/// Real X post through the link preview (network). cargo test --test blossom x_preview -- --ignored --nocapture
#[test]
#[ignore]
fn x_preview_real() {
    let dir = std::env::temp_dir().join(format!("nosnya-xp-{}", std::process::id()));
    let e = Engine::new(dir.to_string_lossy().into_owned()).unwrap();
    let u = "https://x.com/fujiyoucat/status/2131233043797160085".to_string();
    let mut p = None;
    for _ in 0..40 {
        p = e.link_preview(u.clone());
        if p.is_some() { break; }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let p = p.expect("preview");
    println!("{p:?}");
    let post = p.post.expect("post card");
    assert_eq!(post.handle, "fujiyoucat");
    assert!(post.text.contains("厳しさの中にある"));
}
