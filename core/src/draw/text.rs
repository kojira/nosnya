//! Text put into a drawing. The phone hands over the outlines of the letters; they become
//! ordinary strokes here, so the saved form stays the same and every reader shows the
//! same letters, whatever fonts it has.
//!
//! A letter is drawn like with a pen: its outline with a thin round pen, moved inwards by
//! half the pen's width so the letter does not get fatter, then the inside with a few
//! straight lines of the same pen, across or down, whichever is longer. Compared with
//! bucket rows only, this is smaller, smooth when enlarged, and can be turned. The border
//! is the same outline with a wider pen, below all letters.
//!
//! All of it is one gesture (bit 0). One point of it, inside a letter, is a bucket row
//! (bit 1): `encode` keeps the fine grid for a drawing with rows, and the shape of the
//! lines in a gesture with one, also when it has to squeeze.

use super::{simplify, Point, Stroke};
use unicode_segmentation::UnicodeSegmentation;

/// most characters in one text
pub const MAX_TEXT: usize = 100;

/// The text of the input field as it can be drawn.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct DrawTextInput {
    pub text: String,
    /// emoji were left out: they have no one-colour outline
    pub emoji: bool,
    /// characters after the first 100 were left out
    pub cut: bool,
}

/// The outline of one letter: closed contours, filled by the nonzero rule. The unit is the
/// font size, y grows downwards, and (0, 0) is the middle of the whole text.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct LetterShape {
    pub contours: Vec<Vec<Point>>,
}

#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct LetterBorder {
    /// "#rrggbb"
    pub color: String,
    /// 1 thin, 2 medium, 3 thick
    pub level: u8,
}

/// Where and how a text stands in the drawing (drawing units, radians clockwise).
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct LetterStyle {
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub angle: f32,
    /// "#rrggbb"
    pub color: String,
    pub border: Option<LetterBorder>,
}

/// Cells of a pixel layer a text fills, in the order they are painted.
#[derive(uniffi::Record, Clone, Debug, PartialEq)]
pub struct LetterCells {
    pub border: Vec<u32>,
    pub text: Vec<u32>,
}

type P = (f32, f32);

// ---------- input ----------

fn is_emoji(g: &str) -> bool {
    g.chars().any(|c| {
        matches!(c as u32,
            0x1F000..=0x1FAFF | 0xFE0F | 0x20E3 | 0xE0020..=0xE007F
            // shown as a picture without a variation selector (Emoji_Presentation)
            | 0x231A..=0x231B | 0x23E9..=0x23EC | 0x23F0 | 0x23F3 | 0x25FD..=0x25FE | 0x2614..=0x2615 | 0x2648..=0x2653
            | 0x267F | 0x2693 | 0x26A1 | 0x26AA..=0x26AB | 0x26BD..=0x26BE | 0x26C4..=0x26C5 | 0x26CE | 0x26D4 | 0x26EA
            | 0x26F2..=0x26F3 | 0x26F5 | 0x26FA | 0x26FD | 0x2705 | 0x270A..=0x270B | 0x2728 | 0x274C | 0x274E
            | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27B0 | 0x27BF | 0x2B1B..=0x2B1C | 0x2B50 | 0x2B55)
    })
}

/// What of `text` can be drawn: no emoji, at most 100 characters.
#[uniffi::export]
pub fn draw_text_input(text: String) -> DrawTextInput {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = DrawTextInput { text: String::new(), emoji: false, cut: false };
    let mut n = 0;
    for g in text.graphemes(true) {
        if is_emoji(g) {
            out.emoji = true;
        } else if n == MAX_TEXT {
            out.cut = true;
        } else {
            out.text.push_str(g);
            n += 1;
        }
    }
    out
}

/// The colour of a border nobody chose: white around dark letters, black around light ones.
#[uniffi::export]
pub fn draw_text_border_color(text: String) -> String {
    let [r, g, b] = super::rgb(&text).map(|v| v as u32);
    if r * 299 + g * 587 + b * 114 < 128_000 { "#ffffff" } else { "#000000" }.into()
}

/// How far a border reaches out of the letters, as a share of the font size.
#[uniffi::export]
pub fn draw_text_border_share(level: u8) -> f32 {
    match level {
        0 | 1 => 0.035,
        2 => 0.07,
        _ => 0.12,
    }
}

// ---------- outlines ----------

