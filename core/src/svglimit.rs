//! What an SVG costs, estimated before it is converted and before it is drawn,
//! so that a small file cannot take a lot of memory or time.

use resvg::tiny_skia::{self, PathSegment, Point, Transform};
use resvg::usvg::{self, roxmltree};
use roxmltree::{Document, Node, NodeId};
use std::cell::Cell;
use std::collections::HashMap;

/// XML nodes in the file (white space between elements counts too).
const MAX_XML_NODES: u32 = 30_000;
/// Elements once every reference is followed.
const MAX_ELEMENTS: u64 = 15_000;
/// Bytes of attributes once every reference is followed.
const MAX_BYTES: u64 = 5 << 19;
/// Nesting, references included (deeper files overflow the stack of a worker thread).
const MAX_DEPTH: u32 = 40;
/// Steps to match the style sheet to the elements.
const MAX_CSS_STEPS: u32 = 1_000_000;
/// Longest value of a property that every element below reads again.
const MAX_PROPERTY: usize = 256;

/// Memory (bytes) and time (as measured on a Mac) one image may take.
#[derive(Clone, Copy)]
pub struct Limits {
    pub memory: f64,
    pub nanos: f64,
}

/// The parsed file, or None when it is not XML or would be too expensive to
/// parse. Limits that do not need the parsed file are checked first.
pub fn parse(text: &str) -> Option<Document<'_>> {
    let (mut attrs, mut squares) = (0, 0);
    for tag in text.split('<') {
        let n = tag.bytes().filter(|b| *b == b'=').count();
        attrs += n;
        squares += n * n; // names are compared with each other
    }
    // the parser reserves room for one node per tag
    if text.matches('<').count() > 40_000 || attrs > 100_000 || squares > 2_000_000 || text.matches("xmlns").count() > 1000 {
        return None;
    }
    // entities: plain text only (as drawing apps write them), little of it in total
    let mut longest = 0;
    for e in text.split("<!ENTITY").skip(1) {
        let start = e.find(['"', '\''])?;
        let value = e[start + 1..].split(e.as_bytes()[start] as char).next()?;
        if value.contains(['<', '&', '%']) {
            return None;
        }
        longest = longest.max(value.len());
    }
    if longest * text.bytes().filter(|b| *b == b'&').count() > 256 * 1024 {
        return None;
    }
    let opt = roxmltree::ParsingOptions { allow_dtd: true, nodes_limit: MAX_XML_NODES, ..Default::default() };
    Document::parse_with_options(text, opt).ok()
}

#[derive(Clone, Copy, Default)]
struct Cost {
    elements: u64,
    bytes: u64,
    depth: u32,
}

impl Cost {
    fn add(&mut self, c: Cost, times: u64) -> Option<()> {
        self.elements = self.elements.saturating_add(c.elements.saturating_mul(times));
        self.bytes = self.bytes.saturating_add(c.bytes.saturating_mul(times));
        self.depth = self.depth.max(c.depth + 1);
        (self.elements <= MAX_ELEMENTS && self.bytes <= MAX_BYTES && self.depth <= MAX_DEPTH).then_some(())
    }
}

/// How often a reference is followed.
#[derive(Clone, Copy, PartialEq)]
enum Times {
    Once,
    /// by every shape below (fill, stroke, markers)
    PerShape,
    /// at every point of every shape below
    PerPoint,
}

struct Scan<'a, 'i> {
    ids: HashMap<&'a str, Vec<Node<'a, 'i>>>,
    css: simplecss::StyleSheet<'a>,
    steps: Cell<u32>,
    /// None while an element is being counted: meeting it again is a cycle
    done: HashMap<NodeId, Option<Cost>>,
    /// strokes have to be outlined to know their size
    outlines: bool,
}

