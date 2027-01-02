//! Drawings (spec: docs/spec/drawing.html, format section).
//!
//! The posted form is a stroke-specific binary ("ND" format, version 1),
//! compressed with brotli and written as Z85 text with the prefix `nd:`.
//! The design was chosen by measuring 214 real hand drawings (NostrDraw
//! events, 920k points) and 32 real pixel drawings: at a fidelity of 0.25
//! units on an 800-unit canvas (under 0.5 px on screen) it is 3.5x smaller
//! than NostrDraw's compressed SVG at the median.
//!
//! ## Layout (all integers are LEB128 varints; signed ones zigzag)
//! ```text
//! "ND" u8 version(=1)
//! section*            each: u8 tag, varint length, payload — unknown tags are skipped,
//!              so later versions can add sections without breaking readers
//! ```
//! Sections (in this order):
//! - `0x01` canvas: width, height, background (u8 flag + rgb), quantum (q in 1/100 units)
//! - `0x02` styles: count, then rgb(3) + width*2 + alpha(u8) per style
//! - `0x03` layers: count, then per layer: flags(u8: 1 visible, 2 pixel), alpha(u8),
//!   name (len + utf-8, ≤ 64), author (4 bytes, first 8 hex of the pubkey)
//! - `0x04` stroke table: per vector layer in order: stroke count; then all style
//!   indices, then all point counts (two columns compress better than pairs)
//! - `0x05` stroke X stream, `0x06` stroke Y stream: per stroke, first point as a
//!   delta from the previous stroke's last point, second as a delta, then
//!   the error against linear prediction (p + (p − prev)); quantized to q
//! - `0x07` pixel layers: per pixel layer: grid size, palette (count + rgb), then the
//!   paint log: count, per entry zigzag(cell − previous cell) << 1 | colour
//!   changed, plus the palette index when it changed. Replaying the log gives
//!   both the final grid and the paint order (for the animation).
//! - `0x08` optional gesture flags, one byte per vector path in table order.
//!
//! Strokes are first snapped to the q grid, then simplified (Ramer–Douglas–
//! Peucker) on the snapped points with tolerance `eps`, so the error budget is
//! not spent twice. Defaults: q = 0.3, eps = 0.05 → max error ≤ 0.25.

pub mod text;

use std::fmt::Write as _;
use std::io::{Read, Write};

/// hard limit for the event content (text)
pub const MAX_CONTENT: usize = 100 * 1024;
pub const PREFIX: &str = "nd:";
pub const MAX_LAYERS: usize = 8;
/// most strokes read from one drawing (all layers together)
const MAX_STROKES: usize = 200_000;
const VERSION: u8 = 1;

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct Stroke {
    /// Optional ND section 08: bit 0 continues a gesture, bit 1 is a bucket scanline.
    pub paint: u8,
    /// "#rrggbb"
    pub color: String,
    pub width: f32,
    /// 0..1
    pub opacity: f32,
    pub points: Vec<Point>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct PixelGrid {
    pub size: u32,
    /// "#rrggbb", index 1.. (0 = transparent)
    pub palette: Vec<String>,
    /// size*size palette indices
    pub cells: Vec<u8>,
    /// cell indices in the order they were last painted (animation)
    pub order: Vec<u32>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct Layer {
    pub name: String,
    pub visible: bool,
    /// 0..1
    pub opacity: f32,
    /// first 8 hex chars of the author's pubkey (collab layers)
    pub author: String,
    pub strokes: Vec<Stroke>,
    pub pixels: Option<PixelGrid>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct Drawing {
    pub width: u32,
    pub height: u32,
    /// "#rrggbb" or "" for transparent
    pub background: String,
    pub layers: Vec<Layer>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct Encoded {
    /// event content: "nd:" + Z85(brotli(binary))
    pub content: String,
    /// size of the uncompressed binary
    pub raw_bytes: u32,
    /// how much squeezing was needed (0 = none)
    pub squeeze_level: u32,
}

/// quantization and simplification, raised step by step only when a drawing
/// does not fit MAX_CONTENT
#[derive(Clone, Copy)]
struct Opts {
    /// quantum in drawing units
    q: f32,
    /// simplification tolerance in drawing units (after snapping)
    eps: f32,
    drop_tiny: bool,
}

const LEVELS: [Opts; 5] = [
    Opts { q: 0.3, eps: 0.05, drop_tiny: false },
    Opts { q: 0.5, eps: 0.25, drop_tiny: false },
    Opts { q: 1.0, eps: 0.5, drop_tiny: true },
    Opts { q: 1.0, eps: 1.0, drop_tiny: true },
    Opts { q: 2.0, eps: 1.5, drop_tiny: true },
];

// ---------- simplification ----------

fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    if l2 < 1e-12 {
        return ((p.0 - a.0).powi(2) + (p.1 - a.1).powi(2)).sqrt();
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0);
    ((p.0 - (a.0 + t * dx)).powi(2) + (p.1 - (a.1 + t * dy)).powi(2)).sqrt()
}

/// Ramer–Douglas–Peucker on integer grid points; tolerance in grid units.
fn rdp(pts: &[(i32, i32)], eps: f32) -> Vec<(i32, i32)> {
    simplify(pts, |p| (p.0 as f32, p.1 as f32), eps)
}

fn simplify<T: Copy>(pts: &[T], f: impl Fn(&T) -> (f32, f32), eps: f32) -> Vec<T> {
    if pts.len() < 3 || eps <= 0.0 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let mut best = (0.0f32, 0usize);
        for i in a + 1..b {
            let d = seg_dist(f(&pts[i]), f(&pts[a]), f(&pts[b]));
            if d > best.0 {
                best = (d, i);
            }
        }
        if best.0 > eps {
            keep[best.1] = true;
            stack.push((a, best.1));
            stack.push((best.1, b));
        }
    }
    pts.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

/// snap to the q grid, drop repeats, simplify
fn prepare(points: &[Point], o: Opts) -> Vec<(i32, i32)> {
    let mut v: Vec<(i32, i32)> = Vec::with_capacity(points.len());
    for p in points {
        if !p.x.is_finite() || !p.y.is_finite() {
            continue;
        }
        let g = ((p.x / o.q).round() as i32, (p.y / o.q).round() as i32);
        if v.last() != Some(&g) {
            v.push(g);
        }
    }
    let v = rdp(&v, o.eps / o.q);
    if o.drop_tiny && v.len() <= 2 {
        let len = v.windows(2).map(|w| (((w[1].0 - w[0].0).pow(2) + (w[1].1 - w[0].1).pow(2)) as f32).sqrt()).sum::<f32>() * o.q;
        if len < 1.0 && points.len() > 1 {
            return vec![];
        }
    }
    v
}

// ---------- varints ----------

fn zz(v: i32) -> u32 {
    ((v << 1) ^ (v >> 31)) as u32
}
fn unzz(v: u32) -> i32 {
    ((v >> 1) as i32) ^ -((v & 1) as i32)
}
fn put(mut v: u32, out: &mut Vec<u8>) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

struct Rd<'a> {
    b: &'a [u8],
    i: usize,
}
impl<'a> Rd<'a> {
    fn new(b: &'a [u8]) -> Self {
        Rd { b, i: 0 }
    }
    fn done(&self) -> bool {
        self.i >= self.b.len()
    }
    fn u8(&mut self) -> Option<u8> {
        let v = *self.b.get(self.i)?;
        self.i += 1;
        Some(v)
    }
    fn var(&mut self) -> Option<u32> {
        let mut v = 0u32;
        let mut shift = 0u32;
        loop {
            let b = self.u8()?;
            if shift == 28 && b > 0x0f {
                return None;
            }
            v |= ((b & 0x7f) as u32) << shift;
            if b & 0x80 == 0 {
                return Some(v);
            }
            shift += 7;
            if shift > 28 {
                return None;
            }
        }
    }
    fn svar(&mut self) -> Option<i32> {
        self.var().map(unzz)
    }
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.i..self.i.checked_add(n)?)?;
        self.i += n;
        Some(s)
    }
}