/// closed contours in drawing units, without repeated points, the inside on the left
/// (in y-down coordinates: positive area)
fn contours(l: &LetterShape, size: f32) -> Vec<Vec<P>> {
    let mut all: Vec<Vec<P>> = vec![];
    for c in &l.contours {
        let mut v: Vec<P> = vec![];
        for p in c.iter().filter(|p| p.x.is_finite() && p.y.is_finite()) {
            let q = (p.x * size, p.y * size);
            if v.last().is_none_or(|l| dist(*l, q) > 0.01) {
                v.push(q);
            }
        }
        while v.len() > 1 && dist(v[0], v[v.len() - 1]) <= 0.01 {
            v.pop();
        }
        if v.len() > 2 {
            all.push(v);
        }
    }
    // the outer contours are larger than their holes, so the sum tells the font's direction
    if all.iter().map(|c| area(c)).sum::<f32>() < 0.0 {
        all.iter_mut().for_each(|c| c.reverse());
    }
    all
}

fn dist(a: P, b: P) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}
fn area(c: &[P]) -> f32 {
    (0..c.len()).map(|i| (c[i], c[(i + 1) % c.len()])).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum::<f32>() / 2.0
}
fn direction(a: P, b: P) -> P {
    let l = dist(a, b).max(1e-6);
    ((b.0 - a.0) / l, (b.1 - a.1) / l)
}

/// The contour without the sides that are too short to be moved inwards by `by`, such as the
/// bevels and the flares of many points that fonts have at their corners: they would turn
/// around and stick out as knobs. Their neighbours are made to meet instead.
fn sharpened(c: &[P], by: f32) -> Vec<P> {
    let mut c = c.to_vec();
    let cross = |u: P, v: P| u.0 * v.1 - u.1 * v.0;
    // what moving takes off a side at a corner (it adds where the contour bends outwards)
    let loss = |u: P, v: P| cross(u, v) / (1.0 + u.0 * v.0 + u.1 * v.1).max(0.1);
    let (mut i, mut kept) = (0, 0);
    while c.len() > 3 && kept < c.len() {
        let n = c.len();
        i %= n;
        let (a, p, q, b) = (c[(i + n - 1) % n], c[i], c[(i + 1) % n], c[(i + 2) % n]);
        let (d, e, f) = (direction(a, p), direction(p, q), direction(q, b));
        if dist(p, q) < by * (loss(d, e) + loss(e, f)) && cross(d, f).abs() > 0.02 {
            let t = cross((q.0 - p.0, q.1 - p.1), f) / cross(d, f);
            // not far off, and not past the side before
            if t.abs() < by * 2.0 && t > -dist(a, p) {
                c[i] = (p.0 + d.0 * t, p.1 + d.1 * t);
                c.remove((i + 1) % n);
                kept = 0;
                continue;
            }
        }
        kept += 1;
        i += 1;
    }
    c
}

/// Every side moved inwards by `by`. Where a stem is thinner than twice that, its two
/// sides change places: the pen still draws it, at its own width.
fn inset(c: &[P], by: f32) -> Vec<P> {
    let c = &sharpened(c, by);
    let n = c.len();
    (0..n)
        .map(|i| {
            let (a, p, b) = (c[(i + n - 1) % n], c[i], c[(i + 1) % n]);
            let (d, e) = (direction(a, p), direction(p, b));
            // inside is to the left of the direction of travel (positive area, y down)
            let (m, o) = ((-d.1, d.0), (-e.1, e.0));
            let k = 1.0 + m.0 * o.0 + m.1 * o.1;
            // sharp points are not pulled in further than twice the distance
            let f = by / k.max(0.5);
            (p.0 + (m.0 + o.0) * f, p.1 + (m.1 + o.1) * f)
        })
        .collect()
}