/// Memory (bytes) the converted file takes, or None when following its
/// references gives too much, or never ends.
pub fn converted_size(doc: &Document) -> Option<f64> {
    let css: String = doc.descendants().filter(|n| n.has_tag_name("style")).flat_map(|n| n.children()).filter_map(|n| n.text()).collect();
    // every selector of a list gets its own copy of the declarations
    let count = |c: u8| css.bytes().filter(|b| *b == c).count();
    if (count(b',') + 1) * count(b':') > 100_000 {
        return None;
    }
    if css_steps(&css) > MAX_CSS_STEPS as usize {
        return None;
    }
    let mut ids: HashMap<&str, Vec<Node>> = HashMap::new();
    for n in doc.descendants() {
        if let Some(id) = n.attribute("id") {
            ids.entry(id).or_default().push(n);
        }
    }
    let mut scan = Scan { ids, css: simplecss::StyleSheet::parse(&css), steps: Cell::new(0), done: HashMap::new(), outlines: has_turned_strokes(doc) };
    let c = scan.element(doc.root_element(), 0)?;
    Some(c.elements as f64 * 1000.0 + c.bytes as f64 * 5.0)
}

/// Steps to parse a style: at the end of every part and number the parser goes
/// through all the text before it again. Embedded data (fonts) is one part.
fn css_steps(css: &str) -> usize {
    let mut parts = 0;
    for (i, text) in css.split("url(").enumerate() {
        let text = if i == 0 { text } else { text.split_once(')').map_or("", |t| t.1) };
        let b = text.as_bytes();
        parts += b.iter().filter(|c| b"{}:;,!".contains(c)).count();
        parts += b.windows(2).filter(|w| w[0].is_ascii_digit() && !w[1].is_ascii_digit()).count();
    }
    parts.saturating_mul(css.len()) / 40
}

/// Whether the file has strokes, and anything rotated or skewed.
fn has_turned_strokes(doc: &Document) -> bool {
    let text = doc.input_text();
    let turned = ["rotate", "skew", "matrix"].iter().any(|t| text.contains(t));
    turned
        && text.split("stroke").skip(1).any(|v| {
            let v = v.trim_start_matches([' ', ':', '=', '"', '\'']);
            !v.starts_with('-') && !v.starts_with("none")
        })
}

impl<'a, 'i> Scan<'a, 'i> {
    fn step(&self, n: usize) -> Option<()> {
        self.steps.set(self.steps.get().saturating_add(n as u32));
        (self.steps.get() <= MAX_CSS_STEPS).then_some(())
    }

    fn element(&mut self, node: Node<'a, 'i>, depth: u32) -> Option<Cost> {
        if depth > MAX_DEPTH {
            return None;
        }
        if let Some(c) = self.done.get(&node.id()) {
            return *c;
        }
        self.done.insert(node.id(), None);
        let tag = node.tag_name().name();
        let before = self.steps.get();
        let mut refs: Vec<(String, Times)> = Vec::new();
        let mut cost = Cost { elements: 1, ..Default::default() };
        let mut dashes = 0;
        for a in node.attributes() {
            let v = a.value();
            cost.bytes += v.len() as u64;
            match a.name() {
                // an arc becomes several curves
                "d" if self.outlines => cost.bytes += v.len() as u64 * 8,
                "d" if v.contains(['a', 'A']) => cost.bytes += v.len() as u64 * 4,
                "d" | "points" => {}
                "href" if tag != "a" => refs.extend(v.trim().strip_prefix('#').map(|id| (id.to_string(), Times::Once))),
                "style" => {
                    self.step(css_steps(v))?;
                    for d in simplecss::DeclarationTokenizer::from(v) {
                        property(d.name, d.value, &mut refs, &mut dashes)?;
                    }
                }
                name => property(name, v, &mut refs, &mut dashes)?,
            }
        }
        for rule in &self.css.rules {
            if rule.selector.matches(&Matched(node, &self.steps)) {
                self.step(rule.declarations.len() * 4)?;
                for d in &rule.declarations {
                    cost.bytes += d.value.len() as u64;
                    property(d.name, d.value, &mut refs, &mut dashes)?;
                }
            }
        }
        let steps = self.steps.get();
        if steps > MAX_CSS_STEPS {
            return None;
        }
        cost.elements += (steps - before) as u64 / 64;
        for child in node.children().filter(|n| n.is_element()) {
            let c = self.element(child, depth + 1)?;
            cost.add(c, 1)?;
        }
        // what is referred to once is below this element too, so it comes first
        refs.sort_by_key(|(_, times)| *times != Times::Once);
        let mut below = None;
        for (id, times) in refs {
            let times = match times {
                Times::Once => 1,
                Times::PerShape => below.get_or_insert(cost).elements,
                Times::PerPoint => {
                    let below = below.get_or_insert(cost);
                    below.elements + below.bytes / 2
                }
            };
            for target in self.ids.get(id.as_str()).cloned().unwrap_or_default() {
                let c = self.element(target, depth + 1)?;
                cost.add(c, times)?;
            }
        }
        // every shape below reads the dashes again
        cost.add(Cost { bytes: dashes * 8, ..Default::default() }, cost.elements)?;
        if matches!(tag, "linearGradient" | "radialGradient") {
            cost.elements = 1 + cost.elements / 16; // stops are small
        }
        self.done.insert(node.id(), Some(cost));
        Some(cost)
    }
}

