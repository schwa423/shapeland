// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

fn main() {
    let mut n = 0; let mut fails = 0;
    for rel in probe::entries() {
        n += 1;
        let (s, _r, _t, c) = probe::run(&rel);
        if !c.passes() {
            fails += 1;
            let svg = std::fs::read_to_string(probe::dir().join(&rel)).unwrap();
            let tags: Vec<&str> = [("dash","stroke-dasharray"),("skew","skew"),("sw","stroke-width"),("stroke","stroke=")].iter().filter(|(_,k)| svg.contains(k)).map(|(t,_)| *t).collect();
            println!("{}\t{}x{}\tbad={} (int {} edge {})\tpermille={:.2}\tmax={}\tat={:?}\tfills={}\t{:?}", rel, s.width, s.height, c.bad(), c.bad_interior, c.bad_edge, c.bad() as f64*1000.0/c.pixels as f64, c.max_difference, c.max_at.map(|d|(d.x,d.y,d.actual,d.expected)), s.fill_count(), tags);
        }
    }
    eprintln!("{n} entries, {fails} fail");
}