fn rgb(c: &str) -> [u8; 3] {
    let h = expand_color(c.trim().to_lowercase());
    let v = u32::from_str_radix(h.trim_start_matches('#'), 16).unwrap_or(0);
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}
fn hex3([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}
fn expand_color(c: String) -> String {
    let b = c.as_bytes();
    if b.len() == 4 && b[0] == b'#' {
        format!("#{0}{0}{1}{1}{2}{2}", b[1] as char, b[2] as char, b[3] as char)
    } else {
        c
    }
}

fn section(tag: u8, payload: &[u8], out: &mut Vec<u8>) {
    out.push(tag);
    put(payload.len() as u32, out);
    out.extend_from_slice(payload);
}

// ---------- encode ----------

fn style_key(s: &Stroke) -> ([u8; 3], u32, u8) {
    (rgb(&s.color), (s.width * 2.0).round().clamp(1.0, 400.0) as u32, (s.opacity.clamp(0.0, 1.0) * 255.0).round() as u8)
}

/// for each stroke: does its gesture have a bucket row (a bucket fill, or a text)
fn with_rows(strokes: &[Stroke]) -> Vec<bool> {
    let mut out = vec![false; strokes.len()];
    let mut start = 0;
    for i in 1..=strokes.len() {
        if i == strokes.len() || strokes[i].paint & 1 == 0 {
            let rows = strokes[start..i].iter().any(|s| s.paint & 2 != 0);
            out[start..i].fill(rows);
            start = i;
        }
    }
    out
}

fn encode_bin(d: &Drawing, mut o: Opts) -> Vec<u8> {
    // A bucket uses one-unit rows at half-unit pixel centres. Coarser grids
    // would introduce holes. Keep the fallback geometry readable by ND v1.
    if d.layers.iter().flat_map(|l| &l.strokes).any(|s| s.paint & 2 != 0) {
        o.q = if o.q < 0.5 { 0.25 } else { 0.5 };
    }
    let mut out = b"ND".to_vec();
    out.push(VERSION);
    let layers: Vec<&Layer> = d.layers.iter().filter(|l| l.visible).take(MAX_LAYERS).collect();

    // canvas
    let mut b = vec![];
    put(d.width, &mut b);
    put(d.height, &mut b);
    if d.background.is_empty() {
        b.push(0);
    } else {
        b.push(1);
        b.extend_from_slice(&rgb(&d.background));
    }
    put((o.q * 100.0).round() as u32, &mut b);
    section(0x01, &b, &mut out);

    // styles
    let mut styles: Vec<([u8; 3], u32, u8)> = vec![];
    for l in &layers {
        for s in &l.strokes {
            let k = style_key(s);
            if !styles.contains(&k) {
                styles.push(k);
            }
        }
    }
    let mut b = vec![];
    put(styles.len() as u32, &mut b);
    for (c, w, a) in &styles {
        b.extend_from_slice(c);
        put(*w, &mut b);
        b.push(*a);
    }
    section(0x02, &b, &mut out);

    // layers
    let mut b = vec![];
    put(layers.len() as u32, &mut b);
    for l in &layers {
        b.push(1 | if l.pixels.is_some() { 2 } else { 0 });
        b.push((l.opacity.clamp(0.0, 1.0) * 255.0).round() as u8);
        let mut name = l.name.as_str();
        while name.len() > 64 {
            let mut cut = 64;
            while !name.is_char_boundary(cut) {
                cut -= 1;
            }
            name = &name[..cut];
        }
        put(name.len() as u32, &mut b);
        b.extend_from_slice(name.as_bytes());
        let a = hex::decode(l.author.get(..8).unwrap_or("")).unwrap_or_default();
        for i in 0..4 {
            b.push(a.get(i).copied().unwrap_or(0));
        }
    }
    section(0x03, &b, &mut out);

    // strokes: table + x/y streams
    let mut table = vec![];
    let mut paint = vec![];
    let mut xs = vec![];
    let mut ys = vec![];
    let mut prev = (0i32, 0i32);
    for l in layers.iter().filter(|l| l.pixels.is_none()) {
        let rows = with_rows(&l.strokes);
        let strokes: Vec<(usize, Vec<(i32, i32)>)> = l
            .strokes
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let mut opts = o;
                // Never drop a gesture's first path and attach its continuation to another gesture.
                if s.paint & 2 != 0 || l.strokes.get(i + 1).is_some_and(|next| next.paint & 1 != 0) {
                    opts.drop_tiny = false;
                }
                // letters are small: coarser lines would change their shape
                if rows[i] { opts.eps = opts.eps.min(0.25); }
                let points = prepare(&s.points, opts);
                if points.is_empty() { return None; }
                paint.push(s.paint);
                Some((styles.iter().position(|k| *k == style_key(s)).unwrap_or(0), points))
            })
            .collect();
        put(strokes.len() as u32, &mut table);
        for (si, _) in &strokes {
            put(*si as u32, &mut table);
        }
        for (_, pts) in &strokes {
            put(pts.len() as u32, &mut table);
        }
        for (_, pts) in &strokes {
            for (i, &(x, y)) in pts.iter().enumerate() {
                let (px, py) = match i {
                    0 => prev,
                    1 => pts[0],
                    _ => {
                        let (a, c) = (pts[i - 1], pts[i - 2]);
                        (2 * a.0 - c.0, 2 * a.1 - c.1)
                    }
                };
                put(zz(x - px), &mut xs);
                put(zz(y - py), &mut ys);
            }
            prev = *pts.last().unwrap_or(&prev);
        }
    }
    section(0x04, &table, &mut out);
    section(0x05, &xs, &mut out);
    section(0x06, &ys, &mut out);

    // pixel layers: paint log
    let mut b = vec![];
    for l in layers.iter().filter(|l| l.pixels.is_some()) {
        let g = l.pixels.as_ref().unwrap();
        let n = g.size.clamp(1, 128);
        put(n, &mut b);
        let pal: Vec<&String> = g.palette.iter().take(255).collect();
        put(pal.len() as u32, &mut b);
        for c in &pal {
            b.extend_from_slice(&rgb(c));
        }
        let total = (n * n) as usize;
        // the log: cells in paint order (last paint of each cell), then any filled
        // cell missing from the order (raster order)
        let mut seen = vec![false; total];
        let mut log: Vec<u32> = vec![];
        for &c in g.order.iter().rev() {
            let c = c as usize;
            if c < total && !seen[c] && g.cells.get(c).copied().unwrap_or(0) != 0 {
                seen[c] = true;
                log.push(c as u32);
            }
        }
        log.reverse();
        for (i, &v) in g.cells.iter().take(total).enumerate() {
            if v != 0 && !seen[i] {
                log.push(i as u32);
            }
        }
        put(log.len() as u32, &mut b);
        let mut pc = 0i32;
        let mut pcol = u8::MAX;
        for &c in &log {
            let col = g.cells[c as usize];
            let changed = col != pcol;
            put(zz(c as i32 - pc) << 1 | changed as u32, &mut b);
            if changed {
                b.push(col);
                pcol = col;
            }
            pc = c as i32;
        }
    }
    section(0x07, &b, &mut out);
    if paint.iter().any(|&v| v != 0) {
        section(0x08, &paint, &mut out);
    }
    out
}

