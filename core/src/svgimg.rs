//! SVG profile pictures (e.g. kind 0 `picture` ending in .svg): rendered to
//! RGBA with resvg, so the app shows them like any other image. Only the SVG
//! itself is drawn: no external images, no fonts (text is left out). Memory and
//! time are estimated first (svglimit), so a hostile file cannot fetch anything
//! or use much of either.

use crate::svglimit::{self, Fit, Limits};
use resvg::tiny_skia::{Pixmap, Transform};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// Largest SVG file accepted.
const MAX_SVG: usize = 2 * 1024 * 1024;

#[derive(uniffi::Record, Clone, Debug)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    /// premultiplied RGBA, row stride width*4
    pub pixels: Vec<u8>,
}

/// Below this a picture that is too expensive is refused, not drawn smaller.
const MIN_PX: u32 = 160;

/// Lists, cards and banners show pictures nobody chose to open.
const IN_LISTS: Limits = Limits { memory: 19.8e6, nanos: 170e6 };
/// One picture the user opened: as a whole it cannot be stopped, so it has to be
/// quick; in parts it may take longer.
const OPENED: Limits = Limits { memory: 62e6, nanos: 420e6 };
const OPENED_IN_PARTS: Limits = Limits { memory: 62e6, nanos: 3e9 };
/// Give up on an opened picture after this long (a slow phone, a wrong estimate).
const LONGEST: Duration = Duration::from_secs(15);

/// Ways to split a picture that takes too much memory as a whole.
const PARTS: [u32; 5] = [2, 3, 4, 6, 8];

/// One picture at a time, so that many of them do not add up. An opened picture
/// has its own turn: lists do not wait for it.
static DRAWING: Mutex<()> = Mutex::new(());
static DRAWING_OPENED: Mutex<()> = Mutex::new(());

/// Render `svg` (bytes of the file) to fit within `max_px` x `max_px`: smaller
/// when that size would take too much memory or time, None when any size would.
/// For a picture the user opened see `OpenedSvg`.
#[uniffi::export]
pub fn render_svg(svg: Vec<u8>, max_px: u32) -> Option<Rgba> {
    let _one = DRAWING.lock().unwrap_or_else(|e| e.into_inner());
    render(&svg, max_px, IN_LISTS, IN_LISTS, &|| false)
}

/// One SVG picture the user opened full screen. It may take seconds, so show
/// `render_svg`'s picture first, call `render` away from the main thread, and
/// `cancel` when the viewer closes. Never for pictures in lists.
#[derive(uniffi::Object, Default)]
pub struct OpenedSvg {
    cancelled: AtomicBool,
}

#[uniffi::export]
impl OpenedSvg {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }

    /// Stops `render` at the next part, also when it has not started yet.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// As `render_svg`, with more memory and much more time. None when cancelled.
    pub fn render(&self, svg: Vec<u8>, max_px: u32) -> Option<Rgba> {
        let _one = DRAWING_OPENED.lock().unwrap_or_else(|e| e.into_inner());
        let started = Instant::now();
        render(&svg, max_px, OPENED, OPENED_IN_PARTS, &|| self.cancelled.load(Ordering::Relaxed) || started.elapsed() > LONGEST)
    }
}

