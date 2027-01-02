//! Pictures chosen as custom emoji: everything that is not needed to draw them
//! (EXIF, XMP, comments, trailing bytes) is taken out without touching a pixel.

/// A moving picture is sent as it is, so it has to be small enough already.
pub const MOVING_MAX_BYTES: usize = 1024 * 1024;
pub const MOVING_MAX_SIDE: u32 = 1024;
/// longer side of a still picture
pub const STILL_MAX_SIDE: u32 = 256;

const BROKEN: &str = "この画像は読めません";
const UNKNOWN: &str = "使えるのは PNG・WebP・GIF・JPEG の画像です";
const TOO_BIG: &str = "動く画像が大きすぎます（1 MB、1024 px まで）";

#[derive(uniffi::Record, Clone, PartialEq, Debug)]
pub struct EmojiPicture {
    /// the file without metadata
    pub data: Vec<u8>,
    pub mime: String,
    pub moving: bool,
    /// a still picture that has to be drawn again before sending: too large, turned
    /// by its EXIF, or of a format that is not sent as it is
    pub redraw: bool,
}

struct Cleaned {
    data: Vec<u8>,
    mime: &'static str,
    frames: u32,
    side: u32,
    had_exif: bool,
}

/// The `n` bytes at `*at`, which moves past them.
fn take<'a>(d: &'a [u8], at: &mut usize, n: usize) -> Option<&'a [u8]> {
    let s = d.get(*at..at.checked_add(n)?)?;
    *at += n;
    Some(s)
}

fn png(d: &[u8]) -> Option<Cleaned> {
    const KEPT: [&[u8; 4]; 16] =
        [b"IHDR", b"PLTE", b"IDAT", b"IEND", b"tRNS", b"gAMA", b"cHRM", b"sRGB", b"iCCP", b"cICP", b"sBIT", b"bKGD", b"pHYs", b"acTL", b"fcTL", b"fdAT"];
    let mut at = 8;
    let mut out = d.get(..8)?.to_vec();
    let (mut frames, mut side, mut had_exif) = (1, 0, false);
    loop {
        let start = at;
        let len = u32::from_be_bytes(take(d, &mut at, 4)?.try_into().ok()?) as usize;
        let name = take(d, &mut at, 4)?;
        let body = take(d, &mut at, len)?;
        take(d, &mut at, 4)?;
        let num = |i: usize| Some(u32::from_be_bytes(body.get(i..i + 4)?.try_into().ok()?));
        match name {
            b"IHDR" => side = num(0)?.max(num(4)?),
            b"acTL" => frames = num(0)?,
            b"eXIf" => had_exif = true,
            _ => {}
        }
        if KEPT.iter().any(|k| k.as_slice() == name) {
            out.extend_from_slice(&d[start..at]);
        } else if name[0].is_ascii_uppercase() {
            // it cannot be drawn without a part we do not know
            return None;
        }
        if name == b"IEND" {
            return (side > 0).then_some(Cleaned { data: out, mime: "image/png", frames, side, had_exif });
        }
    }
}

/// Length-prefixed blocks up to and including the empty one.
fn sub_blocks<'a>(d: &'a [u8], at: &mut usize) -> Option<&'a [u8]> {
    let start = *at;
    loop {
        let n = take(d, at, 1)?[0];
        if n == 0 {
            return d.get(start..*at);
        }
        take(d, at, n as usize)?;
    }
}