/// A closed contour as lines to draw. Readers smooth a line of three or more points through
/// the middles of its parts, so the contour is cut wherever that would round a corner off.
fn lines(c: &[P], tolerance: f32) -> Vec<Vec<P>> {
    let n = c.len();
    let corner = |a: P, p: P, b: P| {
        let (u, v) = (((a.0 - p.0) / 2.0, (a.1 - p.1) / 2.0), ((b.0 - p.0) / 2.0, (b.1 - p.1) / 2.0));
        let chord = (u.0 - v.0).hypot(u.1 - v.1).max(1e-6);
        // half the height of the corner over the smoothed line
        (u.0 * v.1 - u.1 * v.0).abs() / chord / 2.0 > tolerance || u.0 * v.0 + u.1 * v.1 > 0.0
    };
    let sharp = |i: usize| {
        let (d, e) = (direction(c[(i + n - 1) % n], c[i]), direction(c[i], c[(i + 1) % n]));
        d.0 * e.0 + d.1 * e.1 < 0.8
    };
    let start = (0..n).find(|&i| sharp(i)).unwrap_or(0);
    let mut out = vec![];
    let mut part = vec![c[start]];
    for k in 1..=n {
        let i = (start + k) % n;
        part.push(c[i]);
        if k == n || sharp(i) {
            // simplified first: what is left has to stay true once it is smoothed
            let s = simplify(&part, |p| *p, tolerance);
            let mut piece = vec![s[0]];
            for j in 1..s.len() {
                piece.push(s[j]);
                if j + 1 == s.len() || corner(s[j - 1], s[j], s[j + 1]) {
                    out.push(std::mem::replace(&mut piece, vec![s[j]]));
                }
            }
            part = vec![c[i]];
        }
    }
    out
}

/// the parts of the line `y` inside the contours (winding above 0)
fn spans(cs: &[Vec<P>], y: f32, swap: bool) -> Vec<P> {
    let at = |p: P| if swap { (p.1, p.0) } else { p };
    let mut hits: Vec<(f32, i32)> = vec![];
    for c in cs {
        for i in 0..c.len() {
            let (a, b) = (at(c[i]), at(c[(i + 1) % c.len()]));
            if (a.1 <= y) != (b.1 <= y) {
                hits.push((a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0), if (b.1 > a.1) != swap { -1 } else { 1 }));
            }
        }
    }
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut out, mut wind) = (vec![], 0);
    for (x, w) in hits {
        let was = wind;
        wind += w;
        if was <= 0 && wind > 0 {
            out.push((x, x));
        } else if was > 0 && wind <= 0 {
            if let Some(l) = out.last_mut() {
                l.1 = x;
            }
        }
    }
    out.retain(|s| s.1 > s.0);
    out
}

fn bounds(cs: &[Vec<P>]) -> Option<(P, P)> {
    let mut it = cs.iter().flatten();
    let f = *it.next()?;
    Some(it.fold((f, f), |(lo, hi), p| ((lo.0.min(p.0), lo.1.min(p.1)), (hi.0.max(p.0), hi.1.max(p.1)))))
}

/// Straight lines that fill what the pen leaves open inside the contours it follows.
/// Any open spot is within half a pen of a point of this grid, and every grid point
/// inside gets the longer of the lines across and down through it.
fn hatch(cs: &[Vec<P>], pen: f32) -> Vec<Vec<P>> {
    let Some((lo, hi)) = bounds(cs) else { return vec![] };
    // half over each other: squeezing may move each line by a quarter of a unit, and in a
    // small picture the border would shine through between smoothed edges that only just meet
    let step = pen * 0.5;
    let (nx, ny) = (((hi.0 - lo.0) / step) as usize + 1, ((hi.1 - lo.1) / step) as usize + 1);
    let at = |i: usize, from: f32| from + (i as f32 + 0.5) * step;
    // (length, down?, line, from, to)
    let mut all: Vec<(f32, bool, usize, f32, f32)> = vec![];
    for j in 0..ny {
        all.extend(spans(cs, at(j, lo.1), false).iter().map(|s| (s.1 - s.0, false, j, s.0, s.1)));
    }
    for i in 0..nx {
        all.extend(spans(cs, at(i, lo.0), true).iter().map(|s| (s.1 - s.0, true, i, s.0, s.1)));
    }
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut done = vec![false; nx * ny];
    let mut used: Vec<(bool, usize, f32, f32)> = vec![];
    for (_, down, line, from, to) in all {
        let (o, n) = if down { (lo.1, ny) } else { (lo.0, nx) };
        let first = ((from - o) / step - 0.5).ceil().max(0.0) as usize;
        let mut new = false;
        for k in (first..n).take_while(|k| at(*k, o) <= to) {
            let cell = if down { k * nx + line } else { line * nx + k };
            new |= !std::mem::replace(&mut done[cell], true);
        }
        if new {
            used.push((down, line, from, to));
        }
    }
    // neighbours one after the other: shorter to write, and it looks like filling in
    used.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then(a.2.total_cmp(&b.2)));
    used.iter()
        .map(|&(down, line, from, to)| {
            let c = at(line, if down { lo.0 } else { lo.1 });
            if down { vec![(c, from), (c, to)] } else { vec![(from, c), (to, c)] }
        })
        .collect()
}

