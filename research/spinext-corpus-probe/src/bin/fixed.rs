// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use spinext_testkit::compare::compare_tolerant;
fn main() {
    let fx = probe::convert2::Fixes { transforms: true, dots: true, tiny_skia_geometry: std::env::var_os("TSGEOM").is_some() };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let list: Vec<String> = if args.is_empty() { probe::entries() } else { args };
    let (mut pass_before, mut pass_after, mut changed) = (0, 0, vec![]);
    for rel in list {
        let text = std::fs::read_to_string(probe::dir().join(&rel)).unwrap();
        let (_s, r, _t, c0) = probe::run(&rel);
        let s2 = probe::convert2::load(&text, &fx);
        let t2 = probe::render_desc(&spinext_testkit::scene::from_corpus(&s2));
        let c2 = compare_tolerant(&t2, &r); if !c2.passes() { if let Err(e) = spinext_testkit::compare::dump_images(std::path::Path::new("dump-fixed"), &rel, &t2, &r) { eprintln!("writing images to dump-fixed/: {e}"); } }
        if c0.passes() { pass_before += 1; } if c2.passes() { pass_after += 1; }
        if c0.passes() != c2.passes() || c0.bad() != c2.bad() { changed.push(format!("{rel}: {} -> {} ({})", c0.bad(), c2.bad(), c2)); }
    }
    for c in &changed { println!("{c}"); }
    println!("pass before {pass_before}, after {pass_after}");
}
