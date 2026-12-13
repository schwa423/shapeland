// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

fn main() {
    for rel in ["painting/stroke-dasharray/0-n-with-round-caps.svg","painting/stroke-dasharray/0-n-with-square-caps.svg","painting/stroke-dasharray/path-length-zero-with-leading-zero-dash.svg","painting/stroke-linecap/zero-length-path-with-round.svg","painting/stroke-linecap/zero-length-path-with-square.svg","structure/svg/background-color-with-viewbox.svg"] {
        let (s, _r, _t, c) = probe::run(rel);
        let limit = s.width as usize * s.height as usize * 2 / 1000;
        println!("{rel}\tbad={}\tlimit={}\tpasses={}", c.bad(), limit, c.passes());
    }
}