// ---------- decode ----------

fn decode_bin(b: &[u8]) -> Option<Drawing> {
    let mut r = Rd::new(b);
    if r.bytes(2)? != b"ND" {
        return None;
    }
    let version = r.u8()?;
    if version == 0 || version > VERSION {
        // a newer major format: refuse rather than draw it wrong
        return None;
    }
    let mut d = Drawing { width: 800, height: 800, background: String::new(), layers: vec![] };
    let mut q = 0.3f32;
    let mut styles: Vec<(String, f32, f32)> = vec![];
    let mut flags: Vec<u8> = vec![];
    let mut table: &[u8] = &[];
    let mut xs: &[u8] = &[];
    let mut ys: &[u8] = &[];
    let mut pixels: &[u8] = &[];
    let mut paint = None;
    while !r.done() {
        let tag = r.u8()?;
        let len = r.var()? as usize;
        let body = r.bytes(len)?;
        let mut s = Rd::new(body);
        match tag {
            0x01 => {
                d.width = s.var()?.clamp(1, 8192);
                d.height = s.var()?.clamp(1, 8192);
                if s.u8()? == 1 {
                    let c = s.bytes(3)?;
                    d.background = hex3([c[0], c[1], c[2]]);
                }
                q = (s.var()? as f32 / 100.0).clamp(0.01, 16.0);
            }
            0x02 => {
                let n = s.var()? as usize;
                if styles.len().saturating_add(n) > 65_536 {
                    return None;
                }
                for _ in 0..n {
                    let c = s.bytes(3)?;
                    let w = s.var()? as f32 / 2.0;
                    let a = s.u8()? as f32 / 255.0;
                    styles.push((hex3([c[0], c[1], c[2]]), w, a));
                }
            }
            0x03 => {
                let n = s.var()? as usize;
                if d.layers.len().saturating_add(n) > 64 {
                    return None;
                }
                for _ in 0..n {
                    let f = s.u8()?;
                    let opacity = s.u8()? as f32 / 255.0;
                    let nl = s.var()? as usize;
                    let name = String::from_utf8_lossy(s.bytes(nl.min(256))?).to_string();
                    let a = s.bytes(4)?;
                    let author = if a.iter().all(|x| *x == 0) { String::new() } else { hex::encode(a) };
                    flags.push(f);
                    d.layers.push(Layer { name, visible: f & 1 != 0, opacity, author, strokes: vec![], pixels: None });
                }
            }
            0x04 => table = body,
            0x05 => xs = body,
            0x06 => ys = body,
            0x07 => pixels = body,
            0x08 => paint = Some(body.iter()),
            _ => {} // unknown section: skip (forward compatible)
        }
    }

    // strokes
    let (mut t, mut rx, mut ry) = (Rd::new(table), Rd::new(xs), Rd::new(ys));
    let mut prev = (0i32, 0i32);
    let mut budget: usize = 2_000_000; // total points guard
    let mut strokes_left = MAX_STROKES;
    for (li, f) in flags.iter().enumerate() {
        if f & 2 != 0 {
            continue;
        }
        let n = t.var()? as usize;
        strokes_left = strokes_left.checked_sub(n)?;
        let mut sis = Vec::with_capacity(n.min(65_536));
        for _ in 0..n {
            sis.push(t.var()? as usize);
        }
        let mut nps = Vec::with_capacity(n.min(65_536));
        for _ in 0..n {
            nps.push(t.var()? as usize);
        }
        for (si, np) in sis.into_iter().zip(nps) {
            budget = budget.checked_sub(np)?;
            let (color, width, opacity) = styles.get(si).cloned().unwrap_or_else(|| ("#000000".into(), 2.0, 1.0));
            let mut pts: Vec<(i32, i32)> = Vec::with_capacity(np);
            for i in 0..np {
                let (ex, ey) = (rx.svar()?, ry.svar()?);
                let (px, py) = match i {
                    0 => prev,
                    1 => pts[0],
                    _ => {
                        let (a, c) = (pts[i - 1], pts[i - 2]);
                        (2 * a.0 - c.0, 2 * a.1 - c.1)
                    }
                };
                pts.push((px.checked_add(ex)?, py.checked_add(ey)?));
            }
            if let Some(&l) = pts.last() {
                prev = l;
            }
            let mut flags = match &mut paint {
                Some(stream) => *stream.next()? & 3,
                None => 0,
            };
            if d.layers[li].strokes.is_empty() { flags &= !1; }
            d.layers[li].strokes.push(Stroke {
                paint: flags,
                color,
                width,
                opacity,
                points: pts.iter().map(|&(x, y)| Point { x: x as f32 * q, y: y as f32 * q }).collect(),
            });
        }
    }

    // pixels
    let mut p = Rd::new(pixels);
    for (li, f) in flags.iter().enumerate() {
        if f & 2 == 0 {
            continue;
        }
        let n = p.var()?;
        if !(1..=128).contains(&n) {
            return None;
        }
        let np = p.var()? as usize;
        if np > 255 {
            return None;
        }
        let mut palette = vec![];
        for _ in 0..np {
            let c = p.bytes(3)?;
            palette.push(hex3([c[0], c[1], c[2]]));
        }
        let total = (n * n) as usize;
        let count = p.var()? as usize;
        if count > total {
            return None;
        }
        let mut cells = vec![0u8; total];
        let mut order = Vec::with_capacity(count);
        let (mut pc, mut col) = (0i32, 0u8);
        for _ in 0..count {
            let v = p.var()?;
            pc = pc.checked_add(unzz(v >> 1))?;
            if v & 1 == 1 {
                col = p.u8()?;
            }
            let c = usize::try_from(pc).ok().filter(|c| *c < total)?;
            cells[c] = col;
            order.push(c as u32);
        }
        d.layers[li].pixels = Some(PixelGrid { size: n, palette, cells, order });
    }
    Some(d)
}

