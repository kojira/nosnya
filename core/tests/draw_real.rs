//! Real-data check of the drawing format against NostrDraw drawings.
//! The dataset lives outside the repo (private bench folder):
//!   NOSNYA_DRAW_BENCH=/path/to/nostrdraw-real.json cargo test --release --test draw_real -- --ignored --nocapture
use nosnya_core::draw::*;

fn seg_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l2 = dx * dx + dy * dy;
    if l2 < 1e-12 { return ((p.0 - a.0).powi(2) + (p.1 - a.1).powi(2)).sqrt(); }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / l2).clamp(0.0, 1.0);
    ((p.0 - (a.0 + t * dx)).powi(2) + (p.1 - (a.1 + t * dy)).powi(2)).sqrt()
}
fn pd(p: &Point, poly: &[Point]) -> f32 {
    if poly.len() == 1 { return ((p.x - poly[0].x).powi(2) + (p.y - poly[0].y).powi(2)).sqrt(); }
    poly.windows(2).map(|w| seg_dist((p.x, p.y), (w[0].x, w[0].y), (w[1].x, w[1].y))).fold(f32::MAX, f32::min)
}
fn hd(a: &[Point], b: &[Point]) -> f32 {
    a.iter().map(|p| pd(p, b)).fold(0.0, f32::max).max(b.iter().map(|p| pd(p, a)).fold(0.0, f32::max))
}

#[test]
#[ignore]
fn real_drawings() {
    let Ok(path) = std::env::var("NOSNYA_DRAW_BENCH") else { return };
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut sizes = vec![];
    let mut worst = 0.0f32;
    let mut total = 0usize;
    for d in v.as_array().unwrap() {
        let (w, h) = (d["w"].as_f64().unwrap() as f32, d["h"].as_f64().unwrap() as f32);
        let k = 800.0 / w.max(h);
        let strokes: Vec<Stroke> = d["s"].as_array().unwrap().iter().map(|s| Stroke {
            paint: 0,
            color: s["c"].as_str().unwrap().to_string(),
            width: s["w"].as_f64().unwrap() as f32 * k,
            opacity: 1.0,
            points: s["p"].as_array().unwrap().iter().map(|p| Point { x: p[0].as_f64().unwrap() as f32 * k, y: p[1].as_f64().unwrap() as f32 * k }).collect(),
        }).collect();
        let dr = Drawing { width: (w * k).round() as u32, height: (h * k).round() as u32, background: "#ffffff".into(), layers: vec![Layer { name: String::new(), visible: true, opacity: 1.0, author: String::new(), strokes: strokes.clone(), pixels: None }] };
        let e = encode(&dr).unwrap();
        assert_eq!(e.squeeze_level, 0, "no real drawing needs squeezing");
        let back = decode_content(&e.content).unwrap();
        for (a, b) in strokes.iter().zip(&back.layers[0].strokes) {
            if !a.points.is_empty() && !b.points.is_empty() { worst = worst.max(hd(&a.points, &b.points)); }
        }
        sizes.push(e.content.len());
        total += e.content.len();
    }
    sizes.sort();
    println!("{} drawings: total {} KB, median {:.1} KB, p90 {:.1} KB, max {:.1} KB, max error {:.3}",
        sizes.len(), total / 1024, sizes[sizes.len() / 2] as f32 / 1024.0, sizes[sizes.len() * 9 / 10] as f32 / 1024.0, *sizes.last().unwrap() as f32 / 1024.0, worst);
    assert!(worst <= 0.25);
    assert!(*sizes.last().unwrap() <= MAX_CONTENT);
}
