// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// dashpos <rel> <path-id>: dash start points from tiny-skia's dasher and kurbo's dasher, with their arc-length positions along the path.
use kurbo::{ParamCurve, ParamCurveArclen, ParamCurveNearest, PathSeg};
use usvg::tiny_skia_path::{self as tsp, PathSegment};
fn find(g: &usvg::Group, id: &str) -> Option<usvg::Path> { for n in g.children() { match n { usvg::Node::Group(c) => if let Some(p) = find(c, id) { return Some(p) }, usvg::Node::Path(p) if p.id() == id => return Some(p.as_ref().clone()), _ => {} } } None }
fn to_bp(p: &tsp::Path) -> kurbo::BezPath { let mut bp = kurbo::BezPath::new(); for seg in p.segments() { match seg { PathSegment::MoveTo(a) => bp.move_to((a.x as f64, a.y as f64)), PathSegment::LineTo(a) => bp.line_to((a.x as f64, a.y as f64)), PathSegment::QuadTo(b,a) => bp.quad_to((b.x as f64,b.y as f64),(a.x as f64, a.y as f64)), PathSegment::CubicTo(b,c,a) => bp.curve_to((b.x as f64,b.y as f64),(c.x as f64,c.y as f64),(a.x as f64,a.y as f64)), PathSegment::Close => bp.close_path() } } bp }
fn arcpos(center: &[PathSeg], q: kurbo::Point) -> (f64, f64) {
    let mut best = (f64::MAX, 0, 0.0); for (i, c) in center.iter().enumerate() { let n = c.nearest(q, 1e-12); if n.distance_sq < best.0 { best = (n.distance_sq, i, n.t); } }
    let mut s = 0.0; for c in &center[..best.1] { s += c.arclen(1e-12); } s += center[best.1].subsegment(0.0..best.2).arclen(1e-12);
    (s, best.0.sqrt())
}
fn starts(bp: &kurbo::BezPath) -> Vec<(kurbo::Point, kurbo::Point)> {
    let mut v = vec![]; let mut st = None; let mut last = kurbo::Point::ZERO;
    for el in bp.elements() { match *el { kurbo::PathEl::MoveTo(p) => { if let Some(s) = st { v.push((s, last)); } st = Some(p); last = p; } kurbo::PathEl::LineTo(p) | kurbo::PathEl::QuadTo(_, p) | kurbo::PathEl::CurveTo(_, _, p) => last = p, kurbo::PathEl::ClosePath => {} } }
    if let Some(s) = st { v.push((s, last)); } v
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let text = std::fs::read_to_string(probe::dir().join(&a[1])).unwrap();
    let tree = usvg::Tree::from_str(&text, &usvg::Options::default(), &usvg::Resolvers::default()).unwrap();
    let p = find(tree.root(), &a[2]).unwrap();
    let s = p.stroke().unwrap();
    let d: Vec<f32> = s.dasharray().unwrap().to_vec();
    let center: Vec<PathSeg> = to_bp(p.data()).segments().collect();
    let total: f64 = center.iter().map(|c| c.arclen(1e-12)).sum();
    println!("dasharray {:?} offset {} path length {:.4}", d, s.dashoffset(), total);
    let ts = to_bp(&p.data().dash(&tsp::StrokeDash::new(d.clone(), s.dashoffset()).unwrap(), 1.0).unwrap());
    let kd = kurbo::BezPath::from_iter(kurbo::dash(to_bp(p.data()).iter(), s.dashoffset() as f64, &d.iter().map(|&v| v as f64).collect::<Vec<_>>()));
    let (t1, k1) = (starts(&ts), starts(&kd));
    println!("tiny-skia dashes {}, kurbo dashes {}", t1.len(), k1.len());
    for i in 0..t1.len().max(k1.len()) {
        let f = |o: Option<&(kurbo::Point, kurbo::Point)>| o.map(|&(s, e)| { let (a, _) = arcpos(&center, s); let (b, _) = arcpos(&center, e); format!("[{:8.3} .. {:8.3}]", a, b) }).unwrap_or("-".into());
        println!("{i:3} tiny-skia {}   kurbo {}", f(t1.get(i)), f(k1.get(i)));
    }
}
