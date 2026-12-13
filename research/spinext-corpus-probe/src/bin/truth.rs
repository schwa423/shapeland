// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// truth <rel> <path-id> <x> <y> [<x> <y> ...]: coverage of pixel(s) by the exact
// stroke of usvg path <path-id> (no dashes), as the set of points whose nearest
// curve point is within w/2 and is not an end point of an open subpath (butt caps).
use kurbo::{ParamCurveNearest, Shape, PathSeg};
use usvg::tiny_skia_path::PathSegment;
fn find(g: &usvg::Group, id: &str) -> Option<usvg::Path> { for n in g.children() { match n { usvg::Node::Group(c) => if let Some(p) = find(c, id) { return Some(p) }, usvg::Node::Path(p) if p.id() == id => return Some(p.as_ref().clone()), _ => {} } } None }
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let text = std::fs::read_to_string(probe::dir().join(&a[1])).unwrap();
    let tree = usvg::Tree::from_str(&text, &usvg::Options::default(), &usvg::Resolvers::default()).unwrap();
    let p = find(tree.root(), &a[2]).unwrap();
    let t = p.abs_transform();
    let aff = kurbo::Affine::new([t.sx, t.ky, t.kx, t.sy, t.tx, t.ty].map(f64::from));
    let mut bp = kurbo::BezPath::new();
    for seg in p.data().segments() { match seg { PathSegment::MoveTo(a) => bp.move_to((a.x as f64, a.y as f64)), PathSegment::LineTo(a) => bp.line_to((a.x as f64, a.y as f64)), PathSegment::QuadTo(b,a) => bp.quad_to((b.x as f64,b.y as f64),(a.x as f64, a.y as f64)), PathSegment::CubicTo(b,c,a) => bp.curve_to((b.x as f64,b.y as f64),(c.x as f64,c.y as f64),(a.x as f64,a.y as f64)), PathSegment::Close => bp.close_path() } }
    let bp = aff * bp;
    let w = p.stroke().unwrap().width().get() as f64 * (aff.determinant().abs().sqrt());
    let segs: Vec<PathSeg> = bp.segments().collect();
    let n = segs.len();
    let mut k = 3;
    while k + 1 < a.len() {
        let (px, py): (i64, i64) = (a[k].parse().unwrap(), a[k+1].parse().unwrap());
        let ss = 128; let mut inside = 0;
        for j in 0..ss { for i in 0..ss {
            let q = kurbo::Point::new(px as f64 + (i as f64 + 0.5)/ss as f64, py as f64 + (j as f64 + 0.5)/ss as f64);
            let mut best = (f64::MAX, 0usize, 0.0);
            for (si, s) in segs.iter().enumerate() { let nr = s.nearest(q, 1e-9); if nr.distance_sq < best.0 { best = (nr.distance_sq, si, nr.t); } }
            let at_end = (best.1 == 0 && best.2 <= 1e-9) || (best.1 == n-1 && best.2 >= 1.0 - 1e-9);
            if best.0.sqrt() <= w/2.0 && !at_end { inside += 1; }
        }}
        let c = inside as f64 / (ss*ss) as f64;
        println!("pixel ({px},{py}): exact stroke coverage {:.4} = {:.1}/255", c, c*255.0);
        k += 2;
    }
    let _ = bp.area();
}
