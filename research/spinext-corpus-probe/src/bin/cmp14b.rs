// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use kurbo::{PathEl, Shape};
use spinext_testkit::corpus::{Item, SvgGroup};
fn fills(g: &SvgGroup, out: &mut Vec<kurbo::BezPath>) { for c in &g.children { match c { Item::Group(g) => fills(g, out), Item::Fill(f) => out.push(f.path.clone()) } } }
fn describe(p: &kurbo::BezPath) {
    let mut subs: Vec<kurbo::BezPath> = vec![]; 
    for el in p.elements() { if let PathEl::MoveTo(_) = el { subs.push(kurbo::BezPath::new()); } subs.last_mut().unwrap().push(*el); }
    println!("  {} subpaths, area {:.4}", subs.len(), p.area());
    for s in &subs { let b = s.bounding_box(); println!("    n={} area={:.4} bbox=({:.3},{:.3},{:.3},{:.3})", s.elements().len(), s.area(), b.x0,b.y0,b.x1,b.y1); }
}
fn main() {
    let rel = std::env::args().nth(1).unwrap();
    let text = std::fs::read_to_string(probe::dir().join(&rel)).unwrap();
    let mine = spinext_testkit::corpus::load_svg_str(&text, None).unwrap();
    let proto = probe::convert2::load(&text, &probe::convert2::Fixes { transforms: true, dots: true, tiny_skia_geometry: false });
    let (mut a, mut b) = (vec![], vec![]); fills(&mine.root, &mut a); fills(&proto.root, &mut b);
    for (x, y) in a.iter().zip(&b) { println!("mine:"); describe(x); println!("proto:"); describe(y); }
}