/// Collects what a property refers to; None when its value is far too long.
fn property(name: &str, value: &str, refs: &mut Vec<(String, Times)>, dashes: &mut u64) -> Option<()> {
    const READ_AGAIN: [&str; 14] = [
        "fill", "stroke", "color", "clip-path", "mask", "marker", "marker-start", "marker-mid", "marker-end", "filter", "font-size", "opacity",
        "stop-color", "flood-color",
    ];
    if value.len() > MAX_PROPERTY && READ_AGAIN.contains(&name) {
        return None;
    }
    if name == "stroke-dasharray" {
        *dashes = value.len() as u64;
    }
    let times = match name {
        "fill" | "stroke" | "marker-start" | "marker-end" => Times::PerShape,
        "marker" | "marker-mid" => Times::PerPoint,
        _ => Times::Once,
    };
    for u in value.split("url(").skip(1) {
        let id = u.split(')').next()?.trim_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'');
        refs.extend(id.strip_prefix('#').map(|id| (id.to_string(), times)));
    }
    Some(())
}

/// An element for the style sheet, counting the steps; past the limit nothing
/// matches any more, so the search ends.
struct Matched<'s, 'a, 'i>(Node<'a, 'i>, &'s Cell<u32>);

impl simplecss::Element for Matched<'_, '_, '_> {
    fn parent_element(&self) -> Option<Self> {
        (self.1.get() <= MAX_CSS_STEPS).then(|| self.0.parent_element().map(|n| Matched(n, self.1)))?
    }
    fn prev_sibling_element(&self) -> Option<Self> {
        self.1.set(self.1.get() + 1);
        self.0.prev_sibling_element().map(|n| Matched(n, self.1))
    }
    fn has_local_name(&self, name: &str) -> bool {
        self.1.set(self.1.get() + 1);
        self.1.get() <= MAX_CSS_STEPS && self.0.tag_name().name() == name
    }
    fn attribute_matches(&self, name: &str, op: simplecss::AttributeOperator) -> bool {
        self.1.set(self.1.get() + 1);
        self.1.get() <= MAX_CSS_STEPS && self.0.attribute(name).is_some_and(|v| op.matches(v))
    }
    fn pseudo_class_matches(&self, class: simplecss::PseudoClass) -> bool {
        matches!(class, simplecss::PseudoClass::FirstChild) && self.prev_sibling_element().is_none()
    }
}