fn gif(d: &[u8]) -> Option<Cleaned> {
    let table = |flags: u8| if flags & 0x80 != 0 { 3usize << ((flags & 7) + 1) } else { 0 };
    let mut at = 0;
    let head = take(d, &mut at, 13)?;
    let side = u16::from_le_bytes([head[6], head[7]]).max(u16::from_le_bytes([head[8], head[9]]));
    take(d, &mut at, table(head[10]))?;
    let mut out = d[..at].to_vec();
    let mut frames = 0;
    // belongs to the picture or text after it
    let mut control: &[u8] = &[];
    while at < d.len() {
        let start = at;
        match take(d, &mut at, 1)?[0] {
            0x3b => break,
            0x2c => {
                let flags = take(d, &mut at, 9)?[8];
                take(d, &mut at, table(flags) + 1)?;
                sub_blocks(d, &mut at)?;
                out.extend_from_slice(std::mem::take(&mut control));
                out.extend_from_slice(&d[start..at]);
                frames += 1;
            }
            0x21 => {
                let label = take(d, &mut at, 1)?[0];
                let body = sub_blocks(d, &mut at)?;
                match label {
                    0xf9 => control = &d[start..at],
                    // text drawn by no viewer
                    0x01 => control = &[],
                    0xff if body.starts_with(b"\x0bNETSCAPE2.0\x03\x01") || body.starts_with(b"\x0bANIMEXTS1.0\x03\x01") => {
                        // only how often it repeats
                        out.extend_from_slice(d.get(start..start + 18)?);
                        out.push(0);
                    }
                    _ => {}
                }
            }
            _ => return None,
        }
    }
    out.push(0x3b);
    (frames > 0 && side > 0).then_some(Cleaned { data: out, mime: "image/gif", frames, side: side.into(), had_exif: false })
}

/// The chunks of `d` that draw something, and whether EXIF was among the others.
fn webp_chunks(d: &[u8], frames: &mut u32, side: &mut u32) -> Option<(Vec<u8>, bool)> {
    let (mut at, mut out, mut had_exif) = (0, vec![], false);
    let n24 = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], 0]);
    while at < d.len() {
        let name = take(d, &mut at, 4)?;
        let len = u32::from_le_bytes(take(d, &mut at, 4)?.try_into().ok()?) as usize;
        let body = take(d, &mut at, len)?;
        if len % 2 == 1 && at < d.len() {
            at += 1;
        }
        let mut body = body.to_vec();
        match name {
            b"VP8X" if len >= 10 => {
                // no EXIF, no XMP
                body[0] &= !0x0c;
                *side = n24(&body[4..]).max(n24(&body[7..])) + 1;
            }
            b"ANMF" if len >= 16 => {
                let (inner, _) = webp_chunks(&body[16..], &mut 0, &mut 0)?;
                body.truncate(16);
                body.extend(inner);
                *frames += 1;
            }
            b"VP8 " if len >= 10 => {
                let n = |i: usize| (u32::from(body[i]) | u32::from(body[i + 1]) << 8) & 0x3fff;
                *side = (*side).max(n(6)).max(n(8));
            }
            b"VP8L" if len >= 5 => {
                let bits = u32::from_le_bytes(body[1..5].try_into().ok()?);
                *side = (*side).max((bits & 0x3fff) + 1).max((bits >> 14 & 0x3fff) + 1);
            }
            b"ALPH" | b"ANIM" | b"ICCP" => {}
            b"VP8X" | b"ANMF" | b"VP8 " | b"VP8L" => return None,
            _ => {
                had_exif |= name == b"EXIF";
                continue;
            }
        }
        out.extend_from_slice(name);
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
    }
    Some((out, had_exif))
}

fn webp(d: &[u8]) -> Option<Cleaned> {
    // what follows the container is not part of the picture
    let end = (u32::from_le_bytes(d.get(4..8)?.try_into().ok()?) as usize).checked_add(8)?;
    let (mut frames, mut side) = (0, 0);
    let (chunks, had_exif) = webp_chunks(d.get(12..end)?, &mut frames, &mut side)?;
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(chunks.len() as u32 + 4).to_le_bytes());
    out.extend_from_slice(b"WEBP");
    out.extend(chunks);
    (side > 0).then_some(Cleaned { data: out, mime: "image/webp", frames, side, had_exif })
}

