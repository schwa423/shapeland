// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// For every manifest entry: pass/fail now, and which candidate drop rules match.
use usvg::tiny_skia_path::PathSegment;
fn fast_len(x: f32, y: f32) -> f32 { let (mut a, mut b) = (x.abs(), y.abs()); if a < b { std::mem::swap(&mut a, &mut b); } a + b / 2.0 }
struct F { hair: bool, dash_curve: bool, dash_any: bool, zero_dot: bool, stroke_curve: bool }
fn walk(g: &usvg::Group, f: &mut F) { for n in g.children() { match n { usvg::Node::Group(c) => walk(c, f), usvg::Node::Path(p) => {
    if !p.is_visible() { continue; }
    let Some(s) = p.stroke() else { continue };
    let t = p.abs_transform(); let w = s.width().get();
    let l0 = fast_len(t.sx * w, t.ky * w); let l1 = fast_len(t.kx * w, t.sy * w);
    let curves = p.data().segments().any(|s| matches!(s, PathSegment::QuadTo(..) | PathSegment::CubicTo(..)));
    if l0 <= 1.0 && l1 <= 1.0 && p.id() != "frame" { f.hair = true; }
    if let Some(d) = s.dasharray() { f.dash_any = true; if curves { f.dash_curve = true; } if s.linecap() != usvg::LineCap::Butt && d.iter().any(|&v| v == 0.0) { f.zero_dot = true; } }
    if curves { f.stroke_curve = true; }
    if s.linecap() != usvg::LineCap::Butt { let mut pts = vec![]; let mut chk = |pts: &mut Vec<(f32,f32)>| { if pts.len() > 1 && pts.iter().all(|q| *q == pts[0]) { f.zero_dot = true; } pts.clear(); };
        for seg in p.data().segments() { match seg { PathSegment::MoveTo(a) => { chk(&mut pts); pts.push((a.x, a.y)) } PathSegment::LineTo(a) | PathSegment::QuadTo(_, a) | PathSegment::CubicTo(_, _, a) => pts.push((a.x, a.y)), PathSegment::Close => {} } } chk(&mut pts); }
} _ => {} } } }
fn main() {
    let mut rows: std::collections::BTreeMap<&str, (u32, u32)> = Default::default();
    for rel in probe::entries() {
        let text = std::fs::read_to_string(probe::dir().join(&rel)).unwrap();
        let tree = usvg::Tree::from_str(&text, &usvg::Options::default(), &usvg::Resolvers::default()).unwrap();
        let mut f = F { hair: false, dash_curve: false, dash_any: false, zero_dot: false, stroke_curve: false };
        walk(tree.root(), &mut f);
        let skew = text.contains("skew");
        let (_, _, _, c) = probe::run(&rel);
        let pass = c.passes();
        for (name, m) in [("hairline (non-frame stroke <= 1 px)", f.hair), ("dashed stroke on a curved path", f.dash_curve), ("any dashed stroke", f.dash_any), ("zero-length subpath or zero dash with round/square cap", f.zero_dot), ("skew in source", skew), ("stroke on a curved path", f.stroke_curve)] {
            if m { let e = rows.entry(name).or_default(); if pass { e.0 += 1 } else { e.1 += 1 } }
        }
        if f.hair && !pass { println!("hair-fail {rel}"); }
    }
    for (k, (p, fl)) in rows { println!("{k}: {} entries, {p} pass today, {fl} fail today", p + fl); }
}
