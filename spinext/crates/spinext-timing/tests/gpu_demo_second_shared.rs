// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/027 step s1, the demo's use of shared flats on `metal`, the
//! twin of `demo_second_shared.rs`: macOS only and only with
//! `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a pass; with it a
//! Metal device is required). Each case plays the scripts of
//! `shared_common` on a `metal` stage with the setting and one without
//! ([`shared_common::run_pair`]: bytes, raster values, the frame,
//! `Built`, `SecondBuilt` less its flat counts, the renderer's flats
//! against the counts, `bound_overflows` 0), and on `cpu`, whose frames
//! and counts with the setting `metal`'s must equal.

#![cfg(target_os = "macos")]

mod shared_common;

use std::sync::{Mutex, PoisonError};

use shared_common::{
    BENCH, MULTI, NO_CAP, SIZE, Step, bench, changes, crossings, glyphs, run_pair, sequence,
    snippet, windows, without_curves,
};
use spinext_core::SurfaceSize;
use spinext_timing::demo::frame::DemoScene;
use spinext_timing::demo::scenes::{BenchScene, PARIS, TIGER};
use spinext_timing::demo::view::RendererKind;

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";

/// Held while a case uses the GPU, so that cases run one at a time.
static GPU: Mutex<()> = Mutex::new(());

fn gate(case: &str) -> bool {
    if std::env::var(REQUIRE_VAR).map_or(true, |v| v != "1") {
        eprintln!("SKIPPED: {case}: set {REQUIRE_VAR}=1 to run it");
        return false;
    }
    true
}

/// `steps` on `metal`, with and without the setting, then on `reference`
/// likewise: `metal`'s frames, counts and shared flats with it are
/// `reference`'s.
fn on_metal(
    what: &str,
    scene: &DemoScene,
    size: SurfaceSize,
    start: (u8, Option<u64>),
    steps: &[Step],
    stride: usize,
    reference: RendererKind,
) {
    let play = |kind| run_pair(what, kind, scene, size, start, steps, stride);
    let metal = play(RendererKind::Metal);
    // Not vacuous: whatever has a curve-free fill (Tiger has none) shares.
    let shares = !without_curves(scene).is_empty();
    assert_eq!(
        metal.iter().any(|s| s.2 > 0),
        shares,
        "{what}: shared flats"
    );
    assert_eq!(
        metal,
        play(reference),
        "{what}: metal against {reference:?}"
    );
}

/// The snippet's sequence at levels kept 1 and 2, without a cap and with
/// a cap of 0, whose thinning releases flats that earlier frames drew.
///
/// Mutations caught: as `frames_equal_with_and_without`; a shared flat
/// released while a queued fill still reads it; an arena slot of a
/// released shared flat reused under a held one.
#[test]
#[ignore = "sl1"]
fn gpu_frames_equal_with_and_without() {
    if !gate("gpu_frames_equal_with_and_without") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let scene = snippet();
    for kept in [1, 2] {
        for cap in [NO_CAP, 0] {
            let start = (kept, Some(cap));
            let cpu = RendererKind::Cpu;
            on_metal("sequence", &scene, SIZE, start, &sequence(), 1, cpu);
        }
    }
}

/// The setting changed between frames, across a clear and a switch to a
/// new `metal` renderer.
///
/// Mutations caught: as `frames_equal_across_changes_of_the_setting`.
#[test]
#[ignore = "sl1"]
fn gpu_frames_equal_across_changes_of_the_setting() {
    if !gate("gpu_frames_equal_across_changes_of_the_setting") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let scene = snippet();
    for kept in [1, 2] {
        let cpu = RendererKind::Cpu;
        on_metal("changes", &scene, SIZE, (kept, None), &changes(), 1, cpu);
    }
}

/// The multi-app scene, its instances clipped to their windows.
///
/// Mutations caught: as `multiapp_frames_equal_with_and_without`.
#[test]
#[ignore = "sl1"]
fn gpu_multiapp_frames_equal_with_and_without() {
    if !gate("gpu_multiapp_frames_equal_with_and_without") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let start = (1, Some(NO_CAP));
    let cpu = RendererKind::Cpu;
    on_metal("windows", &glyphs(), MULTI, start, &windows(), 1, cpu);
}

/// A bench scene at 1280 × 800 over its crossings, against `simd`, where
/// its file is present.
fn bench_case(case: &str, scene: &BenchScene, stride: usize) {
    if !gate(case) {
        return;
    }
    let Some((loaded, home)) = bench(scene, BENCH, case) else {
        return;
    };
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let start = (1, Some(NO_CAP));
    let steps = crossings(home, BENCH);
    let simd = RendererKind::Simd;
    on_metal(scene.name, &loaded, BENCH, start, &steps, stride, simd);
}

/// Tiger, every raster's value compared.
///
/// Mutations caught: as `gpu_frames_equal_with_and_without`.
#[test]
#[ignore = "sl1"]
fn gpu_tiger_frames_equal_with_and_without() {
    bench_case("gpu_tiger_frames_equal_with_and_without", &TIGER, 1);
}

/// Paris, every 256th raster's value compared, every pixel always.
///
/// Mutations caught: as `gpu_frames_equal_with_and_without`, with the
/// arena compacting around 35,876 shared flats.
#[test]
#[ignore = "sl1"]
fn gpu_paris_frames_equal_with_and_without() {
    bench_case("gpu_paris_frames_equal_with_and_without", &PARIS, 256);
}
