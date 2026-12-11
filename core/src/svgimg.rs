//! SVG profile pictures (e.g. kind 0 `picture` ending in .svg): rendered to
//! RGBA with resvg, so the app shows them like any other image. Only the SVG
//! itself is drawn: no external images, no fonts (text is left out), bounded
//! size, so a hostile file cannot fetch anything or use much memory.

/// Largest SVG file accepted.
const MAX_SVG: usize = 2 * 1024 * 1024;

#[derive(uniffi::Record, Clone, Debug)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    /// premultiplied RGBA, row stride width*4
    pub pixels: Vec<u8>,
}

/// Render `svg` (bytes of the file) to fit within `max_px` x `max_px`.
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
    let tree = resvg::usvg::Tree::from_data(&svg, &opt, &resolvers).ok()?;
    let size = tree.size();
    let (w, h) = (size.width(), size.height());
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let scale = (max_px as f32 / w.max(h)).min(16.0);
    let (pw, ph) = (((w * scale).round() as u32).max(1), ((h * scale).round() as u32).max(1));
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

    #[test]
    fn real_icon() {
        let Ok(svg) = std::fs::read("/tmp/icon.svg") else { return };
        let r = render_svg(svg, 128).unwrap();
        assert_eq!((r.width, r.height), (128, 128));
        assert!(r.pixels.chunks(4).filter(|p| p[3] > 0).count() > 128 * 128 / 2);
    }
}