pub fn clean(d: &[u8]) -> Result<EmojiPicture, String> {
    let done = match d {
        _ if d.starts_with(b"\x89PNG\r\n\x1a\n") => png(d),
        _ if d.starts_with(b"GIF87a") || d.starts_with(b"GIF89a") => gif(d),
        _ if d.starts_with(b"RIFF") && d.get(8..12) == Some(b"WEBP") => webp(d),
        // stills of phones, always drawn again
        _ if d.starts_with(b"\xff\xd8\xff") || (d.get(4..8) == Some(b"ftyp") && matches!(d.get(8..12), Some(b"heic" | b"heix" | b"mif1"))) => {
            return Ok(EmojiPicture { data: vec![], mime: String::new(), moving: false, redraw: true });
        }
        _ => return Err(UNKNOWN.into()),
    };
    let c = done.ok_or(BROKEN)?;
    let moving = c.frames > 1;
    if moving && (c.data.len() > MOVING_MAX_BYTES || c.side > MOVING_MAX_SIDE) {
        return Err(TOO_BIG.into());
    }
    Ok(EmojiPicture { redraw: !moving && (c.side > STILL_MAX_SIDE || c.had_exif), data: c.data, mime: c.mime.into(), moving })
}

/// `data` without its metadata, and what has to be done before it is sent.
#[uniffi::export]
pub fn emoji_picture(data: Vec<u8>) -> Result<EmojiPicture, crate::engine::NosnyaError> {
    clean(&data).map_err(crate::engine::NosnyaError::Msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &[u8] = b"GPS 35.0 135.0";

    fn has_secret(d: &[u8]) -> bool {
        d.windows(SECRET.len()).any(|w| w == SECRET)
    }

    fn png_chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        [&(body.len() as u32).to_be_bytes(), name.as_slice(), body, &[1, 2, 3, 4]].concat()
    }

    fn png_file(side: u32, extra: &[Vec<u8>]) -> Vec<u8> {
        let ihdr = [&side.to_be_bytes()[..], &10u32.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
        [b"\x89PNG\r\n\x1a\n".to_vec(), png_chunk(b"IHDR", &ihdr), extra.concat(), png_chunk(b"IDAT", b"pixels"), png_chunk(b"IEND", b"")].concat()
    }

    #[test]
    fn png_loses_its_metadata_only() {
        let plain = png_file(100, &[png_chunk(b"tRNS", &[0])]);
        let mut d = png_file(100, &[png_chunk(b"tEXt", SECRET), png_chunk(b"tRNS", &[0]), png_chunk(b"iTXt", SECRET), png_chunk(b"zTXt", SECRET), png_chunk(b"prVt", SECRET)]);
        d.extend_from_slice(SECRET);
        let c = clean(&d).unwrap();
        assert_eq!((c.data, c.mime.as_str(), c.moving, c.redraw), (plain, "image/png", false, false));
        // turned by its EXIF, or too large: drawn again
        let c = clean(&png_file(100, &[png_chunk(b"eXIf", SECRET)])).unwrap();
        assert!(c.redraw && !has_secret(&c.data));
        assert!(clean(&png_file(257, &[])).unwrap().redraw);
        // moving: every frame stays
        let frames = [png_chunk(b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]), png_chunk(b"fcTL", &[0; 26]), png_chunk(b"fdAT", b"more")];
        let c = clean(&png_file(600, &frames)).unwrap();
        assert!(c.moving && !c.redraw);
        assert_eq!(c.data, png_file(600, &frames));
        assert!(clean(&png_file(1025, &frames)).is_err());
        assert!(clean(&png_file(100, &[png_chunk(b"NEWc", b"")])).is_err());
        assert!(clean(&d[..60]).is_err());
    }

    #[test]
    fn gif_keeps_frames_timing_and_repeat() {
        let head = b"GIF89a\x10\x00\x08\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff".to_vec();
        let repeat = b"\x21\xff\x0bNETSCAPE2.0\x03\x01\x00\x00\x00".to_vec();
        let control = b"\x21\xf9\x04\x05\x0a\x00\x01\x00".to_vec();
        let image = b"\x2c\x00\x00\x00\x00\x10\x00\x08\x00\x00\x02\x02\x4c\x01\x00".to_vec();
        let block = |label: u8, first: &[u8]| [&[0x21, label], first, &[SECRET.len() as u8], SECRET, &[0]].concat();
        let (comment, xmp) = (block(0xfe, &[]), block(0xff, b"\x0bXMP DataXMP"));
        let plain = [&head[..], &repeat, &control, &image, &control, &image, b"\x3b"].concat();
        let d = [&head[..], &comment, &repeat, &xmp, &control, &comment, &image, &control, &image, &comment, b"\x3b", SECRET].concat();
        let c = clean(&d).unwrap();
        assert_eq!((c.data, c.moving, c.redraw), (plain.clone(), true, false));
        // without its last byte
        assert_eq!(clean(&plain[..plain.len() - 1]).unwrap().data, plain);
        assert!(clean(&plain[..plain.len() - 4]).is_err());
        let big = [&head[..], &repeat, &[&control[..], &image].concat().repeat(50_000), b"\x3b"].concat();
        assert!(clean(&big).is_err());
    }

    fn riff(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        [name.as_slice(), &(body.len() as u32).to_le_bytes(), body, if body.len() % 2 == 1 { &[0] } else { &[] }].concat()
    }

    fn webp_file(chunks: &[Vec<u8>]) -> Vec<u8> {
        let all = chunks.concat();
        [b"RIFF".as_slice(), &(all.len() as u32 + 4).to_le_bytes(), b"WEBP", &all].concat()
    }

    #[test]
    fn webp_loses_exif_and_xmp_also_inside_frames() {
        let lossless = riff(b"VP8L", &[0x2f, 99, 0, 0, 0, 7, 7]);
        let x = |flags: u8| riff(b"VP8X", &[flags, 0, 0, 0, 99, 0, 0, 99, 0, 0]);
        let frame = |extra: &[u8]| riff(b"ANMF", &[&[0u8; 16][..], &lossless, extra].concat());
        let (exif, xmp) = (riff(b"EXIF", SECRET), riff(b"XMP ", SECRET));
        let d = webp_file(&[x(0x1e), riff(b"ANIM", &[0; 6]), frame(&riff(b"junk", SECRET)), frame(&[]), exif.clone(), xmp.clone()]);
        let c = clean(&d).unwrap();
        assert!(c.moving && !c.redraw);
        assert_eq!(c.data, webp_file(&[x(0x12), riff(b"ANIM", &[0; 6]), frame(&[]), frame(&[])]));
        // a still one
        let c = clean(&webp_file(&[x(0x14), lossless.clone(), xmp])).unwrap();
        assert_eq!((c.data, c.redraw), (webp_file(&[x(0x10), lossless.clone()]), false));
        assert!(clean(&webp_file(&[x(0x18), lossless.clone(), exif])).unwrap().redraw);
        // what our own encoder makes passes unchanged
        let made = crate::webp::encode_rgba(&[200; 40 * 20 * 4], 40, 20, 90.0, &[9; 33]).unwrap();
        let c = clean(&made).unwrap();
        assert_eq!((c.data, c.moving, c.redraw), (made, false, false));
        assert!(clean(&d[..d.len() - 30]).is_err());
    }

    #[test]
    fn other_files() {
        assert!(clean(b"\xff\xd8\xff\xe1 a photo").unwrap().redraw);
        assert!(clean(b"\0\0\0\x18ftypheic").unwrap().redraw);
        // moving ones would stop, and a drawing may hold scripts
        for d in [&b"\0\0\0\x18ftypavis"[..], b"\0\0\0\x18ftyphevc", b"<svg/>", b""] {
            assert!(clean(d).is_err());
        }
    }
}