/// The parts of a picture that is drawn in `n` x `n` parts: x, y, width, height.
pub fn parts(width: u32, height: u32, n: u32) -> impl Iterator<Item = (u32, u32, u32, u32)> {
    let (w, h) = (width.div_ceil(n), height.div_ceil(n));
    let xs = move |y| (0..width).step_by(w as usize).map(move |x| (x, y, w.min(width - x), h.min(height - y)));
    (0..height).step_by(h as usize).flat_map(xs)
}

pub enum Fit {
    Yes,
    TooMuchMemory,
    TooSlow,
}

/// Whether drawing `tree` at this size, in `n` x `n` parts, stays within the
/// limits. `used` is the memory already taken by the tree. Follows the same
/// steps as resvg.
pub fn can_draw(tree: &usvg::Tree, scale: f32, (width, height): (u32, u32), n: u32, used: f64, limits: Limits) -> Fit {
    let whole = used + width as f64 * height as f64 * 4.0;
    let mut d = Drawing { limits, parts: n > 1, nanos: 0.0, meet: Meet::default() };
    for (x, y, w, h) in parts(width, height, n) {
        let (fw, fh) = (w as f32, h as f32);
        let canvas = Canvas { width: fw, height: fh, filters: [-2.0 * fw, -2.0 * fh, 3.0 * fw, 3.0 * fh], reach: 0.0 };
        let ts = Transform::from_scale(scale, scale).post_translate(-(x as f32), -(y as f32));
        let own = if n > 1 { w as f64 * h as f64 * 4.0 } else { 0.0 };
        match d.children(tree.root(), ts, canvas) {
            Some(m) if m + own + whole <= limits.memory => {}
            _ if d.nanos > limits.nanos => return Fit::TooSlow,
            _ => return Fit::TooMuchMemory,
        }
    }
    Fit::Yes
}

/// What is being drawn on.
#[derive(Clone, Copy)]
struct Canvas {
    width: f32,
    height: f32,
    /// left, top, right, bottom of the area filters may work on
    filters: [f32; 4],
    /// how far outside itself a pixel is still used, by the filters around
    reach: f32,
}

impl Canvas {
    fn pixels(&self) -> f64 {
        self.width as f64 * self.height as f64
    }

    /// Width and height of the part of `b`, grown by `by`, that is on the canvas.
    fn overlap(&self, b: tiny_skia::Rect, by: f32) -> (f64, f64) {
        let w = (b.right() + by).min(self.width) - (b.left() - by).max(0.0);
        let h = (b.bottom() + by).min(self.height) - (b.top() - by).max(0.0);
        if w > 0.0 && h > 0.0 { (w as f64, h as f64) } else { (0.0, 0.0) }
    }
}

struct Drawing {
    limits: Limits,
    /// not the whole picture at once
    parts: bool,
    nanos: f64,
    meet: Meet,
}

/// Counts the lines that may cross: those that share a cell of a coarse grid.
#[derive(Default)]
struct Meet {
    columns: usize,
    rows: usize,
    cell: (f32, f32),
    /// for every cell, the lines that start in it, and one row below their end
    cells: Vec<(u32, u32)>,
}

impl Meet {
    fn clear(&mut self, lines: usize, width: f32, height: f32) {
        self.columns = (lines / 8).isqrt().clamp(1, 32);
        self.rows = (lines / self.columns).clamp(1, 512);
        self.cell = (width / self.columns as f32, height / self.rows as f32);
        self.cells.clear();
        self.cells.resize(self.columns * (self.rows + 1), (0, 0));
    }

    fn add(&mut self, a: (f32, f32), b: (f32, f32)) {
        let column = |x: f32| ((x / self.cell.0) as usize).min(self.columns - 1);
        let row = |y: f32| ((y / self.cell.1) as usize).min(self.rows - 1);
        let (top, end) = (row(a.1.min(b.1)), row(a.1.max(b.1)) + 1);
        for c in column(a.0.min(b.0))..=column(a.0.max(b.0)) {
            self.cells[top * self.columns + c].0 += 1;
            self.cells[end * self.columns + c].1 += 1;
        }
    }

