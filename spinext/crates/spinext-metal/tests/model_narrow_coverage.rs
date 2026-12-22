// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Step n3 on the CPU: composite's coverage of V = 64·p − a (p a row's
//! carry or an entry's prefix, a the entry's area or 0) in 32-bit
//! integers, against the model's 64-bit `coverage`.
//!
//! Passing today:
//! - `split_form_equals_coverage`: the form the audit states (a split
//!   into q = p − ⌊a / 64⌋ and ρ = a mod 64, q clamped under NonZero and
//!   reduced mod 64 under EvenOdd), written here in checked and wrapping
//!   i32 arithmetic, equals `coverage(64·p − a)` for both rules on every
//!   sample: an exhaustive window around the rules' thresholds, the
//!   boundary values of p and a (±2^24, ±2^25, ±2^26, 2016·2^20, the i32
//!   extremes) with their neighbours, and seeded pairs over all of i32.
//! - `a_raster_reaches_v_past_32_bits`: an open fill of 2^20 identical
//!   segments (R7's segment limit) has a carry of 2^25, so V = 2^31 to its
//!   right: 64·p itself does not fit an i32, and a 32-bit form must not
//!   form it.
//!
//! Ignored until step n3 fills in `coverage_32` (`#[ignore = "n3"]`, each
//! failing today at the skeleton's `todo!`):
//! - `coverage_32_equals_coverage`: the same samples against the model's
//!   `coverage_32`.
//!
//! Mutations of `coverage_32` the ignored test catches (each run on a
//! temporary implementation, CPU side only): the NonZero clamp at
//! [−31, 33] or at [−32, 32]; ρ and ⌊a / 64⌋ taken as the signed `a % 64`
//! and `a / 64`; V formed as 64·p − a in wrapping i32 under NonZero. Two
//! changes it does not catch are exact forms too, not mutations: q formed
//! by a wrapping subtraction without clamping p, and EvenOdd taking a
//! wrapping |64·p − a| before the reduction mod 4096 (a wrap moves V by
//! 2^32, a multiple of 4096, and the fold is symmetric).

use spinext_core::layout::{RULE_EVEN_ODD, RULE_NON_ZERO, Segment};
use spinext_metal::model::composite::{coverage, coverage_32};
use spinext_metal::model::rasterize;
use spinext_testkit::rng::Rng;

const RULES: [u32; 2] = [RULE_NON_ZERO, RULE_EVEN_ODD];

/// The audit's 32-bit form: checked arithmetic where no wrap is
/// intended, wrapping where only a residue is kept.
fn split_coverage(p: i32, a: i32, rule: u32) -> u8 {
    let rho = a & 63;
    let fa = a >> 6;
    let v = if rule == RULE_EVEN_ODD {
        // V mod 4096 from q mod 64; a wrap keeps every residue mod 2^32.
        let q64 = p.wrapping_sub(fa) & 63;
        let m = (64 * q64 - rho) & 4095;
        if m > 2048 { 4096 - m } else { m }
    } else {
        let pc = p.clamp(-(1 << 26), 1 << 26);
        let q = pc.checked_sub(fa).expect("q fits 32 bits");
        let qc = q.clamp(-32, 33);
        (64 * qc - rho).abs().min(2048)
    };
    ((255 * v + 1024) / 2048) as u8
}

/// p and a around every boundary that matters, with neighbours.
fn special() -> Vec<i32> {
    let mut base: Vec<i64> = vec![
        0,
        32,
        33,
        64,
        2016,
        2048,
        4096,
        1 << 24,
        1 << 25,
        1 << 26,
        1 << 30,
        2016 << 20,
        i64::from(i32::MAX),
    ];
    base.extend((1..=6).map(|k| 2048 * k));
    let mut out = Vec::new();
    for b in base {
        for s in [1, -1] {
            for d in -3..=3 {
                if let Ok(v) = i32::try_from(s * b + d) {
                    out.push(v);
                }
            }
        }
    }
    out.push(i32::MIN);
    out.sort_unstable();
    out.dedup();
    out
}

/// Every sample (p, a): the window, the special values crossed, seeded
/// pairs.
fn samples() -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    for p in -70..=70 {
        for a in -4200..=4200 {
            out.push((p, a));
        }
    }
    let sp = special();
    for &p in &sp {
        for &a in &sp {
            out.push((p, a));
        }
        for a in -130..=130 {
            out.push((p, a));
        }
    }
    let mut rng = Rng::new(0x0003_0001);
    for _ in 0..1_000_000 {
        let p = rng.next_u64() as i32;
        let a = rng.next_u64() as i32;
        out.push((p, a));
        // Small V around the thresholds, from large p and a.
        let small = rng.range(-5000, 5000) as i32;
        let pp = (rng.range(-(1 << 25), 1 << 25)) as i32;
        if let Ok(aa) = (pp as i64 * 64 - i64::from(small)).try_into() {
            out.push((pp, aa));
        }
    }
    out
}

#[track_caller]
fn check(name: &str, f: impl Fn(i32, i32, u32) -> u8) {
    for (p, a) in samples() {
        for rule in RULES {
            let want = coverage(64 * i64::from(p) - i64::from(a), rule);
            let got = f(p, a, rule);
            assert_eq!(got, want, "{name}: p {p}, a {a}, rule {rule}");
        }
    }
}

#[test]
fn split_form_equals_coverage() {
    check("the split form", split_coverage);
}

#[test]
#[ignore = "n3"]
fn coverage_32_equals_coverage() {
    check("coverage_32", coverage_32);
}

#[test]
fn a_raster_reaches_v_past_32_bits() {
    let n = spinext_core::limits::MAX_SEGMENTS_PER_FILL;
    let segments = vec![
        Segment {
            x0: 31,
            y0: 0,
            x1: 31,
            y1: 32,
        };
        n
    ];
    let (raster, _) = rasterize::rasterize(&segments, RULE_NON_ZERO);
    assert_eq!(raster.entries.len(), 1, "one pixel");
    let e = raster.entries[0];
    assert_eq!((e.i, e.cover, e.prefix), (0, 1 << 25, 1 << 25));
    assert_eq!(e.area, 62 << 25, "la + lb = 62");
    let v_right = 64 * i64::from(e.prefix);
    assert!(v_right > i64::from(i32::MAX), "V right of it is {v_right}");
    assert_eq!(coverage(v_right, RULE_NON_ZERO), 255);
    assert_eq!(coverage(v_right, RULE_EVEN_ODD), 0, "2^31 is 0 mod 4096");
}
