// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017 step g1-t, `simd` through `FlatRenderer` (g1): the shared
//! cases of `spinext_testkit::flat_renderer` at 1, 2 and all threads,
//! each with a `simd` twin of the same thread count and `cpu` as the
//! reference; id exhaustion through `flat_store_mut`.
//!
//! Every test is ignored until step g1 implements the trait for `simd`
//! (`#[ignore = "g1"]`). The checks are themselves tested against
//! faulty renderers in `spinext-cpu/tests/flat_renderer.rs`.

use spinext_core::flat_renderer::{FlatId, FlatRenderer, FlatStore};
use spinext_core::{Error, FillRule, FlatPath};
use spinext_cpu::CpuRenderer;
use spinext_simd::SimdRenderer;
use spinext_testkit::flat_renderer::check_flat_all;

/// 1, 2 and every thread the machine offers.
fn thread_counts() -> Vec<usize> {
    vec![1, 2, SimdRenderer::new().threads()]
}

/// Every shared case on `simd` at each thread count, equal to `cpu`.
///
/// Mutations caught: `simd`'s `rasterize_placed` writing segments other
/// than `transform_flat`'s (a raster or frame differs from `cpu`'s);
/// its `rasterize_placed_all` retaining a pair before a failing one;
/// its store issuing ids out of order or again after a release.
#[test]
#[ignore = "g1"]
fn shared_cases() {
    for n in thread_counts() {
        let report = check_flat_all(
            &mut SimdRenderer::with_threads(n),
            &mut SimdRenderer::with_threads(n),
            &mut CpuRenderer::new(),
        );
        assert!(report.passed(), "{n} threads: {report}");
        assert!(report.cases > 500, "{n} threads: {report}");
    }
}

/// From `FlatStore::starting_at(u32::MAX - 1)`, one upload gets
/// `FlatId(u32::MAX - 1)` and the next is `FlatIdsExhausted`.
///
/// Mutations caught: `simd` not using its store's ids; exhaustion not
/// checked (the id wraps to 0).
#[test]
#[ignore = "g1"]
fn ids_exhausted() {
    let mut r = SimdRenderer::with_threads(2);
    *r.flat_store_mut() = FlatStore::starting_at(u32::MAX - 1);
    let f = FlatPath {
        rule: FillRule::NonZero,
        level: 1.0,
        bbox: [-1.0, 1.0, -1.0, 1.0],
        origin: [0.0, 0.0],
        half_extent: 1.0,
        exp: 0,
        q_max: [10, 10],
        points: vec![[0, 0], [10, 0], [10, 10], [0, 10]],
        subpath_ends: vec![4],
    };
    assert_eq!(r.upload_flat(&f), Ok(FlatId(u32::MAX - 1)));
    assert_eq!(r.upload_flat(&f), Err(Error::FlatIdsExhausted));
}