    fn pairs(&self) -> f64 {
        let mut pairs = 0.0;
        for c in 0..self.columns {
            let mut here = 0;
            for (start, end) in self.cells.iter().skip(c).step_by(self.columns) {
                here = here + start - end;
                pairs += *start as f64 * here as f64;
            }
        }
        pairs
    }
}

/// Every function returns the memory needed at once on top of what the caller
/// holds, or None when over a limit.
impl Drawing {
    fn spend(&mut self, nanos: f64) -> Option<()> {
        self.nanos += nanos;
        (self.nanos <= self.limits.nanos).then_some(())
    }

    fn children(&mut self, g: &usvg::Group, ts: Transform, canvas: Canvas) -> Option<f64> {
        let mut peak = 0f64;
        for n in g.children() {
            self.spend(100.0)?;
            peak = peak.max(match n {
                usvg::Node::Group(g) => self.group(g, ts, canvas)?,
                usvg::Node::Path(p) => self.path(p, ts, canvas)?,
                _ => 0.0, // no images, no fonts
            });
        }
        Some(peak)
    }

    fn group(&mut self, g: &usvg::Group, ts: Transform, canvas: Canvas) -> Option<f64> {
        let mut ts = ts.pre_concat(g.transform());
        if !g.should_isolate() {
            return self.children(g, ts, canvas);
        }
        // the area that is kept, and the one filters may work on
        let mut area = [0.0, 0.0, canvas.width, canvas.height];
        let mut filters = canvas.filters;
        let filtered = !g.filters().is_empty();
        if filtered {
            // filters work on the group before it is turned
            let (sx, sy) = (ts.sx.hypot(ts.ky), ts.kx.hypot(ts.sy));
            let turn = Transform::from_row(ts.sx / sx, ts.ky / sx, ts.kx / sy, ts.sy / sy, 0.0, 0.0);
            let Some(back) = turn.invert() else { return Some(0.0) };
            ts = back.pre_concat(ts);
            let [l, t, r, b] = filters;
            let Some(turned) = tiny_skia::Rect::from_ltrb(l, t, r, b).and_then(|r| r.transform(back)) else { return Some(0.0) };
            filters = [turned.left().floor(), turned.top().floor(), turned.right().ceil(), turned.bottom().ceil()];
            area = filters;
        }
        let Some(b) = g.layer_bounding_box().and_then(|b| b.transform(ts)) else { return Some(0.0) };
        let by = if filtered { 1.0 } else { 3.0 };
        let (left, top) = ((b.left().floor() - by).max(area[0]), (b.top().floor() - by).max(area[1]));
        let (right, bottom) = ((b.right().ceil() + by).min(area[2]), (b.bottom().ceil() + by).min(area[3]));
        if left >= right || top >= bottom {
            return Some(0.0);
        }
        let mut layer = Canvas {
            width: right - left,
            height: bottom - top,
            filters: [filters[0] - left, filters[1] - top, filters[2] - left, filters[3] - top],
            reach: canvas.reach,
        };
        let ts = ts.post_translate(-left, -top);
        if filtered {
            layer.reach += g.filters().iter().map(|f| reach(f, ts)).sum::<f32>();
            // a part must show the same as the whole: what is cut off may not matter
            let cut = b.left() < area[0] || b.top() < area[1] || b.right() > area[2] || b.bottom() > area[3];
            let room = (canvas.filters[2] - canvas.filters[0]).min(canvas.filters[3] - canvas.filters[1]) * 0.4;
            if self.parts && cut && layer.reach > room {
                return None;
            }
        }
        let pixels = layer.pixels();
        // only what is on the canvas is copied there
        self.spend(5000.0 + pixels + pixels.min(canvas.pixels() * 1.5) * 5.5)?;
        self.room(pixels * 4.0)?;
        let mut peak = self.children(g, ts, layer)?;
        for f in g.filters() {
            peak = peak.max(self.filter(f, ts, layer)?);
        }
        if let Some(c) = g.clip_path() {
            peak = peak.max(self.clip(c, ts, layer)?);
        }
        if let Some(m) = g.mask() {
            peak = peak.max(self.mask(m, ts, layer)?);
        }
        self.room(pixels * 4.0 + peak)
    }