// ---------- pixel layers ----------

/// samples across one cell
const FINE: i32 = 4;

/// The smallest font size on a pixel layer, in cells: below it letters cannot be read.
#[uniffi::export]
pub fn draw_text_min_cells(text: String, bold: bool) -> u32 {
    (if text.is_ascii() { 8 } else { 12 }) + if bold { 4 } else { 0 }
}

/// The cells of a pixel layer the text fills: letter after letter, cells of a border (not
/// under the letters) apart. `width` and `height` are those of the drawing. The text moves by
/// up to half a cell to where its lines fall best into cells.
#[uniffi::export]
pub fn draw_text_cells(letters: Vec<LetterShape>, style: LetterStyle, width: u32, height: u32, grid: u32) -> LetterCells {
    let n = grid.clamp(1, 128) as i32;
    let side = width.min(height) as f32;
    let cell = side / n as f32;
    let (ox, oy) = ((width as f32 - side) / 2.0, (height as f32 - side) / 2.0);
    let (sin, cos) = style.angle.sin_cos();
    let scale = FINE as f32 / cell;
    let limit = ((n + 1) * FINE) as f32;
    // rows of samples inside each letter: y, from x, up to x; one cell around the grid too
    let rows: Vec<Vec<(i32, i32, i32)>> = letters
        .iter()
        .map(|l| {
            let cs: Vec<Vec<P>> = contours(l, style.size)
                .iter()
                .map(|c| c.iter().map(|p| ((style.x - ox + p.0 * cos - p.1 * sin) * scale, (style.y - oy + p.0 * sin + p.1 * cos) * scale)).collect())
                .collect();
            let Some((lo, hi)) = bounds(&cs) else { return vec![] };
            let on = |v: f32| v.clamp(-FINE as f32, limit) as i32;
            (on(lo.1.floor())..on(hi.1.ceil()))
                .flat_map(|y| spans(&cs, y as f32 + 0.5, false).into_iter().map(move |s| (y, on((s.0 - 0.5).ceil()), on((s.1 - 0.5).ceil()))))
                .collect()
        })
        .collect();
    let counts = |rows: &[(i32, i32, i32)], dx: i32, dy: i32| {
        let mut count = vec![0i32; (n * n) as usize];
        for &(y, a, b) in rows {
            let y = (y + dy).div_euclid(FINE);
            if (0..n).contains(&y) {
                for x in (a + dx..b + dx).map(|x| x.div_euclid(FINE)).filter(|x| (0..n).contains(x)) {
                    count[(y * n + x) as usize] += 1;
                }
            }
        }
        count
    };
    let all: Vec<_> = rows.iter().flatten().copied().collect();
    let half = FINE / 2;
    let (dx, dy) = (-half..half)
        .flat_map(|dy| (-half..half).map(move |dx| (dx, dy)))
        .max_by_key(|&(dx, dy)| (counts(&all, dx, dy).iter().map(|c| (c * c) as i64).sum::<i64>(), -(dx * dx + dy * dy)))
        .unwrap_or((0, 0));
    let mut full = vec![false; (n * n) as usize];
    let mut out = LetterCells { border: vec![], text: vec![] };
    for r in &rows {
        let c = counts(r, dx, dy);
        let most = FINE * FINE;
        let enough = |c: i32| c * 20 >= most * 9;
        // the corner of two bars that each fill their cells only partly
        let corner = |i: usize| {
            let (x, y) = (i as i32 % n, i as i32 / n);
            let near = |dx: i32, dy: i32| if (0..n).contains(&(x + dx)) && (0..n).contains(&(y + dy)) { c[((y + dy) * n + x + dx) as usize] } else { 0 };
            c[i] * 5 >= most
                && [(-1, -1), (-1, 1), (1, -1), (1, 1)].iter().any(|&(h, v)| {
                    let (a, b) = (near(h, 0), near(0, v));
                    enough(a) && enough(b) && c[i] * most * 10 >= a * b * 9
                })
        };
        for i in 0..c.len() {
            if (enough(c[i]) || corner(i)) && !std::mem::replace(&mut full[i], true) {
                out.text.push(i as u32);
            }
        }
    }
    if let Some(b) = &style.border {
        // at least the next cell; then also across corners; then two cells
        let reach = [1.0f32, 1.5, 2.3][(b.level.clamp(1, 3) - 1) as usize].max(style.size * draw_text_border_share(b.level) / cell);
        let r = reach as i32;
        for &i in &out.text {
            for (dy, dx) in (-r..=r).flat_map(|dy| (-r..=r).map(move |dx| (dy, dx))) {
                let (x, y) = (i as i32 % n + dx, i as i32 / n + dy);
                if (dx * dx + dy * dy) as f32 <= reach * reach && (0..n).contains(&x) && (0..n).contains(&y) && !std::mem::replace(&mut full[(y * n + x) as usize], true) {
                    out.border.push((y * n + x) as u32);
                }
            }
        }
    }
    out
}

