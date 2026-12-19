// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `simd` under the second preparation (design/016 step p3-3), at 1, 2
//! and all of the machine's threads: checks 7, 11 and 14 with the
//! adapter and 11 and 14 with the seeded-t adapter, mixed frames of R19
//! and R19b fills against `cpu` (raster values, P1, P2, whole frames),
//! the corpus under R19b against `cpu`, and `goldens-flat.txt`.

use spinext_cpu::CpuRenderer;
use spinext_simd::SimdRenderer;
use spinext_testkit::flat::{self, MIXED_SEEDS, prepare_second, prepare_second_shifted};

/// 1, 2 and every thread the machine offers.
fn renderers() -> Vec<(String, SimdRenderer)> {
    let all = SimdRenderer::new();
    vec![
        ("1 thread".to_owned(), SimdRenderer::with_threads(1)),
        ("2 threads".to_owned(), SimdRenderer::with_threads(2)),
        (format!("{} threads", all.threads()), all),
    ]
}

/// Checks 7, 11 and 14 with the adapter; 11 and 14 with the seeded-t
/// adapter (check 7 cannot take a nonzero t).
#[test]
fn checks_7_11_14_under_r19b() {
    for (name, mut r) in renderers() {
        let zero = flat::run_r19b_checks(prepare_second, &mut r, true);
        flat::assert_r19b_checks(&format!("simd {name}, t = 0"), &zero, true);
        let shifted = flat::run_r19b_checks(prepare_second_shifted, &mut r, false);
        flat::assert_r19b_checks(&format!("simd {name}, seeded t"), &shifted, false);
    }
}

/// Mixed frames: raster values, P1, P2 and frames equal `cpu`'s.
#[test]
fn mixed_frames_equal_cpu() {
    let mut cpu = CpuRenderer::new();
    for (name, mut r) in renderers() {
        let m = flat::check_mixed_frames(&mut r, &mut cpu, &MIXED_SEEDS);
        flat::assert_mixed_clean(&format!("simd {name}"), &m);
    }
}

/// The corpus under R19b: every scene equals `cpu`'s.
#[test]
fn corpus_equals_cpu() {
    let mut cpu = CpuRenderer::new();
    for (name, mut r) in renderers() {
        let c = flat::check_corpus_second(&mut r, &mut cpu);
        flat::assert_corpus_clean(&format!("simd {name}"), &c);
    }
}

/// `goldens-flat.txt` at tile sizes 4, 8 and 16.
#[test]
fn goldens_flat_match() {
    for (name, mut r) in renderers() {
        let g = flat::check_goldens_flat(&mut r);
        flat::assert_goldens_flat_clean(&format!("simd {name}"), &g);
    }
}