    fn room(&self, bytes: f64) -> Option<f64> {
        (bytes <= self.limits.memory).then_some(bytes)
    }

    fn mask(&mut self, m: &usvg::Mask, ts: Transform, layer: Canvas) -> Option<f64> {
        let pixels = layer.pixels();
        self.spend(1000.0 + pixels * 11.0)?;
        let mut peak = self.children(m.root(), ts, layer)?;
        if let Some(m) = m.mask() {
            peak = peak.max(self.mask(m, ts, layer)?);
        }
        self.room(pixels * 5.0 + peak)
    }

    fn clip(&mut self, c: &usvg::ClipPath, ts: Transform, layer: Canvas) -> Option<f64> {
        let pixels = layer.pixels();
        self.spend(5000.0 + pixels * 7.0)?;
        let mut peak = self.children(c.root(), ts.pre_concat(c.transform()), layer)?;
        if let Some(c) = c.clip_path() {
            peak = peak.max(self.clip(c, ts, layer)?);
        }
        self.room(pixels * 5.0 + peak)
    }

    fn filter(&mut self, f: &usvg::filter::Filter, ts: Transform, layer: Canvas) -> Option<f64> {
        use filtra_types::{ColorInterpolation, Input, Primitive};
        let pixels = layer.pixels();
        let nodes = f.nodes();
        // a result is kept until the last step that reads it
        let mut last: Vec<usize> = (0..nodes.len()).collect();
        for (i, n) in nodes.iter().enumerate() {
            for input in &n.inputs {
                if let Input::Result(r) = input {
                    last[*r] = i;
                }
            }
        }
        self.spend(20_000.0)?;
        let mut ends = vec![0usize; nodes.len() + 1];
        // the source and results are converted when a step works in the other color space
        let linear = |n: &filtra_types::Node<usvg::Group>| n.color_interpolation == ColorInterpolation::LinearRgb;
        let some_linear = nodes.iter().any(linear);
        let mixed = some_linear && nodes.iter().any(|n| !linear(n) || matches!(n.primitive, Primitive::Flood(_) | Primitive::Image(_)));
        let alpha = nodes.iter().any(|n| n.inputs.contains(&Input::SourceAlpha));
        let sources = (some_linear as u8 + alpha as u8 * if some_linear { 2 } else { 1 }) as f64;
        let (mut kept, mut most, mut peak) = (0usize, 0f64, 0f64);
        for (i, n) in nodes.iter().enumerate() {
            kept += 1;
            // room to work in, in results
            let work = match n.primitive {
                Primitive::DropShadow(_) => 2.2,
                Primitive::Morphology(_) => 2.2,
                Primitive::GaussianBlur(_) => 0.8,
                _ => 0.1,
            };
            most = most.max(kept as f64 * if mixed { 2.0 } else { 1.0 } + sources + work);
            ends[last[i]] += 1;
            kept -= ends[i];
            let per_pixel = match &n.primitive {
                Primitive::ConvolveMatrix(m) => 4.0 + m.kernel.len() as f64 * 0.7,
                Primitive::Turbulence(t) => 3.0 + t.num_octaves.clamp(0, 24) as f64 * 4.5,
                Primitive::SpecularLighting(_) => 26.0,
                Primitive::DropShadow(_) => 11.0,
                Primitive::Morphology(_) | Primitive::DiffuseLighting(_) | Primitive::DisplacementMap(_) => 9.0,
                Primitive::Merge(_) => 2.0 + n.inputs.len() as f64,
                Primitive::Image(g) => {
                    peak = peak.max(self.children(g, ts, layer)?);
                    3.0
                }
                Primitive::GaussianBlur(_) => 5.0,
                Primitive::Flood(_) | Primitive::Offset(_) => 2.0,
                _ => 7.0,
            };
            self.spend(1000.0 + pixels * per_pixel)?;
        }
        self.room(most * pixels * 4.0 + peak)
    }