/// `whole` and `split`: the limits for drawing at once and in parts.
fn render(svg: &[u8], max_px: u32, whole: Limits, split: Limits, stop: &dyn Fn() -> bool) -> Option<Rgba> {
    if svg.is_empty() || svg.len() > MAX_SVG || stop() {
        return None;
    }
    let max_px = max_px.clamp(16, 2048);
    let opt = resvg::usvg::Options { resources_dir: None, ..Default::default() };
    // never load anything the file points at (files, URLs, embedded images)
    let resolvers = resvg::usvg::Resolvers {
        image_href: resvg::usvg::ImageHrefResolver { resolve_data: Box::new(|_, _, _, _| None), resolve_string: Box::new(|_, _, _| None) },
    };
    let text = std::str::from_utf8(svg).ok()?;
    let (tree, used) = {
        let xml = svglimit::parse(text)?;
        let used = svglimit::converted_size(&xml)?;
        (resvg::usvg::Tree::from_xmltree(&xml, &opt, &resolvers).ok()?, used)
    };
    let size = tree.size();
    let (w, h) = (size.width(), size.height());
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let size = |px: u32| {
        let scale = (px as f32 / w.max(h)).min(16.0);
        (scale, ((w * scale).round() as u32).max(1), ((h * scale).round() as u32).max(1))
    };
    let fit = |px: u32, n: u32| {
        let (scale, pw, ph) = size(px);
        svglimit::can_draw(&tree, scale, (pw, ph), n, used, if n == 1 { whole } else { split })
    };
    // whole, else in parts (nearly the same picture with less memory)
    let parts = |px: u32| match fit(px, 1) {
        Fit::Yes => Some(1),
        Fit::TooSlow if split.nanos <= whole.nanos => None,
        // more parts take longer, so stop at the first that is too slow
        _ => {
            let mut tried = PARTS.iter().take_while(|_| !stop()).map(|n| (*n, fit(px, *n)));
            tried.find(|(_, f)| !matches!(f, Fit::TooMuchMemory)).filter(|(_, f)| matches!(f, Fit::Yes)).map(|(n, _)| n)
        }
    };
    let (px, n) = match parts(max_px) {
        Some(n) => (max_px, n),
        // else smaller
        None => {
            let smallest = max_px.min(MIN_PX);
            let n = parts(smallest)?;
            let sizes = std::iter::successors(Some(max_px * 9 / 10), |px| Some(px * 9 / 10)).take_while(|px| *px > MIN_PX && !stop());
            sizes.filter_map(|px| parts(px).map(|n| (px, n))).next().unwrap_or((smallest, n))
        }
    };
    if stop() {
        return None;
    }
    let (scale, pw, ph) = size(px);
    let ts = Transform::from_scale(scale, scale);
    let mut pixmap = Pixmap::new(pw, ph)?;
    if n == 1 {
        resvg::render(&tree, ts, &mut pixmap.as_mut());
        return Some(Rgba { width: pw, height: ph, pixels: pixmap.take() });
    }
    let row = pw as usize * 4;
    for (x, y, w, h) in svglimit::parts(pw, ph, n) {
        if stop() {
            return None;
        }
        let mut part = Pixmap::new(w, h)?;
        resvg::render(&tree, ts.post_translate(-(x as f32), -(y as f32)), &mut part.as_mut());
        let rows = pixmap.data_mut().chunks_exact_mut(row).skip(y as usize);
        for (to, from) in rows.zip(part.data().chunks_exact(w as usize * 4)) {
            to[x as usize * 4..][..from.len()].copy_from_slice(from);
        }
    }
    Some(Rgba { width: pw, height: ph, pixels: pixmap.take() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_and_scales() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50"><rect width="100" height="50" fill="#e94560"/></svg>"##;
        let r = render_svg(svg.to_vec(), 200).unwrap();
        assert_eq!((r.width, r.height), (200, 100));
        assert_eq!(r.pixels.len(), 200 * 100 * 4);
        assert_eq!(&r.pixels[..4], &[0xe9, 0x45, 0x60, 0xff]);
    }

    #[test]
    fn refuses_garbage_and_external_images() {
        assert!(render_svg(b"not svg".to_vec(), 64).is_none());
        assert!(render_svg(vec![], 64).is_none());
        // an external image is simply not drawn (no network)
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 10 10"><image href="https://example.com/a.png" width="10" height="10"/></svg>"##;
        let r = render_svg(svg.to_vec(), 32).unwrap();
        assert!(r.pixels.iter().all(|b| *b == 0));
    }

    fn svg(body: &str) -> Vec<u8> {
        format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">{body}</svg>"##).into_bytes()
    }

    #[test]
    fn draws_ordinary_pictures_at_full_size() {
        let used = "<use href='#p'/>".repeat(50);
        for body in [
            "<circle cx='50' cy='50' r='40' fill='red' stroke='blue' stroke-width='4' stroke-dasharray='5 3'/>",
            "<linearGradient id='g'><stop offset='0' stop-color='red'/><stop offset='1'/></linearGradient><rect width='100' height='100' fill='url(#g)'/>",
            "<style>.a{fill:#fc0}</style><clipPath id='c'><circle cx='50' cy='50' r='45'/></clipPath><mask id='m'><rect width='100' height='100' fill='#fff'/></mask><g clip-path='url(#c)'><rect class='a' width='100' height='100' mask='url(#m)'/></g>",
            "<filter id='f' x='0' y='0' width='1' height='1'><feGaussianBlur stdDeviation='2'/></filter><circle cx='50' cy='50' r='40' filter='url(#f)'/>",
            &format!("<defs><path id='p' d='M10 10h50v50z'/></defs>{used}"),
        ] {
            let r = render_svg(svg(body), 240).unwrap();
            assert_eq!((r.width, r.height), (240, 240), "{body}");
            assert!(r.pixels.iter().any(|b| *b != 0), "{body}");
        }
    }

    #[test]
    fn expensive_pictures_are_drawn_smaller() {
        let r = render_svg(svg(&"<circle cx='50' cy='50' r='40' opacity='.5'/>".repeat(200)), 2048).unwrap();
        assert!((MIN_PX..1600).contains(&r.width), "{}", r.width);
    }

    /// Many layers at once: full size, and the same picture, with less memory.
    #[test]
    fn pictures_with_many_layers_are_drawn_in_parts() {
        let shape = "<path d='M10 10h70v60h-70z' fill='red'/>";
        let layers = svg(&format!("{}{shape}{}", "<g style='isolation:isolate'>".repeat(12), "</g>".repeat(12)));
        let (r, plain) = (render_svg(layers, 1000).unwrap(), render_svg(svg(shape), 1000).unwrap());
        assert_eq!((r.width, r.height), (1000, 1000));
        assert!(r.pixels == plain.pixels);
    }

    /// Layers that take a while: smaller in lists, full size once opened.
    #[test]
    fn opened_pictures_keep_their_size_until_cancelled() {
        let file = svg(&"<circle cx='50' cy='50' r='40' fill='red' opacity='.5'/>".repeat(30));
        assert!(render_svg(file.clone(), 1600).unwrap().width < 1600);
        assert_eq!(OpenedSvg::new().render(file.clone(), 1600).unwrap().width, 1600);
        let closed = OpenedSvg::new();
        closed.cancel();
        assert!(closed.render(file.clone(), 1600).is_none());
        // lists are not kept waiting (this would never return if they were)
        {
            let _opened = DRAWING_OPENED.lock().unwrap();
            assert!(render_svg(svg("<circle r='40'/>"), 64).is_some());
        }
        // a picture drawn in parts stops at any of them, the last one too
        let layers = 12;
        let file = svg(&format!("{}<path d='M10 10h70v60h-70z'/>{}", "<g style='isolation:isolate'>".repeat(layers), "</g>".repeat(layers)));
        let checks = std::cell::Cell::new(0);
        let until = |n: u32| {
            checks.set(0);
            render(&file, 1600, OPENED, OPENED_IN_PARTS, &|| {
                checks.set(checks.get() + 1);
                checks.get() >= n
            })
        };
        assert!(until(u32::MAX).is_some());
        let last = checks.get();
        assert!(last > 4, "drawn in parts");
        assert!(until(last).is_none());
        assert!(until(last / 2).is_none());
    }

    #[test]
    fn refuses_pictures_that_cost_too_much() {
        let nested = |tag: &str, attr: &str, levels: usize, times: usize| {
            let mut s = format!("<{tag} id='a0'><path d='M0 0h9v9z'/></{tag}>");
            for i in 1..=levels {
                let inner = if tag == "g" { format!("<use href='#a{}'/>", i - 1) } else { format!("<path d='M0 0h9v9z' {attr}='url(#a{})'/>", i - 1) };
                s += &format!("<{tag} id='a{i}'>{}</{tag}>", inner.repeat(times));
            }
            svg(&s)
        };
        let started = std::time::Instant::now();
        for (name, file) in [
            ("use", nested("g", "", 6, 10)),
            ("mask", nested("mask", "mask", 6, 10)),
            ("clip", nested("clipPath", "clip-path", 6, 10)),
            ("marker", nested("marker", "marker-mid", 6, 10)),
            ("cycle", svg("<g id='a'><use href='#b'/></g><g id='b'><use href='#a'/></g>")),
            ("elements", svg(&"<g/>".repeat(100_000))),
            ("nesting", svg(&format!("{}{}", "<g>".repeat(500), "</g>".repeat(500)))),
            ("tile", svg("<pattern id='p' width='1e5' height='1e5' patternUnits='userSpaceOnUse'><path d='M0 0h9v9z'/></pattern><rect width='99' height='99' fill='url(#p)'/>")),
            ("filters", svg(&format!("<filter id='f' x='-2' y='-2' width='5' height='5'>{}</filter><rect width='99' height='99' filter='url(#f)'/>", "<feGaussianBlur stdDeviation='9'/>".repeat(500)))),
            ("dashes", svg("<path stroke='red' stroke-dasharray='.0001' d='M0 0h99v99z'/>")),
            ("styles", svg(&format!("<style>{}b{{{}}}</style>", "a,".repeat(5000), "fill:red;".repeat(5000)))),
        ] {
            assert!(render_svg(file, 240).is_none(), "{name}");
        }
        // unoptimized, on a busy machine: only to notice when something is really worked through
        assert!(started.elapsed().as_secs() < 20);
    }

    /// The deepest nesting accepted fits the small stack of a worker thread.
    #[test]
    fn nesting_fits_a_small_stack() {
        let deep = |n: usize| svg(&format!("{}<path d='M0 0h9v9z'/>{}", "<g opacity='.9'>".repeat(n), "</g>".repeat(n)));
        let t = std::thread::Builder::new().stack_size(512 * 1024);
        let drawn = t.spawn(move || (render_svg(deep(30), 64).is_some(), render_svg(deep(5000), 64).is_some())).unwrap();
        assert_eq!(drawn.join().unwrap(), (true, false));
    }

    #[test]
    fn real_icon() {
        let Ok(svg) = std::fs::read("/tmp/icon.svg") else { return };
        let r = render_svg(svg, 128).unwrap();
        assert_eq!((r.width, r.height), (128, 128));
        assert!(r.pixels.chunks(4).filter(|p| p[3] > 0).count() > 128 * 128 / 2);
    }
}