// ---------- strokes ----------

/// widths are saved in half units
fn half(v: f32) -> f32 {
    ((v * 2.0).round() / 2.0).max(0.5)
}

/// The text as strokes of one gesture: the borders of all letters, then the letters.
/// Letters outside the drawing are left out; empty when nothing of the text is in it.
#[uniffi::export]
pub fn draw_text_strokes(letters: Vec<LetterShape>, style: LetterStyle, width: u32, height: u32) -> Vec<Stroke> {
    // thinner for its size in large letters, whose fine ends would show its round tips
    let pen = half((style.size / 40.0).min(0.8 + style.size / 150.0));
    let (sin, cos) = style.angle.sin_cos();
    let place = |p: P| Point { x: style.x + p.0 * cos - p.1 * sin, y: style.y + p.0 * sin + p.1 * cos };
    let border = style.border.as_ref().map(|b| (b.color.as_str(), pen + half(style.size * draw_text_border_share(b.level) * 2.0)));
    let reach = border.as_ref().map_or(pen, |b| b.1) / 2.0;
    let mut below = vec![];
    let mut above = vec![];
    let mut inside = None;
    for l in &letters {
        let middle: Vec<Vec<P>> = contours(l, style.size).iter().map(|c| inset(c, pen / 2.0)).collect();
        let Some((lo, hi)) = bounds(&middle) else { continue };
        let corners = [lo, (hi.0, lo.1), hi, (lo.0, hi.1)].map(place);
        let range = |f: fn(&Point) -> f32| corners.iter().map(f).fold((f32::MAX, f32::MIN), |r, v| (r.0.min(v), r.1.max(v)));
        let (xs, ys) = (range(|p| p.x), range(|p| p.y));
        if xs.1 + reach < 0.0 || ys.1 + reach < 0.0 || xs.0 - reach > width as f32 || ys.0 - reach > height as f32 {
            continue;
        }
        let outline: Vec<Vec<P>> = middle.iter().flat_map(|c| lines(c, 0.1)).collect();
        let fill = hatch(&middle, pen);
        if let Some((color, width)) = border {
            below.extend(outline.iter().map(|l| (color, width, l.iter().map(|p| place(*p)).collect::<Vec<_>>())));
        }
        if inside.is_none() {
            inside = fill.iter().max_by(|a, b| dist(a[0], a[1]).total_cmp(&dist(b[0], b[1]))).map(|l| ((l[0].0 + l[1].0) / 2.0, (l[0].1 + l[1].1) / 2.0));
        }
        above.extend(outline.iter().chain(&fill).map(|l| (style.color.as_str(), pen, l.iter().map(|p| place(*p)).collect::<Vec<_>>())));
    }
    if above.is_empty() {
        return vec![];
    }
    let mark = inside.map(place).unwrap_or_else(|| above[0].2[0].clone());
    let mut out: Vec<Stroke> = below
        .into_iter()
        .chain(above)
        .map(|(color, width, points)| Stroke { paint: 1, color: color.into(), width, opacity: 1.0, points })
        .collect();
    out[0].paint = 0;
    out.push(Stroke { paint: 3, color: style.color.clone(), width: 1.0, opacity: 1.0, points: vec![Point { x: mark.x.floor() + 0.5, y: mark.y.floor() + 0.5 }] });
    out
}

#[cfg(test)]
mod tests {
    use super::super::{decode_content, encode, encode_bin, decode_bin, Drawing, Layer, LEVELS};
    use super::*;