    fn path(&mut self, p: &usvg::Path, ts: Transform, canvas: Canvas) -> Option<f64> {
        if !p.is_visible() {
            return Some(0.0);
        }
        // lines, their length, and how many pixel rows they cross
        let (mut n, mut length, mut rows) = (0f64, 0f64, 0f64);
        let (mut at, mut start) = (Point::zero(), Point::zero());
        // four rows per pixel, as the edges are smoothed
        let last = canvas.height * 4.0;
        let row = |p: Point| ((p.x * ts.ky + p.y * ts.sy + ts.ty) * 4.0).clamp(0.0, last);
        let column = |p: Point| (p.x * ts.sx + p.y * ts.kx + ts.tx).clamp(0.0, canvas.width);
        let mut meet = std::mem::take(&mut self.meet);
        meet.clear(p.data().len(), canvas.width, last);
        let mut line = |at: Point, to: Point| {
            let (a, b) = (row(at), row(to));
            n += 1.0;
            length += (to.x - at.x).hypot(to.y - at.y) as f64;
            rows += (a - b).abs() as f64 / 4.0;
            // a line above or below the canvas is dropped
            if a != b || (a > 0.0 && a < last) {
                meet.add((column(at), a), (column(to), b));
            }
        };
        for s in p.data().segments() {
            match s {
                PathSegment::MoveTo(a) => {
                    line(at, start); // an open shape is closed for filling
                    (at, start) = (a, a);
                }
                PathSegment::LineTo(a) => {
                    line(at, a);
                    at = a;
                }
                PathSegment::QuadTo(a, b) => {
                    line(at, a);
                    line(a, b);
                    at = b;
                }
                PathSegment::CubicTo(a, b, c) => {
                    line(at, a);
                    line(a, b);
                    line(b, c);
                    at = c;
                }
                PathSegment::Close => {
                    line(at, start);
                    at = start;
                }
            }
        }
        line(at, start);
        // lines that cross have to be put in order again
        let pairs = meet.pairs().min(n * n);
        self.meet = meet;
        self.spend(n * 90.0)?;
        let Some(b) = p.data().bounds().transform(ts) else { return Some(0.0) };
        let mut peak = 0f64;
        if let Some(f) = p.fill() {
            let (w, h) = canvas.overlap(b, 1.0);
            self.spend(h * 350.0)?;
            if h > 0.0 {
                self.lines(n, rows, pairs)?;
            }
            peak = n * 170.0 + self.paint(f.paint(), f.opacity(), w * h, ts)?;
        }
        if let Some(s) = p.stroke() {
            let (sx, sy) = ts.get_scale();
            let scale = sx.max(sy) as f64;
            let width = s.width().get() as f64 * scale;
            let (w, h) = canvas.overlap(b, width as f32 + 1.0);
            let area = (w * h).min((length * scale + width) * (width + 2.0));
            self.spend(h * 350.0)?;
            let mut parts = n;
            if let Some(d) = s.dasharray() {
                let period = d.iter().sum::<f32>() as f64;
                parts += length / period.max(1e-9) * d.len() as f64;
            }
            self.spend(parts * 300.0)?;
            let round = s.linecap() == usvg::LineCap::Round || s.linejoin() == usvg::LineJoin::Round;
            let across = (width + 1.0).min(h);
            if h > 0.0 {
                self.lines(parts * 4.0, rows * 4.0 + parts * across, pairs * if round { 12.0 } else { 4.0 } * (parts / n.max(1.0)))?;
            }
            peak = peak.max(parts * if round { 1100.0 } else { 400.0 } + self.paint(s.paint(), s.opacity(), area, ts)?);
        }
        self.room(peak)
    }

