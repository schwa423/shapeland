// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// strokeerr <rel> <path-id>: deviation of tiny-skia's and kurbo's stroke outlines from distance w/2 to the curve.
use kurbo::{ParamCurve, ParamCurveNearest, PathSeg};
use usvg::tiny_skia_path::{self as tsp, PathSegment};
fn find(g: &usvg::Group, id: &str) -> Option<usvg::Path> { for n in g.children() { match n { usvg::Node::Group(c) => if let Some(p) = find(c, id) { return Some(p) }, usvg::Node::Path(p) if p.id() == id => return Some(p.as_ref().clone()), _ => {} } } None }
fn to_bp(p: &tsp::Path) -> kurbo::BezPath { let mut bp = kurbo::BezPath::new(); for seg in p.segments() { match seg { PathSegment::MoveTo(a) => bp.move_to((a.x as f64, a.y as f64)), PathSegment::LineTo(a) => bp.line_to((a.x as f64, a.y as f64)), PathSegment::QuadTo(b,a) => bp.quad_to((b.x as f64,b.y as f64),(a.x as f64, a.y as f64)), PathSegment::CubicTo(b,c,a) => bp.curve_to((b.x as f64,b.y as f64),(c.x as f64,c.y as f64),(a.x as f64,a.y as f64)), PathSegment::Close => bp.close_path() } } bp }
fn dev(outline: &kurbo::BezPath, center: &[PathSeg], w: f64) -> (f64, kurbo::Point) {
    let mut worst = (0.0, kurbo::Point::ZERO);
    for s in outline.segments() { for k in 0..=200 { let q = s.eval(k as f64 / 200.0);
        let mut best = (f64::MAX, 0, 0.0); for (i, c) in center.iter().enumerate() { let n = c.nearest(q, 1e-10); if n.distance_sq < best.0 { best = (n.distance_sq, i, n.t); } }
        let interior = !((best.1 == 0 && best.2 < 1e-6) || (best.1 == center.len()-1 && best.2 > 1.0-1e-6));
        if interior { let d = (best.0.sqrt() - w/2.0).abs(); if d > worst.0 { worst = (d, q); } } } }
    worst
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let text = std::fs::read_to_string(probe::dir().join(&a[1])).unwrap();
    let tree = usvg::Tree::from_str(&text, &usvg::Options::default(), &usvg::Resolvers::default()).unwrap();
    let p = find(tree.root(), &a[2]).unwrap();
    let s = p.stroke().unwrap(); let w = s.width().get();
    let center: Vec<PathSeg> = to_bp(p.data()).segments().collect();
    let ts = tsp::Stroke { width: w, ..Default::default() };
    let ts_out = to_bp(&p.data().stroke(&ts, 1.0).unwrap());
    let k_out = kurbo::stroke(to_bp(p.data()).iter(), &kurbo::Stroke::new(w as f64), &kurbo::StrokeOpts::default(), 0.01);
    let (d1, q1) = dev(&ts_out, &center, w as f64); let (d2, q2) = dev(&k_out, &center, w as f64);
    println!("tiny-skia stroke (res_scale 1): {} elements, max |dist - w/2| = {:.4} px at {:?}", ts_out.elements().len(), d1, q1);
    println!("kurbo stroke (tol 0.01): {} elements, max |dist - w/2| = {:.4} px at {:?}", k_out.elements().len(), d2, q2);
}
