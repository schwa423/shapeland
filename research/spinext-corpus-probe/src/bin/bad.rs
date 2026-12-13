// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

use spinext_testkit::compare::{EDGE_TOLERANCE, INTERIOR_TOLERANCE, dump_images};
fn main() {
    let rel = std::env::args().nth(1).unwrap();
    let limit: usize = std::env::args().nth(2).map(|s| s.parse().unwrap()).unwrap_or(60);
    let (_s, r, mut t, mut c) = probe::run(&rel);
    if std::env::var_os("FIXED").is_some() { let text = std::fs::read_to_string(probe::dir().join(&rel)).unwrap(); let s2 = probe::convert2::load(&text, &probe::convert2::Fixes { transforms: true, dots: true, tiny_skia_geometry: std::env::var_os("TSGEOM").is_some() }); t = probe::render_desc(&spinext_testkit::scene::from_corpus(&s2)); c = spinext_testkit::compare::compare_tolerant(&t, &r); }
    println!("{c}");
    if let Err(e) = dump_images(std::path::Path::new("dump"), &rel, &t, &r) { eprintln!("writing images to dump/: {e}"); }
    let w = r.width as usize; let h = r.height as usize;
    let a = t.as_bytes(); let e = &r.data;
    let px = |d: &[u8], x: usize, y: usize| { let o = 4*(y*w+x); [d[o],d[o+1],d[o+2],d[o+3]] };
    let mut n = 0;
    for y in 0..h { for x in 0..w {
        let (pa, pe) = (px(a,x,y), px(e,x,y));
        let d = (0..4).map(|k| pa[k].abs_diff(pe[k])).max().unwrap();
        let mut interior = true;
        for ny in y.saturating_sub(1)..=(y+1).min(h-1) { for nx in x.saturating_sub(1)..=(x+1).min(w-1) { if px(e,nx,ny)!=pe { interior=false; } } }
        let bad = if interior { d > INTERIOR_TOLERANCE } else { d > EDGE_TOLERANCE };
        if bad { n += 1; if n <= limit { println!("({x},{y}) {} got {:?} ref {:?} d={d}", if interior {"I"} else {"E"}, pa, pe); } }
    }}
}
