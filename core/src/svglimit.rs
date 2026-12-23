//! What an SVG costs, estimated before it is converted and before it is drawn,
//! so that a small file cannot take a lot of memory or time.

use resvg::tiny_skia::{PathSegment, Point, Transform};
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

/// Memory and time one image may take (time as measured on a Mac).
const MAX_MEMORY: f64 = 19e6;
const MAX_NANOS: f64 = 120e6;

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

/// Whether drawing `tree` at this size stays within the limits. `used` is the
/// memory already taken by the tree. Follows the same steps as resvg.
pub fn can_draw(tree: &usvg::Tree, scale: f32, width: u32, height: u32, used: f64) -> bool {
    let size = (width as f64, height as f64);
    let mut d = Drawing { size, nanos: 0.0, rows: Vec::new() };
    let memory = d.children(tree.root(), Transform::from_scale(scale, scale), size);
    memory.is_some_and(|m| m + used + size.0 * size.1 * 4.0 <= MAX_MEMORY)
}

struct Drawing {
    /// of the whole picture
    size: (f64, f64),
    nanos: f64,
    /// lines that start (and end, negative) at each row
    rows: Vec<i32>,
}

/// Every function returns the memory needed at once on top of what the caller
/// holds, or None when over a limit.
impl Drawing {
    fn spend(&mut self, nanos: f64) -> Option<()> {
        self.nanos += nanos;
        (self.nanos <= MAX_NANOS).then_some(())
    }

