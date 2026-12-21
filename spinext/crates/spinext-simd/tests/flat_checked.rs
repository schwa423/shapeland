// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/018 step h2-t, `simd` (h2): the shared case of
//! `spinext_testkit::flat_checked` on `simd`, whose `upload_checked` and
//! `rasterize_checked_all` are the trait's default bodies, at 1, 2 and
//! all threads, each with a `simd` twin of the same thread count. The
//! check itself is tested against faulty renderers in
//! `spinext-cpu/tests/flat_checked.rs`.
//!
//! The check makes its witnesses with `CheckedFlat::new` and
//! `CheckedPlaced::new`, so the test is ignored until h2 implements them
//! (`#[ignore = "h2"]`).

use spinext_simd::SimdRenderer;
use spinext_testkit::flat_checked::{CHECKED_SEEDS, check_flat_checked};

/// The shared case on `simd` at each thread count and seed.
///
/// Mutations caught: `simd` overriding `upload_checked` with a path or
/// id other than `upload_flat`'s; `simd` overriding
/// `rasterize_checked_all` with pairs dropped, reordered, or a witness
/// that does not fit accepted.
#[test]
#[ignore = "h2"]
fn shared_case() {
    for n in [1, 2, SimdRenderer::new().threads()] {
        for seed in CHECKED_SEEDS {
            let report = check_flat_checked(
                &mut SimdRenderer::with_threads(n),
                &mut SimdRenderer::with_threads(n),
                seed,
            );
            assert!(report.passed(), "{n} threads, seed {seed:#x}: {report}");
            assert!(report.cases > 40, "{n} threads, seed {seed:#x}: {report}");
        }
    }
}
