//! SVG profile pictures (e.g. kind 0 `picture` ending in .svg): rendered to
//! RGBA with resvg, so the app shows them like any other image. Only the SVG
//! itself is drawn: no external images, no fonts (text is left out). Memory and
//! time are estimated first (svglimit), so a hostile file cannot fetch anything
//! or use much of either.

use crate::svglimit;
use std::sync::Mutex;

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

/// One picture at a time, so that many of them do not add up.
static DRAWING: Mutex<()> = Mutex::new(());

/// Render `svg` (bytes of the file) to fit within `max_px` x `max_px`: smaller
/// when that size would take too much memory or time, None when any size would.
#[uniffi::export]
pub fn render_svg(svg: Vec<u8>, max_px: u32) -> Option<Rgba> {
    if svg.is_empty() || svg.len() > MAX_SVG {
        return None;
    }
    let max_px = max_px.clamp(16, 2048);
    let opt = resvg::usvg::Options { resources_dir: None, ..Default::default() };
    // never load anything the file points at (files, URLs, embedded images)
    let resolvers = resvg::usvg::Resolvers {
        image_href: resvg::usvg::ImageHrefResolver { resolve_data: Box::new(|_, _, _, _| None), resolve_string: Box::new(|_, _, _| None) },
    };
    let text = std::str::from_utf8(&svg).ok()?;
    let _one = DRAWING.lock().unwrap_or_else(|e| e.into_inner());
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
    let fit = |px: u32| {
        let scale = (px as f32 / w.max(h)).min(16.0);
        let (pw, ph) = (((w * scale).round() as u32).max(1), ((h * scale).round() as u32).max(1));
        svglimit::can_draw(&tree, scale, pw, ph, used).then_some((scale, pw, ph))
    };
    let smallest = fit(max_px.min(MIN_PX))?;
    let sizes = std::iter::successors(Some(max_px), |px| Some(px * 9 / 10)).take_while(|px| *px > MIN_PX);
    let (scale, pw, ph) = sizes.into_iter().find_map(fit).unwrap_or(smallest);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pw, ph)?;
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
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
        let r = render_svg(svg(&"<circle cx='50' cy='50' r='40' opacity='.5'/>".repeat(20)), 2048).unwrap();
        assert!((MIN_PX..1600).contains(&r.width), "{}", r.width);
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