// ---------- text ----------

fn brotli_pack(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut w = brotli::CompressorWriter::new(&mut out, 4096, 11, 22);
        let _ = w.write_all(b);
    }
    out
}

fn brotli_unpack(b: &[u8]) -> Option<Vec<u8>> {
    // large window drawings are not accepted (the encoder never makes them)
    if b.first().is_some_and(|h| h & 0x7f == 0x11) {
        return None;
    }
    let mut out = Vec::new();
    brotli::Decompressor::new(b, 4096).take(16 * 1024 * 1024).read_to_end(&mut out).ok()?;
    Some(out)
}

const Z85: &[u8; 85] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ.-:+=^!/*?&<>()[]{}@%$#";

/// Z85 with the length padded to 4 by a final byte telling how many pad bytes there are
fn z85_encode(data: &[u8]) -> String {
    let pad = (4 - (data.len() + 1) % 4) % 4;
    let mut buf = data.to_vec();
    buf.extend(std::iter::repeat_n(0u8, pad));
    buf.push(pad as u8);
    let mut s = String::with_capacity(buf.len() / 4 * 5);
    for c in buf.chunks(4) {
        let mut v = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        let mut five = [0u8; 5];
        for i in (0..5).rev() {
            five[i] = Z85[(v % 85) as usize];
            v /= 85;
        }
        s.push_str(std::str::from_utf8(&five).unwrap_or(""));
    }
    s
}

fn z85_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if b.is_empty() || !b.len().is_multiple_of(5) {
        return None;
    }
    let mut map = [255u8; 128];
    for (i, c) in Z85.iter().enumerate() {
        map[*c as usize] = i as u8;
    }
    let mut out = Vec::with_capacity(b.len() / 5 * 4);
    for c in b.chunks(5) {
        let mut v: u64 = 0;
        for &ch in c {
            let d = *map.get(ch as usize)?;
            if d == 255 {
                return None;
            }
            v = v * 85 + d as u64;
        }
        if v > u32::MAX as u64 {
            return None;
        }
        out.extend_from_slice(&(v as u32).to_be_bytes());
    }
    let pad = *out.last()? as usize;
    if pad > 3 || out.len() < pad + 1 {
        return None;
    }
    out.truncate(out.len() - 1 - pad);
    Some(out)
}

// ---------- public ----------

/// Encode for an event: smallest form that fits MAX_CONTENT.
pub fn encode(d: &Drawing) -> Result<Encoded, String> {
    let mut last = 0;
    for (i, o) in LEVELS.iter().enumerate() {
        let bin = encode_bin(d, *o);
        let content = format!("{PREFIX}{}", z85_encode(&brotli_pack(&bin)));
        last = content.len();
        if content.len() <= MAX_CONTENT {
            return Ok(Encoded { content, raw_bytes: bin.len() as u32, squeeze_level: i as u32 });
        }
    }
    Err(format!("絵のデータが大きすぎます（{} KB。上限 {} KB）", last / 1024, MAX_CONTENT / 1024))
}

/// Share of the budget used (0..1+), at the finest level, for the hint while drawing.
pub fn budget_used(d: &Drawing) -> f32 {
    let bin = encode_bin(d, LEVELS[0]);
    // Z85 is 5/4 of the brotli output
    (PREFIX.len() + brotli_pack(&bin).len() * 5 / 4 + 5) as f32 / MAX_CONTENT as f32
}

/// event content -> drawing
pub fn decode_content(content: &str) -> Option<Drawing> {
    let c = content.trim();
    if let Some(t) = c.strip_prefix(PREFIX) {
        return decode_bin(&brotli_unpack(&z85_decode(t)?)?);
    }
    if c.starts_with('<') {
        return parse_svg(c);
    }
    None
}

// ---------- SVG (display, export, drafts) ----------

fn num(v: f32, out: &mut String) {
    let r = (v * 10.0).round() / 10.0;
    let r = if r == 0.0 { 0.0 } else { r };
    if r.fract() == 0.0 {
        let _ = write!(out, "{}", r as i64);
    } else {
        let _ = write!(out, "{r:.1}");
    }
}

fn color_short(c: &str) -> String {
    let c = expand_color(c.trim().to_lowercase());
    let b = c.as_bytes();
    if b.len() == 7 && b[1] == b[2] && b[3] == b[4] && b[5] == b[6] {
        format!("#{}{}{}", b[1] as char, b[3] as char, b[5] as char)
    } else {
        c
    }
}

fn unit(v: f32) -> String {
    let mut s = format!("{:.3}", v.clamp(0.0, 1.0));
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    s
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

/// Plain SVG, every point kept, strokes in drawing order; pixel layers with the
/// paint order in `data-o`. Used for drafts (lossless) and export.
pub fn write_svg(d: &Drawing) -> String {
    let mut s = String::with_capacity(4096);
    let _ = write!(s, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {} {}">"#, d.width, d.height);
    if !d.background.is_empty() {
        let _ = write!(s, r#"<rect width="100%" height="100%" fill="{}"/>"#, color_short(&d.background));
    }
    for (li, l) in d.layers.iter().enumerate() {
        let _ = write!(s, r#"<g data-l="{li}" data-n="{}""#, xml_escape(&l.name));
        if !l.visible {
            s.push_str(r#" data-hidden="1" display="none""#);
        }
        if !l.author.is_empty() {
            let _ = write!(s, r#" data-p="{}""#, xml_escape(&l.author));
        }
        if l.opacity < 0.9995 {
            let _ = write!(s, r#" opacity="{}""#, unit(l.opacity));
        }
        if let Some(g) = &l.pixels {
            let n = g.size.max(1);
            let side = d.width.min(d.height) as f32;
            let scale = side / n as f32;
            let (ox, oy) = ((d.width as f32 - side) / 2.0, (d.height as f32 - side) / 2.0);
            let _ = write!(s, r#" data-k="x" data-g="{n}" shape-rendering="crispEdges""#);
            if !g.order.is_empty() {
                let o: Vec<String> = g.order.iter().map(|v| v.to_string()).collect();
                let _ = write!(s, r#" data-o="{}""#, o.join(","));
            }
            let mut t = String::new();
            num(ox, &mut t);
            t.push(' ');
            num(oy, &mut t);
            let mut sc = String::new();
            let _ = write!(sc, "{scale}");
            let _ = write!(s, r#" transform="translate({t}) scale({sc})">"#);
            for (ci, color) in g.palette.iter().enumerate() {
                let idx = (ci + 1) as u8;
                let mut dd = String::new();
                for y in 0..n {
                    let mut x = 0;
                    while x < n {
                        if g.cells.get((y * n + x) as usize) != Some(&idx) {
                            x += 1;
                            continue;
                        }
                        let mut run = 1;
                        while x + run < n && g.cells.get((y * n + x + run) as usize) == Some(&idx) {
                            run += 1;
                        }
                        let _ = write!(dd, "M{x} {y}h{run}v1h-{run}z");
                        x += run;
                    }
                }
                // keep palette entries (even unused) so indices survive a round trip
                let _ = write!(s, r#"<path fill="{}" d="{dd}"/>"#, color_short(color));
            }
            s.push_str("</g>");
            continue;
        }
        s.push_str(r#" data-k="v" fill="none" stroke-linecap="round" stroke-linejoin="round">"#);
        for st in &l.strokes {
            let _ = write!(s, r#"<path stroke="{}" stroke-width=""#, color_short(&st.color));
            num(st.width, &mut s);
            s.push('"');
            if st.paint != 0 {
                let _ = write!(s, r#" data-paint="{}""#, st.paint);
                if st.paint & 2 != 0 { s.push_str(r#" stroke-linecap="square""#); }
            }
            if st.opacity < 0.9995 {
                let _ = write!(s, r#" stroke-opacity="{}""#, unit(st.opacity));
            }
            s.push_str(r#" d=""#);
            for (i, p) in st.points.iter().enumerate() {
                s.push(if i == 0 { 'M' } else { 'L' });
                let _ = write!(s, "{} {}", p.x, p.y);
            }
            if st.points.len() == 1 {
                let p = &st.points[0];
                let _ = write!(s, "L{} {}", p.x, p.y);
            }
            s.push_str(r#""/>"#);
        }
        s.push_str("</g>");
    }
    s.push_str("</svg>");
    s
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!(" {name}=\"");
    let i = tag.find(&key)? + key.len();
    let j = tag[i..].find('"')? + i;
    Some(tag[i..j].replace("&quot;", "\"").replace("&lt;", "<").replace("&amp;", "&"))
}

fn numbers(s: &str) -> Vec<f32> {
    s.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-' || c == 'e' || c == 'E'))
        .filter(|t| !t.is_empty())
        .filter_map(|t| t.parse().ok())
        .collect()
}

/// Read back SVG written by `write_svg` (drafts). Anything else is ignored.
pub fn parse_svg(svg: &str) -> Option<Drawing> {
    let head = svg.find("<svg")?;
    let head_end = svg[head..].find('>')? + head;
    let vb = numbers(&attr(&svg[head..head_end], "viewBox")?);
    let mut d = Drawing { width: *vb.get(2)? as u32, height: *vb.get(3)? as u32, background: String::new(), layers: vec![] };
    if let Some(r) = svg[head_end..].find("<rect").map(|r| r + head_end) {
        if !svg[head_end..r].contains("<g") {
            let tag = &svg[r..svg[r..].find('>')? + r];
            d.background = attr(tag, "fill").map(expand_color).unwrap_or_default();
        }
    }
    let mut rest = &svg[head_end..];
    while let Some(g) = rest.find("<g ") {
        let gtag_end = rest[g..].find('>')? + g;
        let gtag = &rest[g..gtag_end];
        let close = rest[gtag_end..].find("</g>")? + gtag_end;
        let body = &rest[gtag_end + 1..close];
        let mut layer = Layer {
            name: attr(gtag, "data-n").unwrap_or_default(),
            visible: attr(gtag, "data-hidden").is_none(),
            opacity: attr(gtag, "opacity").and_then(|v| v.parse().ok()).unwrap_or(1.0),
            author: attr(gtag, "data-p").unwrap_or_default(),
            strokes: vec![],
            pixels: None,
        };
        if attr(gtag, "data-k").as_deref() == Some("x") {
            let size: u32 = attr(gtag, "data-g")?.parse().ok()?;
            if !(1..=128).contains(&size) {
                return None;
            }
            let mut g = PixelGrid { size, palette: vec![], cells: vec![0; (size * size) as usize], order: vec![] };
            let mut b = body;
            while let Some(p) = b.find("<path") {
                let end = b[p..].find("/>")? + p;
                let tag = &b[p..end];
                g.palette.push(attr(tag, "fill").map(expand_color).unwrap_or_else(|| "#000000".into()));
                let idx = g.palette.len() as u8;
                for run in attr(tag, "d").unwrap_or_default().split('M').filter(|s| !s.is_empty()) {
                    let v = numbers(run);
                    if v.len() >= 3 {
                        let (x, y, n) = (v[0] as u32, v[1] as u32, v[2] as u32);
                        for k in 0..n {
                            if let Some(c) = g.cells.get_mut((y * size + x + k) as usize) {
                                *c = idx;
                            }
                        }
                    }
                }
                b = &b[end..];
            }
            if let Some(o) = attr(gtag, "data-o") {
                g.order = o.split(',').filter_map(|v| v.parse().ok()).collect();
            }
            layer.pixels = Some(g);
        } else {
            let mut b = body;
            while let Some(p) = b.find("<path") {
                let end = b[p..].find("/>")? + p;
                let tag = &b[p..end];
                let v = numbers(&attr(tag, "d").unwrap_or_default());
                let mut pts: Vec<Point> = v.chunks(2).filter(|c| c.len() == 2).map(|c| Point { x: c[0], y: c[1] }).collect();
                if pts.len() == 2 && pts[0] == pts[1] {
                    pts.pop();
                }
                layer.strokes.push(Stroke {
                    paint: attr(tag, "data-paint").and_then(|v| v.parse::<u8>().ok()).unwrap_or(0) & 3,
                    color: attr(tag, "stroke").map(expand_color).unwrap_or_else(|| "#000000".into()),
                    width: attr(tag, "stroke-width").and_then(|v| v.parse().ok()).unwrap_or(2.0),
                    opacity: attr(tag, "stroke-opacity").and_then(|v| v.parse().ok()).unwrap_or(1.0),
                    points: pts,
                });
                b = &b[end..];
            }
        }
        d.layers.push(layer);
        rest = &rest[close + 4..];
    }
    Some(d)
}

// ---------- exported to Swift ----------

/// Encode for posting: "nd:" + Z85(brotli(binary)), at most 100 KB.
#[uniffi::export]
pub fn draw_encode(drawing: Drawing) -> Result<Encoded, crate::engine::NosnyaError> {
    encode(&drawing).map_err(crate::engine::NosnyaError::Msg)
}

/// Share of the 100 KB budget used so far (0..1+), for the hint while drawing.
#[uniffi::export]
pub fn draw_budget(drawing: Drawing) -> f32 {
    budget_used(&drawing)
}

/// Event content (or a draft's SVG) -> drawing; None when it is not ours.
#[uniffi::export]
pub fn draw_decode(content: String) -> Option<Drawing> {
    decode_content(&content)
}

/// Drawing -> plain SVG text (drafts are saved like this, lossless).
#[uniffi::export]
pub fn draw_svg(drawing: Drawing) -> String {
    write_svg(&drawing)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wobbly(n: usize, seed: u32) -> Vec<Point> {
        let mut s = seed.wrapping_mul(2654435761).wrapping_add(1);
        let mut rnd = move || {
            s = s.wrapping_mul(1103515245).wrapping_add(12345);
            (s >> 16) as f32 / 65536.0
        };
        let (mut x, mut y, mut a) = (rnd() * 800.0, rnd() * 800.0, rnd() * std::f32::consts::TAU);
        (0..n)
            .map(|_| {
                a += (rnd() - 0.5) * 0.3;
                x += a.cos() * 2.5 + (rnd() - 0.5) * 0.4;
                y += a.sin() * 2.5 + (rnd() - 0.5) * 0.4;
                Point { x, y }
            })
            .collect()
    }

    fn vector(strokes: usize, points: usize) -> Drawing {
        let colors = ["#e94560", "#222222", "#4d96ff", "#ffb648"];
        Drawing {
            width: 800,
            height: 800,
            background: "#ffffff".into(),
            layers: vec![
                Layer {
                    name: "下書き".into(),
                    visible: true,
                    opacity: 0.6,
                    author: "b3e43e8c".into(),
                    strokes: (0..strokes / 2).map(|i| Stroke { paint: 0, color: colors[i % 4].into(), width: 2.0 + (i % 5) as f32, opacity: 1.0, points: wobbly(points, i as u32) }).collect(),
                    pixels: None,
                },
                Layer {
                    name: "線".into(),
                    visible: true,
                    opacity: 1.0,
                    author: String::new(),
                    strokes: (strokes / 2..strokes).map(|i| Stroke { paint: 0, color: colors[i % 4].into(), width: 2.5, opacity: 0.5, points: wobbly(points, i as u32) }).collect(),
                    pixels: None,
                },
            ],
        }
    }

    fn poly_dist(p: &Point, poly: &[Point]) -> f32 {
        if poly.len() == 1 {
            return ((p.x - poly[0].x).powi(2) + (p.y - poly[0].y).powi(2)).sqrt();
        }
        poly.windows(2).map(|w| seg_dist((p.x, p.y), (w[0].x, w[0].y), (w[1].x, w[1].y))).fold(f32::MAX, f32::min)
    }

    /// two-sided vertex Hausdorff distance
    fn hausdorff(a: &[Point], b: &[Point]) -> f32 {
        let ab = a.iter().map(|p| poly_dist(p, b)).fold(0.0, f32::max);
        let ba = b.iter().map(|p| poly_dist(p, a)).fold(0.0, f32::max);
        ab.max(ba)
    }

    #[test]
    fn fidelity_and_roundtrip() {
        let d = vector(40, 150);
        let e = encode(&d).unwrap();
        assert!(e.content.starts_with(PREFIX));
        assert_eq!(e.squeeze_level, 0);
        let back = decode_content(&e.content).unwrap();
        assert_eq!(back.width, 800);
        assert_eq!(back.background, "#ffffff");
        assert_eq!(back.layers.len(), 2);
        assert_eq!(back.layers[0].name, "下書き");
        assert_eq!(back.layers[0].author, "b3e43e8c");
        assert!((back.layers[0].opacity - 0.6).abs() < 0.01);
        let mut worst = 0.0f32;
        for (la, lb) in d.layers.iter().zip(&back.layers) {
            assert_eq!(la.strokes.len(), lb.strokes.len(), "every stroke kept, in order");
            for (a, b) in la.strokes.iter().zip(&lb.strokes) {
                assert_eq!(a.color, b.color);
                assert!((a.width - b.width).abs() < 0.26);
                assert!((a.opacity - b.opacity).abs() < 0.01);
                worst = worst.max(hausdorff(&a.points, &b.points));
            }
        }
        println!("max error {worst:.3}, content {} bytes, raw {}", e.content.len(), e.raw_bytes);
        assert!(worst <= 0.25, "fidelity {worst}");
    }

    #[test]
    fn pixels_roundtrip_with_order_and_overpaint() {
        let n = 32u32;
        let total = (n * n) as usize;
        let mut cells = vec![0u8; total];
        let mut order = vec![];
        for y in 4..20u32 {
            for x in 6..26u32 {
                let i = (y * n + x) as usize;
                cells[i] = if (x + y) % 5 == 0 { 2 } else { 1 };
                order.push(i as u32);
            }
        }
        // repaint a few cells later (only the last paint counts)
        for i in [5 * 32 + 7, 6 * 32 + 8] {
            cells[i] = 3;
            order.push(i as u32);
        }
        let d = Drawing {
            width: 800,
            height: 600,
            background: String::new(),
            layers: vec![Layer { name: "ドット".into(), visible: true, opacity: 1.0, author: String::new(), strokes: vec![], pixels: Some(PixelGrid { size: n, palette: vec!["#000000".into(), "#ff8800".into(), "#00aaff".into()], cells: cells.clone(), order }) }],
        };
        let e = encode(&d).unwrap();
        println!("pixel 32x32: {} bytes", e.content.len());
        let back = decode_content(&e.content).unwrap();
        let g = back.layers[0].pixels.as_ref().unwrap();
        assert_eq!(g.cells, cells);
        assert_eq!(g.order.len(), cells.iter().filter(|c| **c != 0).count(), "one entry per painted cell");
        assert_eq!(*g.order.last().unwrap(), (6 * 32 + 8) as u32, "repainted cell comes last");
        assert!(e.content.len() < 400);
    }

    #[test]
    fn sizes_and_hard_limit() {
        let e = encode(&vector(50, 120)).unwrap();
        println!("50 strokes: {} bytes", e.content.len());
        // random-walk test strokes are noisier than real ones; real-data sizes are
        // checked by tests/draw_real.rs
        assert!(e.content.len() < 10 * 1024);
        let heavy = vector(2000, 400);
        match encode(&heavy) {
            Ok(e) => {
                println!("heavy: {} bytes, level {}", e.content.len(), e.squeeze_level);
                assert!(e.content.len() <= MAX_CONTENT);
            }
            Err(m) => println!("heavy refused: {m}"),
        }
    }

    #[test]
    fn z85_roundtrip_all_lengths() {
        for n in 0..40usize {
            let data: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            let s = z85_encode(&data);
            assert!(!s.contains('"') && !s.contains('\\'));
            assert_eq!(z85_decode(&s).unwrap(), data, "len {n}");
        }
    }

    #[test]
    fn unpack_refuses_large_window_and_keeps_the_size_limit() {
        let pack = |data: &[u8], large_window: bool| {
            let p = brotli::enc::BrotliEncoderParams { quality: 5, large_window, lgwin: if large_window { 25 } else { 22 }, ..Default::default() };
            let mut out = vec![];
            brotli::BrotliCompress(&mut &data[..], &mut out, &p).unwrap();
            out
        };
        let bin = encode_bin(&vector(4, 30), LEVELS[0]);
        assert_eq!(brotli_unpack(&pack(&bin, false)).unwrap(), bin);
        assert_eq!(brotli_unpack(&brotli_pack(&bin)).unwrap(), bin);
        let large = pack(&bin, true);
        assert!(brotli_unpack(&large).is_none());
        assert!(decode_content(&format!("{PREFIX}{}", z85_encode(&large))).is_none());
        // every normal window size still opens
        for lgwin in 10..=24 {
            let p = brotli::enc::BrotliEncoderParams { quality: 5, lgwin, ..Default::default() };
            let mut out = vec![];
            brotli::BrotliCompress(&mut &bin[..], &mut out, &p).unwrap();
            assert_eq!(brotli_unpack(&out).unwrap(), bin, "window {lgwin}");
        }
        // never more than 16 MB after unpacking
        let long = pack(&vec![0u8; 17 * 1024 * 1024], false);
        assert_eq!(brotli_unpack(&long).unwrap().len(), 16 * 1024 * 1024);
    }

    #[test]
    fn limits_count_the_whole_drawing() {
        // one layer / style per section, repeated: the total counts
        let repeated = |tag: u8, body: &[u8], times: usize| {
            let mut bin = b"ND\x01".to_vec();
            (0..times).for_each(|_| section(tag, body, &mut bin));
            // an empty stroke table for the layers
            section(0x04, &[0; 64], &mut bin);
            decode_bin(&bin)
        };
        let layer = [1, 1, 255, 0, 0, 0, 0, 0];
        assert_eq!(repeated(0x03, &layer, 64).unwrap().layers.len(), 64);
        assert!(repeated(0x03, &layer, 65).is_none());
        let style = [1, 0, 0, 0, 4, 255];
        assert!(repeated(0x02, &style, 65_536).is_some());
        assert!(repeated(0x02, &style, 65_537).is_none());
        // strokes of all layers together
        let strokes = |per_layer: usize| {
            let mut bin = b"ND\x01".to_vec();
            section(0x03, &[2, 1, 255, 0, 0, 0, 0, 0, 1, 255, 0, 0, 0, 0, 0], &mut bin);
            let mut table = vec![];
            for _ in 0..2 {
                put(per_layer as u32, &mut table);
                table.resize(table.len() + per_layer * 2, 0);
            }
            section(0x04, &table, &mut bin);
            decode_bin(&bin)
        };
        assert!(strokes(MAX_STROKES / 2).is_some());
        assert!(strokes(MAX_STROKES / 2 + 1).is_none());
    }

    #[test]
    fn skips_unknown_sections_and_rejects_garbage() {
        let d = vector(4, 30);
        let mut bin = encode_bin(&d, LEVELS[0]);
        // a future section is ignored
        section(0x40, b"future data", &mut bin);
        let back = decode_bin(&bin).unwrap();
        assert_eq!(back.layers.iter().map(|l| l.strokes.len()).sum::<usize>(), 4);
        // a newer major version is refused
        let mut v2 = bin.clone();
        v2[2] = 2;
        assert!(decode_bin(&v2).is_none());
        // truncation and junk
        assert!(decode_bin(&bin[..bin.len() / 2]).is_none());
        assert!(decode_content("nd:!!!!!").is_none());
        assert!(decode_content("nd:00000").is_none());
        assert!(decode_content("hello").is_none());
    }

    #[test]
    fn grouped_brush_and_bucket_survive_squeezing_and_svg() {
        let mut d = vector(2, 4);
        let layer = &mut d.layers[0];
        layer.strokes = [0, 1, 2, 3].into_iter().map(|paint| Stroke {
            paint, color: "#123456".into(), width: 1.0, opacity: 1.0,
            points: vec![Point { x: 2.5, y: 3.5 }, Point { x: 4.5, y: 3.5 }],
        }).collect();
        for opts in LEVELS {
            let decoded = decode_bin(&encode_bin(&d, opts)).unwrap();
            assert_eq!(decoded.layers[0].strokes, d.layers[0].strokes);
        }
        assert_eq!(parse_svg(&write_svg(&d)).unwrap().layers[0].strokes, d.layers[0].strokes);
        let content = encode(&d).unwrap().content;
        assert_eq!(decode_content(&content).unwrap().layers[0].strokes, d.layers[0].strokes);
    }

    #[test]
    fn svg_draft_roundtrip_is_lossless() {
        let mut d = vector(6, 20);
        d.layers[1].visible = false;
        d.layers.push(Layer { name: "ド\"ット<&".into(), visible: true, opacity: 0.5, author: String::new(), strokes: vec![], pixels: Some(PixelGrid { size: 16, palette: vec!["#123456".into(), "#abcdef".into()], cells: (0..256).map(|i| (i % 3) as u8).collect(), order: vec![3, 1, 4, 1, 5] }) });
        let back = parse_svg(&write_svg(&d)).unwrap();
        assert_eq!(back.layers.len(), 3);
        assert!(!back.layers[1].visible);
        assert_eq!(back.layers[2].name, "ド\"ット<&");
        assert_eq!(back.layers[0].strokes, d.layers[0].strokes);
        assert_eq!(back.layers[2].pixels, d.layers[2].pixels);
    }
}
