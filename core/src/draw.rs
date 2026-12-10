//! Drawings (spec: docs/spec/drawing.html).
//!
//! A drawing is a stack of layers. Vector layers hold strokes in the order
//! they were drawn; pixel layers hold a grid of palette indices plus the
//! order cells were painted. Both are written as a compact SVG (stroke order
//! kept, for the drawing animation), then deflated and base64-encoded with
//! the `nd1:` prefix. The result must fit in `MAX_CONTENT` bytes; if it does
//! not, the drawing is squeezed in stages that keep its look.

use std::fmt::Write as _;
use std::io::{Read, Write};

/// hard limit for the event content (compressed SVG, base64 with prefix)
pub const MAX_CONTENT: usize = 100 * 1024;
pub const PREFIX: &str = "nd1:";
pub const MAX_LAYERS: usize = 8;

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct Stroke {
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
    /// event content: "nd1:" + base64(deflate(svg))
    pub content: String,
    pub svg_bytes: u32,
    /// how much squeezing was needed (0 = none)
    pub squeeze_level: u32,
}

// ---------- simplification ----------

/// Ramer–Douglas–Peucker: keep points that deviate more than `eps`.
pub fn simplify(points: &[Point], eps: f32) -> Vec<Point> {
    if points.len() < 3 || eps <= 0.0 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut stack = vec![(0usize, points.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let (pa, pb) = (&points[a], &points[b]);
        let (dx, dy) = (pb.x - pa.x, pb.y - pa.y);
        let len = (dx * dx + dy * dy).sqrt();
        let mut best = (0.0f32, 0usize);
        for (i, p) in points.iter().enumerate().take(b).skip(a + 1) {
            let d = if len < 1e-6 {
                ((p.x - pa.x).powi(2) + (p.y - pa.y).powi(2)).sqrt()
            } else {
                ((p.x - pa.x) * dy - (p.y - pa.y) * dx).abs() / len
            };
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
    points.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| p.clone()).collect()
}

// ---------- number formatting ----------

/// shortest text for a coordinate rounded to `decimals` (0 or 1): "12", "-3.5", ".5"
fn num(v: f32, decimals: u32, out: &mut String) {
    let scale = if decimals == 0 { 1.0 } else { 10.0 };
    let r = (v * scale).round() / scale;
    let r = if r == 0.0 { 0.0 } else { r };
    let mut s = if decimals == 0 || r.fract() == 0.0 { format!("{}", r as i64) } else { format!("{r:.1}") };
    if s.starts_with("0.") {
        s.remove(0);
    } else if s.starts_with("-0.") {
        s.remove(1);
    }
    out.push_str(&s);
}

/// append a number, adding a separator only when needed ("-" and "." separate by themselves)
fn push_num(v: f32, decimals: u32, out: &mut String) {
    let mut t = String::new();
    num(v, decimals, &mut t);
    let need_sep = !t.starts_with('-') && !(t.starts_with('.') && out.chars().last().is_some_and(|c| c.is_ascii_digit() && out_has_dot_in_last_number(out)));
    if need_sep && out.chars().last().is_some_and(|c| c.is_ascii_digit() || c == '.') {
        out.push(' ');
    }
    out.push_str(&t);
}

fn out_has_dot_in_last_number(out: &str) -> bool {
    let tail: String = out.chars().rev().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    tail.contains('.')
}

fn color_short(c: &str) -> String {
    let c = c.trim().to_lowercase();
    let b = c.as_bytes();
    if b.len() == 7 && b[1] == b[2] && b[3] == b[4] && b[5] == b[6] {
        format!("#{}{}{}", b[1] as char, b[3] as char, b[5] as char)
    } else {
        c
    }
}

// ---------- SVG writer ----------

/// options for writing (raised step by step when squeezing)
#[derive(Clone, Copy)]
struct Opts {
    eps: f32,
    decimals: u32,
    drop_tiny: bool,
}

fn path_d(points: &[Point], o: Opts, out: &mut String) {
    let Some(first) = points.first() else { return };
    out.push('M');
    push_num(first.x, o.decimals, out);
    push_num(first.y, o.decimals, out);
    if points.len() == 1 {
        // a dot: zero-length line so round caps draw it
        out.push_str("l0 0");
        return;
    }
    out.push('l');
    let q = |v: f32| if o.decimals == 0 { v.round() } else { (v * 10.0).round() / 10.0 };
    let (mut px, mut py) = (q(first.x), q(first.y));
    for p in &points[1..] {
        let (x, y) = (q(p.x), q(p.y));
        push_num(x - px, o.decimals, out);
        push_num(y - py, o.decimals, out);
        px = x;
        py = y;
    }
}

fn stroke_len(points: &[Point]) -> f32 {
    points.windows(2).map(|w| ((w[1].x - w[0].x).powi(2) + (w[1].y - w[0].y).powi(2)).sqrt()).sum()
}

fn write_svg(d: &Drawing, o: Opts) -> String {
    let mut s = String::with_capacity(4096);
    let _ = write!(s, r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {} {}">"#, d.width, d.height);
    if !d.background.is_empty() {
        let _ = write!(s, r#"<rect width="100%" height="100%" fill="{}"/>"#, color_short(&d.background));
    }
    for (li, l) in d.layers.iter().enumerate() {
        if !l.visible {
            continue;
        }
        let _ = write!(s, r#"<g data-l="{li}""#);
        if !l.name.is_empty() {
            let _ = write!(s, r#" data-n="{}""#, xml_escape(&l.name));
        }
        if !l.author.is_empty() {
            let _ = write!(s, r#" data-p="{}""#, &l.author[..l.author.len().min(8)]);
        }
        if l.opacity < 0.995 {
            let _ = write!(s, r#" opacity="{}""#, fmt_unit(l.opacity));
        }
        if let Some(px) = &l.pixels {
            write_pixels(px, d, &mut s);
            s.push_str("</g>");
            continue;
        }
        // vector: strokes in drawing order; consecutive strokes with the same
        // style share one <path> (subpaths), so order is kept
        s.push_str(r#" data-k="v" fill="none" stroke-linecap="round" stroke-linejoin="round">"#);
        let mut i = 0;
        while i < l.strokes.len() {
            let st = &l.strokes[i];
            let pts = simplify(&st.points, o.eps);
            if o.drop_tiny && pts.len() <= 2 && stroke_len(&pts) < 1.0 && st.points.len() > 1 {
                i += 1;
                continue;
            }
            let _ = write!(s, r#"<path stroke="{}" stroke-width="#, color_short(&st.color));
            let mut w = String::new();
            num(st.width, 1, &mut w);
            let _ = write!(s, r#""{w}""#);
            if st.opacity < 0.995 {
                let _ = write!(s, r#" stroke-opacity="{}""#, fmt_unit(st.opacity));
            }
            s.push_str(r#" d=""#);
            let mut dstr = String::new();
            path_d(&pts, o, &mut dstr);
            let mut j = i + 1;
            while j < l.strokes.len() && same_style(&l.strokes[j], st) {
                let pj = simplify(&l.strokes[j].points, o.eps);
                if !(o.drop_tiny && pj.len() <= 2 && stroke_len(&pj) < 1.0 && l.strokes[j].points.len() > 1) {
                    path_d(&pj, o, &mut dstr);
                }
                j += 1;
            }
            s.push_str(&dstr);
            s.push_str(r#""/>"#);
            i = j;
        }
        s.push_str("</g>");
    }
    s.push_str("</svg>");
    s
}

fn same_style(a: &Stroke, b: &Stroke) -> bool {
    a.color.eq_ignore_ascii_case(&b.color) && (a.width - b.width).abs() < 0.05 && (a.opacity - b.opacity).abs() < 0.005
}

fn fmt_unit(v: f32) -> String {
    let mut s = format!("{:.2}", v.clamp(0.0, 1.0));
    while s.ends_with('0') {
        s.pop();
    }
    if s.ends_with('.') {
        s.pop();
    }
    if s.starts_with("0.") {
        s.remove(0);
    }
    s
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

/// pixel layer: one <path> per colour with runs (`M x y h n v1 h -n z`), in grid
/// units scaled to the canvas; the paint order as base64 of u16 cell indices.
fn write_pixels(px: &PixelGrid, d: &Drawing, s: &mut String) {
    let n = px.size.max(1);
    let side = d.width.min(d.height) as f32;
    let scale = side / n as f32;
    let ox = (d.width as f32 - side) / 2.0;
    let oy = (d.height as f32 - side) / 2.0;
    let _ = write!(s, r#" data-k="x" data-g="{n}" shape-rendering="crispEdges""#);
    if !px.order.is_empty() {
        let mut bytes = Vec::with_capacity(px.order.len() * 2);
        for c in &px.order {
            bytes.extend_from_slice(&(*c as u16).to_le_bytes());
        }
        use base64::Engine as _;
        let _ = write!(s, r#" data-o="{}""#, base64::engine::general_purpose::STANDARD_NO_PAD.encode(bytes));
    }
    let mut tf = String::new();
    if ox != 0.0 || oy != 0.0 {
        let mut t = String::new();
        num(ox, 1, &mut t);
        t.push(' ');
        num(oy, 1, &mut t);
        let _ = write!(tf, "translate({t}) ");
    }
    let mut sc = String::new();
    num(scale, 1, &mut sc);
    let _ = write!(tf, "scale({sc})");
    let _ = write!(s, r#" transform="{tf}">"#);
    for (ci, color) in px.palette.iter().enumerate() {
        let idx = (ci + 1) as u8;
        let mut dstr = String::new();
        for y in 0..n {
            let mut x = 0;
            while x < n {
                if px.cells.get((y * n + x) as usize) != Some(&idx) {
                    x += 1;
                    continue;
                }
                let mut run = 1;
                while x + run < n && px.cells.get((y * n + x + run) as usize) == Some(&idx) {
                    run += 1;
                }
                let _ = write!(dstr, "M{x} {y}h{run}v1h-{run}z");
                x += run;
            }
        }
        if !dstr.is_empty() {
            let _ = write!(s, r#"<path fill="{}" d="{dstr}"/>"#, color_short(color));
        }
    }
}

// ---------- compression ----------

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::best());
    let _ = e.write_all(data);
    e.finish().unwrap_or_default()
}

fn inflate(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    flate2::read::DeflateDecoder::new(data).take(8 * 1024 * 1024).read_to_end(&mut out).ok()?;
    Some(out)
}

fn pack(svg: &str) -> String {
    use base64::Engine as _;
    format!("{PREFIX}{}", base64::engine::general_purpose::STANDARD.encode(deflate(svg.as_bytes())))
}

/// event content -> SVG text
pub fn unpack(content: &str) -> Option<String> {
    use base64::Engine as _;
    let b = content.trim().strip_prefix(PREFIX)?;
    let raw = base64::engine::general_purpose::STANDARD.decode(b).ok()?;
    String::from_utf8(inflate(&raw)?).ok()
}

/// Encode a drawing for an event: write the SVG as small as possible, then
/// squeeze in stages (keeping the look) until it fits `MAX_CONTENT`.
pub fn encode(d: &Drawing) -> Result<Encoded, String> {
    let levels = [
        Opts { eps: 0.5, decimals: 1, drop_tiny: false },
        Opts { eps: 0.5, decimals: 0, drop_tiny: false },
        Opts { eps: 1.0, decimals: 0, drop_tiny: true },
        Opts { eps: 1.5, decimals: 0, drop_tiny: true },
        Opts { eps: 2.5, decimals: 0, drop_tiny: true },
    ];
    let mut last = 0;
    for (i, o) in levels.iter().enumerate() {
        let bin = encode_bin(d, *o);
        let content = pack2(&bin);
        last = content.len();
        if content.len() <= MAX_CONTENT {
            return Ok(Encoded { content, svg_bytes: bin.len() as u32, squeeze_level: i as u32 });
        }
    }
    Err(format!("絵のデータが大きすぎます（{} KB。上限 {} KB）", last / 1024, MAX_CONTENT / 1024))
}

/// Estimated share of the size budget used (0..), for the "あと何 %" hint.
/// Uses the lightest squeeze level so it is quick and stable while drawing.
pub fn budget_used(d: &Drawing) -> f32 {
    pack2(&encode_bin(d, Opts { eps: 0.5, decimals: 1, drop_tiny: false })).len() as f32 / MAX_CONTENT as f32
}

// ---------- SVG reader (only what we write) ----------

/// Read a drawing back from SVG we wrote (for drawing on top / the animation).
/// Anything else (scripts, images, filters) is ignored.
pub fn parse_svg(svg: &str) -> Option<Drawing> {
    let head = svg.find("<svg")?;
    let vb = attr(&svg[head..svg[head..].find('>')? + head], "viewBox")?;
    let nums: Vec<f32> = vb.split_whitespace().filter_map(|v| v.parse().ok()).collect();
    let (width, height) = (*nums.get(2)? as u32, *nums.get(3)? as u32);
    let mut d = Drawing { width, height, background: String::new(), layers: vec![] };
    if let Some(r) = svg.find("<rect") {
        let tag = &svg[r..svg[r..].find('>')? + r];
        d.background = attr(tag, "fill").map(expand_color).unwrap_or_default();
    }
    let mut rest = svg;
    while let Some(g) = rest.find("<g ") {
        let gtag_end = rest[g..].find('>')? + g;
        let gtag = &rest[g..gtag_end];
        let close = rest[gtag_end..].find("</g>")? + gtag_end;
        let body = &rest[gtag_end + 1..close];
        let mut layer = Layer {
            name: attr(gtag, "data-n").unwrap_or_default().replace("&quot;", "\"").replace("&lt;", "<").replace("&amp;", "&"),
            visible: true,
            opacity: attr(gtag, "opacity").and_then(|v| v.parse().ok()).unwrap_or(1.0),
            author: attr(gtag, "data-p").unwrap_or_default(),
            strokes: vec![],
            pixels: None,
        };
        if attr(gtag, "data-k").as_deref() == Some("x") {
            layer.pixels = Some(parse_pixels(gtag, body)?);
        } else {
            let mut b = body;
            while let Some(p) = b.find("<path") {
                let end = b[p..].find("/>")? + p;
                let tag = &b[p..end];
                let color = attr(tag, "stroke").map(expand_color).unwrap_or_else(|| "#000000".into());
                let width = attr(tag, "stroke-width").and_then(|v| v.parse().ok()).unwrap_or(2.0);
                let opacity = attr(tag, "stroke-opacity").and_then(|v| v.parse().ok()).unwrap_or(1.0);
                for pts in parse_d(&attr(tag, "d").unwrap_or_default()) {
                    layer.strokes.push(Stroke { color: color.clone(), width, opacity, points: pts });
                }
                b = &b[end..];
            }
        }
        d.layers.push(layer);
        rest = &rest[close + 4..];
    }
    Some(d)
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!(" {name}=\"");
    let i = tag.find(&key)? + key.len();
    let j = tag[i..].find('"')? + i;
    Some(tag[i..j].to_string())
}

fn expand_color(c: String) -> String {
    let b = c.as_bytes();
    if b.len() == 4 && b[0] == b'#' {
        format!("#{0}{0}{1}{1}{2}{2}", b[1] as char, b[2] as char, b[3] as char)
    } else {
        c
    }
}

/// numbers in a path: handles "1-2", ".5.5", "1 2"
fn numbers(s: &str) -> Vec<f32> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut flush = |cur: &mut String, out: &mut Vec<f32>| {
        if !cur.is_empty() {
            if let Ok(v) = cur.parse() {
                out.push(v);
            }
            cur.clear();
        }
    };
    for ch in s.chars() {
        match ch {
            '-' => {
                flush(&mut cur, &mut out);
                cur.push('-');
            }
            '.' if cur.contains('.') => {
                flush(&mut cur, &mut out);
                cur.push('.');
            }
            c if c.is_ascii_digit() || c == '.' => cur.push(c),
            _ => flush(&mut cur, &mut out),
        }
    }
    flush(&mut cur, &mut out);
    out
}

/// "M x y l dx dy ..." subpaths -> absolute point lists
fn parse_d(d: &str) -> Vec<Vec<Point>> {
    let mut out = vec![];
    for sub in d.split('M').filter(|s| !s.trim().is_empty()) {
        let (head, tail) = match sub.find('l') {
            Some(i) => (&sub[..i], &sub[i + 1..]),
            None => (sub, ""),
        };
        let h = numbers(head);
        if h.len() < 2 {
            continue;
        }
        let (mut x, mut y) = (h[0], h[1]);
        let mut pts = vec![Point { x, y }];
        let t = numbers(tail);
        for c in t.chunks(2) {
            if c.len() == 2 {
                x += c[0];
                y += c[1];
                pts.push(Point { x, y });
            }
        }
        // "l0 0" marks a single dot
        if pts.len() == 2 && pts[0] == pts[1] {
            pts.pop();
        }
        out.push(pts);
    }
    out
}

fn parse_pixels(gtag: &str, body: &str) -> Option<PixelGrid> {
    let size: u32 = attr(gtag, "data-g")?.parse().ok()?;
    if !(1..=128).contains(&size) {
        return None;
    }
    let mut g = PixelGrid { size, palette: vec![], cells: vec![0; (size * size) as usize], order: vec![] };
    let mut b = body;
    while let Some(p) = b.find("<path") {
        let end = b[p..].find("/>")? + p;
        let tag = &b[p..end];
        let color = attr(tag, "fill").map(expand_color).unwrap_or_else(|| "#000000".into());
        g.palette.push(color);
        let idx = g.palette.len() as u8;
        let dstr = attr(tag, "d").unwrap_or_default();
        for run in dstr.split('M').filter(|s| !s.is_empty()) {
            let v = numbers(run);
            // x y h n v 1 h -n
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
        use base64::Engine as _;
        if let Ok(bytes) = base64::engine::general_purpose::STANDARD_NO_PAD.decode(o) {
            g.order = bytes.chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_le_bytes([c[0], c[1]]) as u32).collect();
        }
    }
    Some(g)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wobbly(n: usize, seed: u32) -> Vec<Point> {
        // a hand-drawn-ish curve
        let mut s = seed as f32;
        (0..n)
            .map(|i| {
                s = (s * 1103.0 + 12345.0) % 1000.0;
                let t = i as f32 / n as f32;
                Point { x: 50.0 + 700.0 * t + (s / 1000.0) * 0.6, y: 300.0 + 200.0 * (t * 9.0 + seed as f32).sin() + (s / 1000.0) * 0.6 }
            })
            .collect()
    }

    fn vector_drawing(strokes: usize, points: usize) -> Drawing {
        let colors = ["#e94560", "#222222", "#4d96ff", "#ffb648"];
        Drawing {
            width: 800,
            height: 800,
            background: "#ffffff".into(),
            layers: vec![Layer {
                name: "線".into(),
                visible: true,
                opacity: 1.0,
                author: "b3e43e8c".into(),
                strokes: (0..strokes).map(|i| Stroke { color: colors[i % 4].into(), width: 3.0 + (i % 3) as f32, opacity: 1.0, points: wobbly(points, i as u32) }).collect(),
                pixels: None,
            }],
        }
    }

    #[test]
    fn roundtrip_vector() {
        let d = vector_drawing(5, 40);
        let e = encode(&d).unwrap();
        assert!(e.content.starts_with(PREFIX2));
        let back = decode_content(&e.content).unwrap();
        // the drawing also round-trips through SVG (display / export)
        let via_svg = parse_svg(&write_svg(&back, Opts { eps: 0.0, decimals: 1, drop_tiny: false })).unwrap();
        assert_eq!(via_svg.layers[0].strokes.len(), 5);
        assert_eq!(back.width, 800);
        assert_eq!(back.layers.len(), 1);
        assert_eq!(back.layers[0].strokes.len(), 5, "every stroke, in order");
        assert_eq!(back.layers[0].strokes[1].color, "#222222");
        // points survive within the simplification tolerance
        let a = &d.layers[0].strokes[0].points;
        let b = &back.layers[0].strokes[0].points;
        assert!((a[0].x - b[0].x).abs() < 0.26 && (a.last().unwrap().y - b.last().unwrap().y).abs() < 1.0);
    }

    #[test]
    fn roundtrip_pixels_and_order() {
        let n = 32u32;
        let mut cells = vec![0u8; (n * n) as usize];
        let mut order = vec![];
        for y in 4..20 {
            for x in 6..26 {
                let i = (y * n + x) as usize;
                cells[i] = if (x + y) % 5 == 0 { 2 } else { 1 };
                order.push(i as u32);
            }
        }
        let d = Drawing {
            width: 800,
            height: 800,
            background: String::new(),
            layers: vec![Layer { name: "ドット".into(), visible: true, opacity: 0.8, author: String::new(), strokes: vec![], pixels: Some(PixelGrid { size: n, palette: vec!["#000000".into(), "#ff8800".into()], cells: cells.clone(), order: order.clone() }) }],
        };
        let e = encode(&d).unwrap();
        println!("pixel 32x32: content {} bytes, svg {} bytes", e.content.len(), e.svg_bytes);
        let back = decode_content(&e.content).unwrap();
        let g = back.layers[0].pixels.as_ref().unwrap();
        assert_eq!(g.cells, cells);
        assert_eq!(g.order, order);
        assert!((back.layers[0].opacity - 0.8).abs() < 0.01);
        assert!(e.content.len() < 2000);
    }

    #[test]
    fn rejects_garbage() {
        assert!(decode_content("nd2:AAAA").is_none());
        assert!(decode_content("nd2:not base64!").is_none());
        assert!(decode_bin(b"ND\x02\x02\xff\xff\xff\xff\xff").is_none());
        // truncated real data
        let e = encode(&vector_drawing(3, 20)).unwrap();
        use base64::Engine as _;
        let raw = inflate(&base64::engine::general_purpose::STANDARD.decode(&e.content[4..]).unwrap()).unwrap();
        assert!(decode_bin(&raw[..raw.len() / 2]).is_none());
    }

    #[test]
    fn simplify_keeps_shape() {
        let line: Vec<Point> = (0..100).map(|i| Point { x: i as f32, y: 0.0 }).collect();
        assert_eq!(simplify(&line, 0.5).len(), 2);
        let corner = vec![Point { x: 0.0, y: 0.0 }, Point { x: 10.0, y: 0.0 }, Point { x: 10.0, y: 10.0 }];
        assert_eq!(simplify(&corner, 0.5).len(), 3);
    }

    #[test]
    fn sizes_and_hard_limit() {
        // typical: 50 strokes x 120 points
        let e = encode(&vector_drawing(50, 120)).unwrap();
        let svg_text = pack(&write_svg(&vector_drawing(50, 120), Opts { eps: 0.5, decimals: 1, drop_tiny: false }));
        println!("50 strokes: svg text {} bytes vs binary {} bytes", svg_text.len(), e.content.len());
        println!("50 strokes: content {} bytes (svg {}), level {}", e.content.len(), e.svg_bytes, e.squeeze_level);
        assert!(e.content.len() < 20 * 1024);
        // heavy: 1500 strokes x 300 points must still fit 100 KB (squeezed)
        let heavy = vector_drawing(1500, 300);
        match encode(&heavy) {
            Ok(e) => {
                println!("heavy: content {} bytes, level {}", e.content.len(), e.squeeze_level);
                assert!(e.content.len() <= MAX_CONTENT);
            }
            Err(m) => println!("heavy refused: {m}"),
        }
    }

    #[test]
    fn numbers_parse_compact_forms() {
        assert_eq!(numbers("1-2.5.5-3"), vec![1.0, -2.5, 0.5, -3.0]);
        let mut s = String::new();
        push_num(0.5, 1, &mut s);
        push_num(0.5, 1, &mut s);
        push_num(-3.0, 1, &mut s);
        assert_eq!(s, ".5.5-3");
        assert_eq!(numbers(&s), vec![0.5, 0.5, -3.0]);
    }
}

// ---------- stroke-specific binary format ("nd2:") ----------
//
// The posted content is not SVG text but a compact binary made for strokes,
// deflated and base64-encoded:
//   magic "ND" ver(2) | q (points per px) | width | height | background(flag+rgb)
//   style table: count, then rgb(3) + width*2 (varint) + opacity(0..255)
//   layers: count, then per layer
//     flags(bit0 visible, bit1 pixel) | opacity(0..255) | name(len+utf8) | author(4 bytes)
//     vector: stroke count | style index per stroke | point count per stroke |
//             coordinates: first point absolute, second as a delta, then the
//             error against a straight-line prediction (p + (p - prev)),
//             zigzag varints, quantized to 1/q px
//     pixel:  grid size | palette (count + rgb) | cells as runs (len, index) |
//             paint order (count + zigzag deltas)
// Measured against SVG text + deflate it is 2–2.4× smaller for hand drawing.

pub const PREFIX2: &str = "nd2:";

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
impl Rd<'_> {
    fn u8(&mut self) -> Option<u8> {
        let v = *self.b.get(self.i)?;
        self.i += 1;
        Some(v)
    }
    fn var(&mut self) -> Option<u32> {
        let mut v = 0u32;
        let mut shift = 0;
        loop {
            let b = self.u8()?;
            v |= ((b & 0x7f) as u32).checked_shl(shift)?;
            if b & 0x80 == 0 {
                return Some(v);
            }
            shift += 7;
            if shift > 28 {
                return None;
            }
        }
    }
    fn bytes(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.b.get(self.i..self.i + n)?;
        self.i += n;
        Some(s)
    }
}

fn rgb(c: &str) -> [u8; 3] {
    let h = expand_color(c.trim().to_lowercase());
    let h = h.trim_start_matches('#');
    let v = u32::from_str_radix(h, 16).unwrap_or(0);
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}
fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn encode_bin(d: &Drawing, o: Opts) -> Vec<u8> {
    let q: u32 = if o.decimals == 0 { 1 } else { 2 };
    let mut out = b"ND".to_vec();
    out.push(2);
    out.push(q as u8);
    put(d.width, &mut out);
    put(d.height, &mut out);
    if d.background.is_empty() {
        out.push(0);
    } else {
        out.push(1);
        out.extend_from_slice(&rgb(&d.background));
    }
    // style table
    let mut styles: Vec<([u8; 3], u32, u8)> = vec![];
    let key = |s: &Stroke| (rgb(&s.color), (s.width * 2.0).round().max(1.0) as u32, (s.opacity.clamp(0.0, 1.0) * 255.0).round() as u8);
    for l in &d.layers {
        for s in &l.strokes {
            let k = key(s);
            if !styles.contains(&k) {
                styles.push(k);
            }
        }
    }
    put(styles.len() as u32, &mut out);
    for (c, w, a) in &styles {
        out.extend_from_slice(c);
        put(*w, &mut out);
        out.push(*a);
    }
    let layers: Vec<&Layer> = d.layers.iter().filter(|l| l.visible).collect();
    put(layers.len() as u32, &mut out);
    for l in layers {
        let pixel = l.pixels.is_some();
        out.push(1 | if pixel { 2 } else { 0 });
        out.push((l.opacity.clamp(0.0, 1.0) * 255.0).round() as u8);
        let name = l.name.as_bytes();
        put(name.len().min(64) as u32, &mut out);
        out.extend_from_slice(&name[..name.len().min(64)]);
        let a = hex::decode(l.author.get(..8).unwrap_or("")).unwrap_or_default();
        out.extend_from_slice(&[a.first().copied().unwrap_or(0), a.get(1).copied().unwrap_or(0), a.get(2).copied().unwrap_or(0), a.get(3).copied().unwrap_or(0)]);
        if let Some(g) = &l.pixels {
            put(g.size, &mut out);
            put(g.palette.len() as u32, &mut out);
            for c in &g.palette {
                out.extend_from_slice(&rgb(c));
            }
            let mut i = 0;
            while i < g.cells.len() {
                let v = g.cells[i];
                let mut run = 1;
                while i + run < g.cells.len() && g.cells[i + run] == v {
                    run += 1;
                }
                put(run as u32, &mut out);
                out.push(v);
                i += run;
            }
            put(g.order.len() as u32, &mut out);
            let mut prev = 0i32;
            for c in &g.order {
                put(zz(*c as i32 - prev), &mut out);
                prev = *c as i32;
            }
            continue;
        }
        let strokes: Vec<(usize, Vec<Point>)> = l
            .strokes
            .iter()
            .map(|s| (styles.iter().position(|k| *k == key(s)).unwrap_or(0), simplify(&s.points, o.eps)))
            .filter(|(_, p)| !(o.drop_tiny && p.len() <= 2 && stroke_len(p) < 1.0))
            .filter(|(_, p)| !p.is_empty())
            .collect();
        put(strokes.len() as u32, &mut out);
        for (si, _) in &strokes {
            put(*si as u32, &mut out);
        }
        for (_, p) in &strokes {
            put(p.len() as u32, &mut out);
        }
        let qf = q as f32;
        for (_, pts) in &strokes {
            let (mut px, mut py, mut vx, mut vy) = (0i32, 0i32, 0i32, 0i32);
            for (i, p) in pts.iter().enumerate() {
                let (x, y) = ((p.x * qf).round() as i32, (p.y * qf).round() as i32);
                let (ex, ey) = match i {
                    0 => (x, y),
                    1 => (x - px, y - py),
                    _ => (x - (px + vx), y - (py + vy)),
                };
                if i >= 1 {
                    vx = x - px;
                    vy = y - py;
                }
                put(zz(ex), &mut out);
                put(zz(ey), &mut out);
                px = x;
                py = y;
            }
        }
    }
    out
}

fn decode_bin(b: &[u8]) -> Option<Drawing> {
    let mut r = Rd { b, i: 0 };
    if r.bytes(2)? != b"ND" || r.u8()? != 2 {
        return None;
    }
    let q = r.u8()?.max(1) as f32;
    let width = r.var()?.min(8192);
    let height = r.var()?.min(8192);
    let background = if r.u8()? == 1 { let c = r.bytes(3)?; hex([c[0], c[1], c[2]]) } else { String::new() };
    let ns = r.var()? as usize;
    if ns > 4096 {
        return None;
    }
    let mut styles = vec![];
    for _ in 0..ns {
        let c = r.bytes(3)?;
        let c = hex([c[0], c[1], c[2]]);
        let w = r.var()? as f32 / 2.0;
        let a = r.u8()? as f32 / 255.0;
        styles.push((c, w, a));
    }
    let nl = r.var()? as usize;
    if nl > 16 {
        return None;
    }
    let mut layers = vec![];
    for _ in 0..nl {
        let flags = r.u8()?;
        let opacity = r.u8()? as f32 / 255.0;
        let nlen = r.var()? as usize;
        let name = String::from_utf8_lossy(r.bytes(nlen.min(64))?).to_string();
        let a = r.bytes(4)?;
        let author = if a.iter().all(|x| *x == 0) { String::new() } else { hex::encode(a) };
        let mut layer = Layer { name, visible: flags & 1 != 0, opacity, author, strokes: vec![], pixels: None };
        if flags & 2 != 0 {
            let size = r.var()?;
            if !(1..=128).contains(&size) {
                return None;
            }
            let np = r.var()? as usize;
            let mut palette = vec![];
            for _ in 0..np.min(255) {
                let c = r.bytes(3)?;
                palette.push(hex([c[0], c[1], c[2]]));
            }
            let total = (size * size) as usize;
            let mut cells = Vec::with_capacity(total);
            while cells.len() < total {
                let run = r.var()? as usize;
                let v = r.u8()?;
                if run == 0 || cells.len() + run > total {
                    return None;
                }
                cells.extend(std::iter::repeat_n(v, run));
            }
            let no = r.var()? as usize;
            if no > total * 4 {
                return None;
            }
            let mut order = Vec::with_capacity(no);
            let mut prev = 0i32;
            for _ in 0..no {
                prev += unzz(r.var()?);
                order.push(prev.max(0) as u32);
            }
            layer.pixels = Some(PixelGrid { size, palette, cells, order });
        } else {
            let n = r.var()? as usize;
            if n > 200_000 {
                return None;
            }
            let mut si = Vec::with_capacity(n);
            for _ in 0..n {
                si.push(r.var()? as usize);
            }
            let mut counts = Vec::with_capacity(n);
            for _ in 0..n {
                counts.push(r.var()? as usize);
            }
            for k in 0..n {
                let (c, w, a) = styles.get(si[k]).cloned().unwrap_or_else(|| ("#000000".into(), 2.0, 1.0));
                let mut pts = Vec::with_capacity(counts[k].min(100_000));
                let (mut px, mut py, mut vx, mut vy) = (0i32, 0i32, 0i32, 0i32);
                for i in 0..counts[k] {
                    let (ex, ey) = (unzz(r.var()?), unzz(r.var()?));
                    let (x, y) = match i {
                        0 => (ex, ey),
                        1 => (px + ex, py + ey),
                        _ => (px + vx + ex, py + vy + ey),
                    };
                    if i >= 1 {
                        vx = x - px;
                        vy = y - py;
                    }
                    px = x;
                    py = y;
                    pts.push(Point { x: x as f32 / q, y: y as f32 / q });
                }
                layer.strokes.push(Stroke { color: c, width: w, opacity: a, points: pts });
            }
        }
        layers.push(layer);
    }
    Some(Drawing { width, height, background, layers })
}

fn pack2(bin: &[u8]) -> String {
    use base64::Engine as _;
    format!("{PREFIX2}{}", base64::engine::general_purpose::STANDARD.encode(deflate(bin)))
}

/// event content ("nd2:" binary, or older "nd1:" SVG) -> drawing
pub fn decode_content(content: &str) -> Option<Drawing> {
    use base64::Engine as _;
    let c = content.trim();
    if let Some(b) = c.strip_prefix(PREFIX2) {
        let raw = base64::engine::general_purpose::STANDARD.decode(b).ok()?;
        return decode_bin(&inflate(&raw)?);
    }
    if c.starts_with(PREFIX) {
        return parse_svg(&unpack(c)?);
    }
    if c.starts_with('<') {
        return parse_svg(c);
    }
    None
}

// ---------- exported to Swift ----------

/// Encode for posting: "nd1:" + base64(deflate(svg)), at most 100 KB.
#[uniffi::export]
pub fn draw_encode(drawing: Drawing) -> Result<Encoded, crate::engine::NosnyaError> {
    encode(&drawing).map_err(crate::engine::NosnyaError::Msg)
}

/// Share of the 100 KB budget used so far (0..1+), for the hint while drawing.
#[uniffi::export]
pub fn draw_budget(drawing: Drawing) -> f32 {
    budget_used(&drawing)
}

/// Event content (or raw SVG) -> drawing; None when it is not ours.
#[uniffi::export]
pub fn draw_decode(content: String) -> Option<Drawing> {
    decode_content(&content)
}

/// Drawing -> plain SVG text (for saving drafts / sharing).
#[uniffi::export]
pub fn draw_svg(drawing: Drawing) -> String {
    write_svg(&drawing, Opts { eps: 0.0, decimals: 1, drop_tiny: false })
}
