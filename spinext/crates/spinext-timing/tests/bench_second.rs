// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `bench-second` blocks' pure parts (design/017, "The `bench-second`
//! blocks", "Test surfaces": g7's tests), every host:
//!
//! - `bench_second_names`: `bench_second_block`'s names and the kinds'.
//! - `bench_second_units`: the four units over `bench`'s, their names,
//!   `--blocks bench-second` selecting them, not in the default set.
//! - `crossing_norms_and_levels`: `crossing_views` from the four units'
//!   home views: ‖L‖_F of home a = 5.66, 14.5, 1.065, 2.63, of the second
//!   view 4a, and the levels of the alternation A, B, A, B under the
//!   layer's rule: 8, 32, 8, 32 (Tiger 1280 × 800), 16, 64, ... (Tiger
//!   2048²), 2, 8, ... (Paris 1280 × 800), 4, 16, ... (Paris 2048²),
//!   every frame crossing.
//!
//! Ignored until g7.

use spinext_timing::demo::view::View;
use spinext_timing::run::parse_run_args;
use spinext_timing::workloads::BENCH_SECOND_UNITS;
use spinext_timing::workloads::bench::{
    BENCH_UNITS, BenchKind, CROSS_ZOOM, SecondKind, bench_second_block, crossing_views, kinds_of,
};

/// `bench_second_block`'s names: the `bench` block's with the group
/// `bench-second` and no markers, the kind's name or `crossing`.
#[test]
#[ignore = "g7"]
fn bench_second_names() {
    assert_eq!(
        bench_second_block("paris", (1280, 800), SecondKind::Crossing),
        "bench-second/paris-1280x800/crossing; metal in place; b2b warm; no markers"
    );
    assert_eq!(
        bench_second_block("tiger", (2048, 2048), SecondKind::Bench(BenchKind::Zoom)),
        "bench-second/tiger-2048x2048/zoom; metal in place; b2b warm; no markers"
    );
    assert_eq!(
        bench_second_block(
            "paris",
            (2048, 2048),
            SecondKind::Bench(BenchKind::DeepZoom)
        ),
        "bench-second/paris-2048x2048/deep-zoom; metal in place; b2b warm; no markers"
    );
    for k in kinds_of("paris") {
        assert_eq!(SecondKind::Bench(*k).name(), k.name());
    }
    assert_eq!(SecondKind::Crossing.name(), "crossing");
}

/// The four `bench-second` units, over `bench`'s four in order, named
/// `bench-second:{unit}`; `--blocks bench-second` selects exactly them;
/// they are not in the default set.
#[test]
#[ignore = "g7"]
fn bench_second_units() {
    let names: Vec<String> = BENCH_SECOND_UNITS.iter().map(|u| u.name()).collect();
    let want: Vec<String> = BENCH_UNITS
        .iter()
        .map(|u| {
            let n = u.name();
            format!("bench-second:{}", n.strip_prefix("bench:").unwrap())
        })
        .collect();
    assert_eq!(
        names,
        [
            "bench-second:tiger-1280x800",
            "bench-second:tiger-2048x2048",
            "bench-second:paris-1280x800",
            "bench-second:paris-2048x2048",
        ]
    );
    assert_eq!(names, want);
    let a = |s: &[&str]| parse_run_args(&s.iter().map(|v| v.to_string()).collect::<Vec<_>>());
    let picked = a(&["--out", "d", "--blocks", "bench-second"]).unwrap();
    assert_eq!(picked.units, BENCH_SECOND_UNITS.to_vec());
    let one = a(&["--out", "d", "--blocks", "bench-second:paris-1280x800"]).unwrap();
    assert_eq!(one.units, vec![BENCH_SECOND_UNITS[2]]);
    let default = a(&["--out", "d"]).unwrap();
    assert!(!default.units.iter().any(|u| BENCH_SECOND_UNITS.contains(u)));
}

/// ‖L‖_F of a view's matrix.
fn norm(v: &View) -> f64 {
    let m = v.matrix();
    (((m[0][0] * m[0][0]) + (m[0][1] * m[0][1])) + ((m[1][0] * m[1][0]) + (m[1][1] * m[1][1])))
        .sqrt()
}

/// The layer's rule (design/017, "Levels in the layer"): with no level,
/// or a norm above it or at most a quarter of it, the smallest power of
/// two at least the norm; else the level.
fn next_level(level: Option<f64>, norm: f64) -> f64 {
    match level {
        Some(l) if norm <= l && norm > l / 4.0 => l,
        _ => {
            let mut p = 1.0f64;
            while p < norm {
                p *= 2.0;
            }
            while p / 2.0 >= norm {
                p /= 2.0;
            }
            p
        }
    }
}

/// `crossing_views` from each unit's home view (Tiger's home rectangle
/// 200 × 200, Paris's 1100 × 1062): home unchanged first; the second
/// view CROSS_ZOOM (4) times home's scale, no rotation, the surface's
/// centre fixed; ‖L‖_F of home a = √2 × scale = 5.66, 14.5, 1.065, 2.63
/// and of the second 4a = 22.6, 57.9, 4.26, 10.5; the alternation's
/// levels A, B, A, B: 8, 32, 16, 64, 2, 8, 4, 16, each frame a crossing.
#[test]
#[ignore = "g7"]
fn crossing_norms_and_levels() {
    assert_eq!(CROSS_ZOOM, 4.0);
    let tiger = [0.0, 0.0, 200.0, 200.0];
    let paris = [0.0, 0.0, 1100.0, 1062.0];
    for (what, rect, size, a_norm, levels) in [
        ("tiger 1280x800", tiger, (1280, 800), 5.66, [8.0, 32.0]),
        ("tiger 2048x2048", tiger, (2048, 2048), 14.48, [16.0, 64.0]),
        ("paris 1280x800", paris, (1280, 800), 1.065, [2.0, 8.0]),
        ("paris 2048x2048", paris, (2048, 2048), 2.633, [4.0, 16.0]),
    ] {
        let home = View::home(rect, size).unwrap();
        let [a, b] = crossing_views(home, size).unwrap_or_else(|| panic!("{what}: no views"));
        assert_eq!(a, home, "{what}: A is home");
        assert_eq!(b.scale, CROSS_ZOOM * home.scale, "{what}: B's scale");
        assert_eq!((b.angle, b.shear), (0.0, 0.0), "{what}: B's rotation");
        let c = [f64::from(size.0) / 2.0, f64::from(size.1) / 2.0];
        let p = [
            (c[0] - home.translation()[0]) / home.scale,
            (c[1] - home.translation()[1]) / home.scale,
        ];
        let q = b.apply(p);
        assert!(
            (q[0] - c[0]).abs() < 1e-6 && (q[1] - c[1]).abs() < 1e-6,
            "{what}: the centre moved to {q:?}"
        );
        let (na, nb) = (norm(&a), norm(&b));
        assert!((na - a_norm).abs() < 0.005, "{what}: |A| {na}");
        assert!((nb - 4.0 * a_norm).abs() < 0.02, "{what}: |B| {nb}");
        let mut level = None;
        for (i, v) in [a, b, a, b].iter().enumerate() {
            let l = next_level(level, norm(v));
            assert_eq!(l, levels[i % 2], "{what}: frame {i}'s level");
            if let Some(prev) = level {
                assert_ne!(l, prev, "{what}: frame {i} does not cross");
            }
            level = Some(l);
        }
    }
}
