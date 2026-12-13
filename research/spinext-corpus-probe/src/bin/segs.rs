// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

fn main() {
    let rel = std::env::args().nth(1).unwrap();
    let k: u32 = std::env::args().nth(2).unwrap().parse().unwrap();
    let (s, _) = probe::load(&rel);
    let desc = spinext_testkit::scene::from_corpus(&s);
    let fill = &desc.fills[&spinext_testkit::scene::FillId(k)];
    println!("{:?}", fill.path.commands);
    let p = spinext_core::prepare(fill).unwrap();
    for s in &p.segments { println!("({:.4},{:.4}) -> ({:.4},{:.4})", s.x0 as f64/32.0, s.y0 as f64/32.0, s.x1 as f64/32.0, s.y1 as f64/32.0); }
}
