// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Scratch copy of spinext-testkit's corpus conversion with two candidate fixes:
//! (1) transforms accumulated from group transforms (not Path::abs_transform);
//! (2) zero-length subpaths (after dashing) with round or square caps become dots.
use kurbo::{Affine, BezPath, Cap, Join, Stroke, StrokeOpts, PathEl, Vec2};
use spinext_testkit::corpus::{CorpusScene, Item, SvgFill, SvgGroup, FillRule, STROKE_TOLERANCE_PX};
use usvg::tiny_skia_path::PathSegment;

pub struct Fixes { pub transforms: bool, pub dots: bool, pub tiny_skia_geometry: bool }

pub fn load(text: &str, fx: &Fixes) -> CorpusScene {
    let tree = usvg::Tree::from_str(text, &usvg::Options::default(), &usvg::Resolvers::default()).unwrap();
    let size = tree.size().to_int_size();
    CorpusScene { width: size.width(), height: size.height(), root: group(tree.root(), Affine::IDENTITY, fx) }
}
fn to_affine(t: usvg::Transform) -> Affine { Affine::new([t.sx, t.ky, t.kx, t.sy, t.tx, t.ty].map(f64::from)) }
fn group(g: &usvg::Group, parent: Affine, fx: &Fixes) -> SvgGroup {
    let here = parent * to_affine(g.transform());
    let mut children = vec![];
    for n in g.children() { match n {
        usvg::Node::Group(c) => children.push(Item::Group(group(c, here, fx))),
        usvg::Node::Path(p) => path(p, if fx.transforms { here } else { to_affine(p.abs_transform()) }, fx, &mut children),
        _ => panic!("unsupported"),
    } }
    SvgGroup { opacity: g.opacity().get(), children }
}
fn bez(p: &usvg::tiny_skia_path::Path) -> BezPath { let pt = |p: usvg::tiny_skia_path::Point| kurbo::Point::new(p.x as f64, p.y as f64); let mut o = BezPath::new(); for s in p.segments() { match s { PathSegment::MoveTo(a) => o.move_to(pt(a)), PathSegment::LineTo(a) => o.line_to(pt(a)), PathSegment::QuadTo(a,b) => o.quad_to(pt(a),pt(b)), PathSegment::CubicTo(a,b,c) => o.curve_to(pt(a),pt(b),pt(c)), PathSegment::Close => o.close_path() } } o }
fn color(p: &usvg::Paint) -> [u8;4] { match p { usvg::Paint::Color(c) => [c.red, c.green, c.blue, 255], _ => panic!() } }
fn path(p: &usvg::Path, t: Affine, fx: &Fixes, out: &mut Vec<Item>) {
    if !p.is_visible() { return; }
    let local = bez(p.data());
    let fill = p.fill().map(|f| SvgFill { path: t * local.clone(), rule: match f.rule() { usvg::FillRule::NonZero => FillRule::NonZero, usvg::FillRule::EvenOdd => FillRule::EvenOdd }, color: color(f.paint()), opacity: f.opacity().get() });
    let stroke = p.stroke().map(|s| stroke(s, &local, t, fx));
    let ordered = match p.paint_order() { usvg::PaintOrder::FillAndStroke => [fill, stroke], usvg::PaintOrder::StrokeAndFill => [stroke, fill] };
    out.extend(ordered.into_iter().flatten().map(Item::Fill));
}
fn max_scale(t: Affine) -> f64 { let [a,b,c,d,_,_] = t.as_coeffs(); let s = a*a+b*b+c*c+d*d; let det = a*d-b*c; ((s + (s*s-4.0*det*det).max(0.0).sqrt())/2.0).sqrt() }
fn stroke(s: &usvg::Stroke, local: &BezPath, t: Affine, fx: &Fixes) -> SvgFill {
    let join = match s.linejoin() { usvg::LineJoin::Miter => Join::Miter, usvg::LineJoin::Round => Join::Round, usvg::LineJoin::Bevel => Join::Bevel, _ => panic!() };
    let cap = match s.linecap() { usvg::LineCap::Butt => Cap::Butt, usvg::LineCap::Round => Cap::Round, usvg::LineCap::Square => Cap::Square };
    let w = s.width().get() as f64;
    let style = Stroke::new(w).with_join(join).with_caps(cap).with_miter_limit(s.miterlimit().get() as f64);
    let dashed: BezPath = match s.dasharray() {
        Some(d) if std::env::var_os("TSDASH").is_some() => {
            use usvg::tiny_skia_path as tsp;
            let c = t.as_coeffs();
            let res = tsp::PathStroker::compute_resolution_scale(&tsp::Transform::from_row(c[0] as f32, c[1] as f32, c[2] as f32, c[3] as f32, c[4] as f32, c[5] as f32));
            tsp::StrokeDash::new(d.to_vec(), s.dashoffset()).and_then(|sd| p_data(local).dash(&sd, res)).map(|o| bez(&o)).unwrap_or_default()
        }
        Some(d) => kurbo::dash(local.iter(), s.dashoffset() as f64, &d.iter().map(|&v| v as f64).collect::<Vec<_>>()).collect(), None => local.clone() };
    // With dots on, zero-length subpaths are removed before stroking (they become dots below).
    let to_stroke: BezPath = if fx.dots && cap != Cap::Butt {
        let mut out = BezPath::new(); let mut sub: Vec<PathEl> = vec![];
        let mut emit = |sub: &mut Vec<PathEl>, out: &mut BezPath| { let pts: Vec<kurbo::Point> = sub.iter().filter_map(|e| e.end_point()).collect(); let degenerate = pts.len() > 1 && pts.iter().all(|p| (*p - pts[0]).hypot() < 1e-9); if !degenerate { for e in sub.iter() { out.push(*e); } } sub.clear(); };
        for el in dashed.elements() { if let PathEl::MoveTo(_) = el { emit(&mut sub, &mut out); } sub.push(*el); }
        emit(&mut sub, &mut out); out
    } else { dashed.clone() };
    if fx.tiny_skia_geometry {
        // Dash and stroke with tiny-skia-path, as tiny-skia's painter does for strokes wider than a hairline.
        use usvg::tiny_skia_path as tsp;
        let ts = tsp::Transform::from_row(t.as_coeffs()[0] as f32, t.as_coeffs()[1] as f32, t.as_coeffs()[2] as f32, t.as_coeffs()[3] as f32, t.as_coeffs()[4] as f32, t.as_coeffs()[5] as f32);
        let res = tsp::PathStroker::compute_resolution_scale(&ts);
        let src = p_data(local);
        let dashed = match s.dasharray() { Some(d) => tsp::StrokeDash::new(d.to_vec(), s.dashoffset()).and_then(|sd| src.dash(&sd, res)), None => Some(src) };
        let st = tsp::Stroke { width: s.width().get(), miter_limit: s.miterlimit().get(), line_cap: match cap { Cap::Butt => tsp::LineCap::Butt, Cap::Round => tsp::LineCap::Round, Cap::Square => tsp::LineCap::Square }, line_join: match join { Join::Miter => tsp::LineJoin::Miter, Join::Round => tsp::LineJoin::Round, Join::Bevel => tsp::LineJoin::Bevel }, dash: None };
        let outline = dashed.and_then(|d| d.stroke(&st, res)).map(|o| bez(&o)).unwrap_or_default();
        return SvgFill { path: t * outline, rule: FillRule::NonZero, color: color(s.paint()), opacity: s.opacity().get() };
    }
    let scale = max_scale(t);
    let mut outline = if scale > 0.0 { kurbo::stroke(to_stroke.iter(), &style, &StrokeOpts::default(), STROKE_TOLERANCE_PX / scale) } else { BezPath::new() };
    if fx.dots && cap != Cap::Butt {
        // A subpath whose points all coincide (within 1e-9 user units) gets a dot.
        let mut pts: Vec<kurbo::Point> = vec![];
        let mut flush = |pts: &mut Vec<kurbo::Point>, outline: &mut BezPath| {
            if let Some(&c) = pts.first() { if pts.len() > 1 && pts.iter().all(|p| (*p - c).hypot() < 1e-9) {
                let r = w / 2.0;
                match cap { Cap::Round => { let circle = kurbo::Circle::new(c, r); outline.extend(kurbo::Shape::path_elements(&circle, 1e-3)); }
                    _ => { let v = Vec2::new(r, r); outline.extend(kurbo::Shape::path_elements(&kurbo::Rect::from_points(c - v, c + v), 1e-3)); } }
            } }
            pts.clear();
        };
        for el in dashed.elements() { match *el { PathEl::MoveTo(p) => { flush(&mut pts, &mut outline); pts.push(p) } PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => pts.push(p), PathEl::ClosePath => {} } }
        flush(&mut pts, &mut outline);
        // Drop the near-zero-length dashes kurbo stroked (they are now dots) is not needed: same dot shape overlaps.
    }
    SvgFill { path: t * outline, rule: FillRule::NonZero, color: color(s.paint()), opacity: s.opacity().get() }
}

fn p_data(b: &BezPath) -> usvg::tiny_skia_path::Path {
    let mut pb = usvg::tiny_skia_path::PathBuilder::new();
    for el in b.elements() { match *el { PathEl::MoveTo(p) => pb.move_to(p.x as f32, p.y as f32), PathEl::LineTo(p) => pb.line_to(p.x as f32, p.y as f32), PathEl::QuadTo(a, p) => pb.quad_to(a.x as f32, a.y as f32, p.x as f32, p.y as f32), PathEl::CurveTo(a, c, p) => pb.cubic_to(a.x as f32, a.y as f32, c.x as f32, c.y as f32, p.x as f32, p.y as f32), PathEl::ClosePath => pb.close() } }
    pb.finish().unwrap()
}