    /// Finding the pixels inside `n` lines that cross `rows` rows in total,
    /// `pairs` of them in the same row.
    fn lines(&mut self, n: f64, rows: f64, pairs: f64) -> Option<()> {
        self.spend(2000.0 + n * 50.0 + rows * 48.0 + pairs * 3.0)
    }

    fn stops(&mut self, g: &usvg::BaseGradient) -> Option<f64> {
        // for linearRGB resvg adds up to 256 colors between two stops
        let steps = if g.color_interpolation() == usvg::ColorInterpolation::LinearRGB { 256.0 } else { 1.0 };
        let n = g.stops().len() as f64 * steps;
        self.spend(n * 35.0)?;
        Some(n * 100.0)
    }

    fn paint(&mut self, p: &usvg::Paint, opacity: usvg::Opacity, area: f64, ts: Transform) -> Option<f64> {
        let (per_pixel, memory) = match p {
            usvg::Paint::Color(_) => (if opacity.get() < 1.0 { 3.5 } else { 1.0 }, 0.0),
            usvg::Paint::LinearGradient(g) => (4.0 + stop_time(g), self.stops(g)?),
            usvg::Paint::RadialGradient(g) => (8.0 + stop_time(g) + if g.fx() != g.cx() || g.fy() != g.cy() { 4.0 } else { 0.0 }, self.stops(g)?),
            usvg::Paint::Pattern(p) => {
                // the whole tile is drawn, also what is outside the picture
                let (sx, sy) = ts.pre_concat(p.transform()).get_scale();
                let (width, height) = (p.rect().width() * sx + 1.0, p.rect().height() * sy + 1.0);
                let tile = Canvas { width, height, filters: [-2.0 * width, -2.0 * height, 3.0 * width, 3.0 * height], reach: 0.0 };
                let pixels = tile.pixels();
                self.spend(pixels)?;
                self.room(pixels * 4.0)?;
                let inside = self.children(p.root(), Transform::from_scale(sx, sy), tile)?;
                (40.0, pixels * 4.0 + inside)
            }
        };
        self.spend(area * per_pixel)?;
        Some(memory)
    }
}

/// How far from a pixel a filter looks, at most.
fn reach(f: &usvg::filter::Filter, ts: Transform) -> f32 {
    use filtra_types::Primitive;
    let (sx, sy) = ts.get_scale();
    let far = |x: f32, y: f32| (x.abs() * sx).max(y.abs() * sy);
    let each = f.nodes().iter().map(|n| match &n.primitive {
        Primitive::GaussianBlur(b) => far(b.std_dev_x, b.std_dev_y) * 3.0 + 4.0,
        Primitive::DropShadow(s) => far(s.std_dev_x, s.std_dev_y) * 3.0 + 4.0 + far(s.dx, s.dy),
        Primitive::Offset(o) => far(o.dx, o.dy) + 1.0,
        Primitive::Morphology(m) => far(m.radius_x, m.radius_y) + 1.0,
        Primitive::DisplacementMap(d) => far(d.scale, d.scale) + 1.0,
        Primitive::ConvolveMatrix(m) => far(m.order_x as f32, m.order_y as f32) + m.order_x.max(m.order_y) as f32,
        Primitive::Tile(_) => f32::INFINITY,
        _ => 1.0,
    });
    each.sum()
}

/// Every pixel is compared with the stops.
fn stop_time(g: &usvg::BaseGradient) -> f64 {
    let each = if g.color_interpolation() == usvg::ColorInterpolation::LinearRGB { 6.0 } else { 0.2 };
    g.stops().len() as f64 * each
}