    fn children(&mut self, g: &usvg::Group, ts: Transform, canvas: (f64, f64)) -> Option<f64> {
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

    fn group(&mut self, g: &usvg::Group, ts: Transform, canvas: (f64, f64)) -> Option<f64> {
        let ts = ts.pre_concat(g.transform());
        if !g.should_isolate() {
            return self.children(g, ts, canvas);
        }
        let Some(b) = g.layer_bounding_box().and_then(|b| b.transform(ts)) else { return Some(0.0) };
        let (w, h) = (b.width() as f64, b.height() as f64);
        let from = if g.filters().is_empty() { 0.0 } else { -2.0 };
        let ts = ts.post_translate(-b.x().max(from * self.size.0 as f32), -b.y().max(from * self.size.1 as f32));
        let layer = if g.filters().is_empty() {
            ((w + 4.0).min(canvas.0), (h + 4.0).min(canvas.1))
        } else {
            // resvg lets a filter work on five times the picture
            ((w + 1.0).min(self.size.0 * 5.0), (h + 1.0).min(self.size.1 * 5.0))
        };
        let pixels = layer.0 * layer.1;
        self.spend(5000.0 + pixels * 24.0)?;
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
        (bytes <= MAX_MEMORY).then_some(bytes)
    }

    fn mask(&mut self, m: &usvg::Mask, ts: Transform, layer: (f64, f64)) -> Option<f64> {
        let pixels = layer.0 * layer.1;
        self.spend(1000.0 + pixels * 5.0)?;
        let mut peak = self.children(m.root(), ts, layer)?;
        if let Some(m) = m.mask() {
            peak = peak.max(self.mask(m, ts, layer)?);
        }
        self.room(pixels * 5.0 + peak)
    }

    fn clip(&mut self, c: &usvg::ClipPath, ts: Transform, layer: (f64, f64)) -> Option<f64> {
        let pixels = layer.0 * layer.1;
        self.spend(5000.0 + pixels * 12.0)?;
        let mut peak = self.children(c.root(), ts.pre_concat(c.transform()), layer)?;
        if let Some(c) = c.clip_path() {
            peak = peak.max(self.clip(c, ts, layer)?);
        }
        self.room(pixels * 5.0 + peak)
    }

    fn filter(&mut self, f: &usvg::filter::Filter, ts: Transform, layer: (f64, f64)) -> Option<f64> {
        use filtra_types::{Input, Primitive};
        let pixels = layer.0 * layer.1;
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
        let (mut kept, mut most, mut extra, mut peak) = (0usize, 0usize, 2.0, 0f64);
        for (i, n) in nodes.iter().enumerate() {
            kept += 1;
            most = most.max(kept);
            ends[last[i]] += 1;
            kept -= ends[i];
            extra = match n.primitive {
                Primitive::Morphology(_) | Primitive::DropShadow(_) => 4.0,
                _ => extra,
            };
            let per_pixel = match &n.primitive {
                Primitive::ConvolveMatrix(m) => 2.0 + m.kernel.len() as f64 * 1.0,
                Primitive::Turbulence(t) => 5.0 + t.num_octaves.clamp(0, 24) as f64 * 6.0,
                Primitive::Morphology(_) | Primitive::DiffuseLighting(_) | Primitive::SpecularLighting(_) => 14.0,
                Primitive::DisplacementMap(_) => 5.0,
                Primitive::GaussianBlur(_) | Primitive::DropShadow(_) => 5.0,
                Primitive::Merge(_) => 1.0 + n.inputs.len() as f64 * 1.5,
                Primitive::Image(g) => {
                    peak = peak.max(self.children(g, ts, layer)?);
                    3.0
                }
                _ => 3.0,
            };
            self.spend(1000.0 + pixels * per_pixel)?;
        }
        self.room((most as f64 + extra) * pixels * 4.0 + peak)
    }

    fn path(&mut self, p: &usvg::Path, ts: Transform, canvas: (f64, f64)) -> Option<f64> {
        if !p.is_visible() {
            return Some(0.0);
        }
        // points, length, and how many pixel rows the lines cross
        let (mut n, mut length, mut rows) = (0f64, 0f64, 0f64);
        let (mut at, mut start) = (Point::zero(), Point::zero());
        // four rows per pixel, as the edges are smoothed
        let last = (canvas.1 * 4.0).min(20_000.0) as usize;
        let mut hist = std::mem::take(&mut self.rows);
        hist.clear();
        if p.data().len() > 32 {
            hist.resize(last + 2, 0);
        }
        let row = |p: Point| ((p.x * ts.ky + p.y * ts.sy + ts.ty) * 4.0).clamp(0.0, last as f32) as usize;
        let mut line = |to: Point| {
            if !hist.is_empty() {
                let (a, b) = (row(at), row(to));
                hist[a.min(b)] += 1;
                hist[a.max(b) + 1] -= 1;
            }
            let (dx, dy) = (to.x - at.x, to.y - at.y);
            n += 1.0;
            length += dx.hypot(dy) as f64;
            rows += ((dx * ts.ky + dy * ts.sy).abs() as f64).min(canvas.1);
            at = to;
        };
        for s in p.data().segments() {
            match s {
                PathSegment::MoveTo(a) => {
                    line(a); // an open shape is closed for filling
                    start = a;
                }
                PathSegment::LineTo(a) => line(a),
                PathSegment::QuadTo(a, b) => [a, b].into_iter().for_each(&mut line),
                PathSegment::CubicTo(a, b, c) => [a, b, c].into_iter().for_each(&mut line),
                PathSegment::Close => line(start),
            }
        }
        // lines that share a row have to be put in order
        let (mut active, mut pairs) = (0f64, 0f64);
        for d in &hist {
            active += *d as f64;
            pairs += active * active;
        }
        let pairs = if hist.is_empty() { n * n } else { pairs.min(n * n) };
        self.rows = hist;
        self.spend(n * 5.0)?;
        let Some(b) = p.data().bounds().transform(ts) else { return Some(0.0) };
        let mut peak = 0f64;
        if let Some(f) = p.fill() {
            let area = (b.width() as f64).min(canvas.0) * (b.height() as f64).min(canvas.1);
            self.spend((b.height() as f64).min(canvas.1) * 350.0)?;
            self.lines(n, rows, pairs)?;
            peak = n * 100.0 + self.paint(f.paint(), area, ts)?;
        }
        if let Some(s) = p.stroke() {
            let (sx, sy) = ts.get_scale();
            let scale = sx.max(sy) as f64;
            let width = s.width().get() as f64 * scale;
            let grown = |v: f32, max: f64| (v as f64 + width * 2.0).min(max);
            let area = (grown(b.width(), canvas.0) * grown(b.height(), canvas.1)).min((length * scale + width) * (width + 2.0));
            self.spend(grown(b.height(), canvas.1) * 350.0)?;
            let mut parts = n;
            if let Some(d) = s.dasharray() {
                let period = d.iter().sum::<f32>() as f64;
                parts += length / period.max(1e-9) * d.len() as f64;
            }
            self.spend(parts * 300.0)?;
            let round = s.linecap() == usvg::LineCap::Round || s.linejoin() == usvg::LineJoin::Round;
            let across = (width + 1.0).min(canvas.1);
            self.lines(parts * 4.0, rows * 2.0 + parts * across, pairs * if round { 12.0 } else { 4.0 } * (parts / n.max(1.0)))?;
            peak = peak.max(parts * if round { 1100.0 } else { 400.0 } + self.paint(s.paint(), area, ts)?);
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

    fn paint(&mut self, p: &usvg::Paint, area: f64, ts: Transform) -> Option<f64> {
        let (per_pixel, memory) = match p {
            usvg::Paint::Color(_) => (1.0, 0.0),
            usvg::Paint::LinearGradient(g) => (6.0 + stop_time(g), self.stops(g)?),
            usvg::Paint::RadialGradient(g) => (8.0 + stop_time(g), self.stops(g)?),
            usvg::Paint::Pattern(p) => {
                // the whole tile is drawn, also what is outside the picture
                let (sx, sy) = ts.pre_concat(p.transform()).get_scale();
                let tile = ((p.rect().width() * sx) as f64 + 1.0, (p.rect().height() * sy) as f64 + 1.0);
                let pixels = tile.0 * tile.1;
                self.spend(pixels)?;
                self.room(pixels * 4.0)?;
                let inside = self.children(p.root(), Transform::from_scale(sx, sy), tile)?;
                (230.0, pixels * 4.0 + inside)
            }
        };
        self.spend(area * per_pixel)?;
        Some(memory)
    }
}

/// Every pixel is compared with the stops.
fn stop_time(g: &usvg::BaseGradient) -> f64 {
    let each = if g.color_interpolation() == usvg::ColorInterpolation::LinearRGB { 8.0 } else { 0.5 };
    g.stops().len() as f64 * each
}