    fn ring(x: f32, y: f32, r: f32, back: bool) -> Vec<Point> {
        (0..24).map(|i| (if back { -i } else { i }) as f32 * std::f32::consts::TAU / 24.0).map(|a| Point { x: x + a.cos() * r, y: y + a.sin() * r }).collect()
    }
    fn rect(x0: f32, y0: f32, x1: f32, y1: f32, back: bool) -> Vec<Point> {
        let mut v: Vec<Point> = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| Point { x, y }).to_vec();
        if back { v.reverse() }
        v
    }
    /// 口
    fn mouth(dx: f32, dy: f32) -> LetterShape {
        LetterShape { contours: vec![rect(dx - 0.4, dy - 0.4, dx + 0.4, dy + 0.4, false), rect(dx - 0.3, dy - 0.3, dx + 0.3, dy + 0.3, true)] }
    }
    /// 回
    fn turn() -> LetterShape {
        let mut l = mouth(0.0, 0.0);
        l.contours.extend([rect(-0.2, -0.2, 0.2, 0.2, false), rect(-0.1, -0.1, 0.1, 0.1, true)]);
        l
    }
    fn style(size: f32, angle: f32, border: u8) -> LetterStyle {
        LetterStyle { x: 400.0, y: 400.0, size, angle, color: "#222222".into(), border: (border > 0).then(|| LetterBorder { color: "#ffffff".into(), level: border }) }
    }
    fn drawing(strokes: Vec<Stroke>) -> Drawing {
        let layer = Layer { name: String::new(), visible: true, opacity: 1.0, author: String::new(), strokes, pixels: None };
        Drawing { width: 800, height: 800, background: "#ffffff".into(), layers: vec![layer] }
    }
    /// the colour at a point of the finished strokes
    fn at(strokes: &[Stroke], x: f32, y: f32) -> Option<&str> {
        let hit = |s: &&Stroke| {
            let p: Vec<P> = s.points.iter().map(|p| (p.x, p.y)).collect();
            if s.paint & 2 != 0 { return y >= p[0].1 - 0.5 && y < p[0].1 + 0.5 && x >= p[0].0 - 0.5 && x < p[p.len() - 1].0 + 0.5 }
            p.windows(2).any(|w| super::super::seg_dist((x, y), w[0], w[1]) <= s.width / 2.0)
        };
        strokes.iter().rev().find(hit).map(|s| s.color.as_str())
    }
    /// is the letter painted where its outline says, but for `edge` units at the edge (the round pen takes a little off corners)
    fn same_shape(strokes: &[Stroke], l: &LetterShape, s: &LetterStyle, edge: f32) {
        let cs = contours(l, s.size);
        let side = |p: P| cs.iter().flat_map(|c| (0..c.len()).map(move |i| super::super::seg_dist(p, c[i], c[(i + 1) % c.len()]))).fold(f32::MAX, f32::min);
        let half = s.size as i32 * 6 / 10;
        for (i, j) in (-half..half).step_by(1).flat_map(|i| (-half..half).map(move |j| (i, j))) {
            let p = (i as f32 + 0.37, j as f32 + 0.37);
            if side(p) <= edge { continue }
            let inside = spans(&cs, p.1, false).iter().any(|s| p.0 > s.0 && p.0 < s.1);
            let (sin, cos) = s.angle.sin_cos();
            let (x, y) = (s.x + p.0 * cos - p.1 * sin, s.y + p.0 * sin + p.1 * cos);
            assert_eq!(at(strokes, x, y) == Some(&s.color), inside, "at {p:?}, size {}", s.size);
        }
    }

    #[test]
    fn letters_keep_their_holes_and_their_width() {
        // a counterclockwise font too
        let mut other = turn();
        other.contours.iter_mut().for_each(|c| c.reverse());
        for l in [mouth(0.0, 0.0), turn(), other, LetterShape { contours: vec![ring(0.0, 0.0, 0.4, false), ring(0.0, 0.0, 0.3, true)] }] {
            for size in [24.0, 48.0, 160.0] {
                for angle in [0.0, 0.6] {
                    for border in [0, 2] {
                        let s = style(size, angle, border);
                        same_shape(&draw_text_strokes(vec![l.clone()], s.clone(), 800, 800), &l, &s, 0.3 + size / 150.0);
                    }
                }
            }
        }
    }

    #[test]
    fn letters_survive_every_squeeze() {
        let l = turn();
        let s = style(48.0, 0.3, 1);
        // an ordinary line before and after
        let line = Stroke { paint: 0, color: "#e94560".into(), width: 2.0, opacity: 1.0, points: vec![Point { x: 1.0, y: 1.0 }, Point { x: 1.2, y: 1.2 }] };
        let strokes = draw_text_strokes(vec![l.clone()], s.clone(), 800, 800);
        let all: Vec<Stroke> = [line.clone()].into_iter().chain(strokes.clone()).chain([line]).collect();
        let d = drawing(all);
        for o in LEVELS {
            let back = decode_bin(&encode_bin(&d, o)).unwrap();
            let text: Vec<Stroke> = back.layers[0].strokes.iter().filter(|s| s.color != "#e94560").cloned().collect();
            assert_eq!(text.len(), strokes.len(), "no line of a letter is dropped");
            assert!(text.iter().skip(1).all(|s| s.paint & 1 == 1) && text[0].paint == 0, "still one gesture");
            same_shape(&text, &l, &s, 0.8);
        }
        let back = decode_content(&encode(&d).unwrap().content).unwrap();
        assert_eq!(back.layers[0].strokes.len(), d.layers[0].strokes.len());
    }

    #[test]
    fn bevelled_corners_get_no_knobs() {
        let b = 0.01;
        let square = vec![(-0.4 + b, -0.4), (0.4 - b, -0.4), (0.4, -0.4 + b), (0.4, 0.4 - b), (0.4 - b, 0.4), (-0.4 + b, 0.4), (-0.4, 0.4 - b), (-0.4, -0.4 + b)];
        let l = LetterShape { contours: vec![square.into_iter().map(|(x, y)| Point { x, y }).collect()] };
        for s in draw_text_strokes(vec![l], style(200.0, 0.0, 0), 800, 800).iter().filter(|s| s.paint < 2) {
            for p in &s.points {
                assert!((p.x - 400.0).abs() + s.width / 2.0 < 80.2 && (p.y - 400.0).abs() + s.width / 2.0 < 80.2, "{p:?}");
            }
        }
    }

    /// the corners of many fonts flare out in a curve of many points
    #[test]
    fn flared_corners_get_no_knobs() {
        let side = |i: i32| (i as f32 / 20.0 - 1.0) * 0.4;
        let out = |t: f32| 0.4 + 0.008 * (t / 0.4).powi(4);
        let mut c: Vec<(f32, f32)> = vec![];
        c.extend((0..40).map(side).map(|t| (t, -out(t))));
        c.extend((0..40).map(side).map(|t| (out(t), t)));
        c.extend((0..40).map(side).map(|t| (-t, out(t))));
        c.extend((0..40).map(side).map(|t| (-out(t), -t)));
        let l = LetterShape { contours: vec![c.into_iter().map(|(x, y)| Point { x, y }).collect()] };
        for s in draw_text_strokes(vec![l], style(240.0, 0.0, 0), 800, 800).iter().filter(|s| s.paint < 2) {
            for p in &s.points {
                let (x, y) = ((p.x - 400.0).abs(), (p.y - 400.0).abs());
                let reach = x.max(y) + s.width / 2.0;
                assert!(reach < out(x.min(y) / 240.0) * 240.0 + 0.4, "{p:?} {reach}");
            }
        }
    }

    #[test]
    fn small_dots_stay() {
        // ゛ of a small letter
        let l = LetterShape { contours: vec![rect(0.3, -0.4, 0.34, -0.3, false), rect(0.4, -0.4, 0.44, -0.3, false)] };
        let s = style(12.0, 0.0, 0);
        let d = drawing(draw_text_strokes(vec![l], s, 800, 800));
        for o in LEVELS {
            let back = decode_bin(&encode_bin(&d, o)).unwrap();
            for x in [0.32, 0.42] {
                assert!(at(&back.layers[0].strokes, 400.0 + x * 12.0, 400.0 - 0.35 * 12.0).is_some());
            }
        }
    }

    #[test]
    fn borders_come_first_and_only_outside() {
        let letters = vec![mouth(-0.5, 0.0), mouth(0.5, 0.0)];
        for level in 1..=3 {
            let s = style(100.0, 0.0, level);
            let strokes = draw_text_strokes(letters.clone(), s, 800, 800);
            let first = strokes.iter().position(|s| s.color == "#222222").unwrap();
            assert!(strokes[..first].iter().all(|s| s.color == "#ffffff"));
            assert!(strokes[first..].iter().all(|s| s.color == "#222222"), "no border covers a letter before it");
            assert_eq!(strokes.iter().filter(|s| s.paint & 1 == 0).count(), 1);
            let reach = draw_text_border_share(level) * 100.0;
            // left of the first letter; 310 is its edge
            assert_eq!(at(&strokes, 310.0 - reach + 0.5, 400.0), Some("#ffffff"));
            assert_eq!(at(&strokes, 310.0 - reach - 0.5, 400.0), None);
            assert_eq!(at(&strokes, 310.5, 400.0), Some("#222222"), "the letter keeps its width");
            // a round corner, no spike
            assert_eq!(at(&strokes, 310.0 - reach * 0.9, 360.0 - reach * 0.9), None);
        }
    }

    #[test]
    fn text_outside_or_blank() {
        let out = LetterStyle { x: -100.0, ..style(48.0, 0.0, 3) };
        assert!(draw_text_strokes(vec![mouth(0.0, 0.0)], out.clone(), 800, 800).is_empty());
        // one letter out, one in
        let part = draw_text_strokes(vec![mouth(0.0, 0.0), mouth(3.0, 0.0)], out.clone(), 800, 800);
        assert_eq!(part.iter().filter(|s| s.paint & 2 != 0).count(), 1);
        assert!(part.iter().flat_map(|s| &s.points).all(|p| p.x > 0.0));
        assert!(draw_text_strokes(vec![], style(48.0, 0.0, 0), 800, 800).is_empty());
        assert!(draw_text_strokes(vec![LetterShape { contours: vec![] }], style(48.0, 0.0, 0), 800, 800).is_empty());
        let cells = draw_text_cells(vec![mouth(0.0, 0.0)], out, 800, 800, 32);
        assert!(cells.text.is_empty() && cells.border.is_empty());
    }

    #[test]
    fn cells_of_a_pixel_layer() {
        // 口, 10 cells high on a 32 grid, over whole cells
        let s = LetterStyle { x: 400.0, y: 400.0, ..style(250.0, 0.0, 1) };
        let c = draw_text_cells(vec![mouth(0.0, 0.0)], s.clone(), 800, 800, 32);
        assert_eq!(c.text.len(), 8 * 8 - 6 * 6);
        // next to every side, in and out, without the corners
        assert_eq!(c.border.len(), 8 * 4 + 6 * 4 - 4);
        assert!(c.border.iter().all(|i| !c.text.contains(i)));
        let wide = draw_text_cells(vec![mouth(0.0, 0.0)], LetterStyle { border: Some(LetterBorder { color: "#ffffff".into(), level: 3 }), ..s.clone() }, 800, 800, 32);
        assert!(wide.border.len() > c.border.len());
        // a little off the cells it falls into them all the same
        let off = draw_text_cells(vec![mouth(0.0, 0.0)], LetterStyle { x: 408.0, y: 391.0, border: None, ..s.clone() }, 800, 800, 32);
        assert_eq!(off.text, c.text);
        // the second letter after the first, each cell once; a drawing that is not square
        let two = draw_text_cells(vec![mouth(-0.4, 0.0), mouth(0.4, 0.0)], style(250.0, 0.0, 0), 1000, 800, 32);
        assert_eq!(two.text.iter().collect::<std::collections::HashSet<_>>().len(), two.text.len());
        assert!(two.text[0] % 32 < 16 && two.text[two.text.len() - 1] % 32 >= 16);
    }

    #[test]
    fn input_without_emoji_and_not_too_long() {
        let t = draw_text_input("猫😀と👨‍👩‍👧1️⃣犬❤️\r\n🇯🇵か\u{3099}".into());
        assert_eq!(t, DrawTextInput { text: "猫と犬\nか\u{3099}".into(), emoji: true, cut: false });
        let t = draw_text_input("が".repeat(101));
        assert_eq!((t.text.chars().count(), t.emoji, t.cut), (100, false, true));
        assert_eq!(draw_text_input("Ab 1#*©→☆".into()).text, "Ab 1#*©→☆");
        assert_eq!(draw_text_border_color("#222222".into()), "#ffffff");
        assert_eq!(draw_text_border_color("#ffe066".into()), "#000000");
    }
}
