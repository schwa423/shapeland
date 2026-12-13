// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use usvg::tiny_skia_path::PathSegment;
fn walk(g: &usvg::Group, out: &mut Vec<usvg::Path>) { for n in g.children() { match n { usvg::Node::Group(c) => walk(c, out), usvg::Node::Path(p) => out.push(p.as_ref().clone()), _ => {} } } }
fn main() {
    let rel = std::env::args().nth(1).unwrap();
    let text = std::fs::read_to_string(probe::dir().join(&rel)).unwrap();
    let tree = usvg::Tree::from_str(&text, &usvg::Options::default(), &usvg::Resolvers::default()).unwrap();
    let mut paths = vec![]; walk(tree.root(), &mut paths);
    for p in &paths {
        let segs: Vec<String> = p.data().segments().map(|s| match s { PathSegment::MoveTo(a) => format!("M{},{}", a.x, a.y), PathSegment::LineTo(a) => format!("L{},{}", a.x, a.y), PathSegment::QuadTo(_, a) => format!("Q..{},{}", a.x, a.y), PathSegment::CubicTo(b, c, a) => format!("C{},{} {},{} {},{}", b.x,b.y,c.x,c.y,a.x, a.y), PathSegment::Close => "Z".into() }).take(12).collect();
        println!("path id={} data={:?}", p.id(), segs);
        if let Some(s) = p.stroke() {
            println!("   stroke width={} cap={:?} dash={:?} offset={}", s.width().get(), s.linecap(), s.dasharray(), s.dashoffset());
            if let Some(d) = s.dasharray() {
                let mut bp = kurbo::BezPath::new();
                for seg in p.data().segments() { match seg { PathSegment::MoveTo(a) => bp.move_to((a.x as f64, a.y as f64)), PathSegment::LineTo(a) => bp.line_to((a.x as f64, a.y as f64)), PathSegment::QuadTo(b,a) => bp.quad_to((b.x as f64,b.y as f64),(a.x as f64, a.y as f64)), PathSegment::CubicTo(b,c,a) => bp.curve_to((b.x as f64,b.y as f64),(c.x as f64,c.y as f64),(a.x as f64,a.y as f64)), PathSegment::Close => bp.close_path() } }
                let els: Vec<kurbo::PathEl> = kurbo::dash(bp.iter(), s.dashoffset() as f64, &d.iter().map(|&v| v as f64).collect::<Vec<_>>()).collect();
                let zero = els.windows(2).filter(|w| matches!((w[0], w[1]), (kurbo::PathEl::MoveTo(a), kurbo::PathEl::LineTo(b)) if a == b)).count();
                println!("   kurbo dash: {} elements, {} MoveTo+zero-length LineTo pairs; first: {:?}", els.len(), zero, &els[..els.len().min(4)]);
            }
        }
    }
}
