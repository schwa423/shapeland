// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017 step g2-t, Tiger and Paris ("Test surfaces", "Tiger and
//! Paris"): the flat stage (step g3) and `metal`'s `FlatRenderer` (step
//! g4) on the bench units' fills at their zoom views A and B, read
//! through `bench_flat_fills`, the scene files' one reader (with
//! `SPINEXT_BENCH_SCENES` set; without it each case prints a skip line
//! and passes, unless `SPINEXT_REQUIRE_BENCH_SCENES=1`).
//!
//! GPU cases run as cases of `spinext-metal`'s GPU harness (its
//! `tests/harness`, included by path, described in its `gpu.rs`): each
//! in a child process under API and shader validation, killed at its
//! timeout, run only when `SPINEXT_REQUIRE_METAL=1` is set (D-21) and
//! otherwise printing a skip line and passing. The stage's and the
//! bounds' references are `spinext-metal/tests/flat_common`'s, included
//! by path.
//!
//! - `flat_scenes/stage_{unit}` (g3): per view, `run_flat_stage` equal
//!   to `flat_stage(flat_tables(..))`, the fills cut into chains of Σ P
//!   at most 2^21 in order.
//! - `flat_scenes/renderer_{unit}` (g4): every path uploaded, every
//!   fill of both views through `rasterize_placed_all`, raster values
//!   equal to `cpu`'s `rasterize` of `transform_flat`, and
//!   `bound_overflows()` 0 after `flush()`.
//! - [`bounds_hold_at_the_bench_views`] (g3, CPU only): P ≥ the actual
//!   pieces, I ≥ the items, the corner box ⊇ the vertices' box, per fill.
//!
//! Every test is ignored until the step that builds what it tests. Each
//! test's comment names the mutation it is meant to catch; every kernel
//! mutation named keeps each index in bounds and each loop bounded by
//! CPU-written data (D-21).

#![cfg(target_os = "macos")]

#[path = "../../spinext-metal/tests/flat_common/mod.rs"]
mod flat_common;
#[path = "../../spinext-metal/tests/harness/mod.rs"]
mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

const MIN: u64 = 60;

/// One unit's two views through the stage, and the model's run of them.
const STAGE: Duration = Duration::from_secs(15 * MIN);
/// One unit's two views on `metal` and `cpu`.
const RENDERER: Duration = Duration::from_secs(30 * MIN);

/// The units: Tiger and Paris at both sizes.
const UNITS: [&str; 4] = [
    "tiger-1280x800",
    "tiger-2048x2048",
    "paris-1280x800",
    "paris-2048x2048",
];

/// The child: runs the case its environment names, or nothing.
#[test]
fn child() {
    let Ok(case) = env::var(CASE_VAR) else {
        return;
    };
    cases::run(&case);
}

/// The stage equals the model on Tiger at 1280 × 800.
///
/// Mutations caught: the vertex rule's tie term dropped; the closing
/// segment to the subpath's second point; ⌊ for ⌈ in the item count;
/// `flat_expand`'s `first` off by one cell; the scan's block sums not
/// added (a chain of many scan blocks); each on the demo's own paths.
#[test]
#[ignore = "g3"]
fn stage_tiger_1280x800() {
    run_in_child("flat_scenes/stage_tiger-1280x800", STAGE);
}

/// As [`stage_tiger_1280x800`], Tiger at 2048².
#[test]
#[ignore = "g3"]
fn stage_tiger_2048x2048() {
    run_in_child("flat_scenes/stage_tiger-2048x2048", STAGE);
}

/// As [`stage_tiger_1280x800`], Paris at 1280 × 800: more than one chain.
#[test]
#[ignore = "g3"]
fn stage_paris_1280x800() {
    run_in_child("flat_scenes/stage_paris-1280x800", STAGE);
}

/// As [`stage_tiger_1280x800`], Paris at 2048².
#[test]
#[ignore = "g3"]
fn stage_paris_2048x2048() {
    run_in_child("flat_scenes/stage_paris-2048x2048", STAGE);
}

/// `metal`'s flat fills equal `cpu`'s on Tiger at 1280 × 800, with no
/// overflow.
///
/// Mutations caught: as [`stage_tiger_1280x800`], through the renderer;
/// P without its 3n term (a chain clamps: values differ, the count is
/// not 0); the flat queue's chains cut by actual pieces rather than Σ P.
#[test]
#[ignore = "g4"]
fn renderer_tiger_1280x800() {
    run_in_child("flat_scenes/renderer_tiger-1280x800", RENDERER);
}

/// As [`renderer_tiger_1280x800`], Tiger at 2048².
#[test]
#[ignore = "g4"]
fn renderer_tiger_2048x2048() {
    run_in_child("flat_scenes/renderer_tiger-2048x2048", RENDERER);
}

/// As [`renderer_tiger_1280x800`], Paris at 1280 × 800.
#[test]
#[ignore = "g4"]
fn renderer_paris_1280x800() {
    run_in_child("flat_scenes/renderer_paris-1280x800", RENDERER);
}

/// As [`renderer_tiger_1280x800`], Paris at 2048².
#[test]
#[ignore = "g4"]
fn renderer_paris_2048x2048() {
    run_in_child("flat_scenes/renderer_paris-2048x2048", RENDERER);
}

/// P ≥ the actual pieces, I ≥ the items and the corner box ⊇ the
/// vertices' box for every fill of both views of every unit (design/017
/// "Testing plan", "Bounds"; g0 measured the same on its own counts).
///
/// Mutations caught: P without its 3n term; I without ⌈9n/8⌉;
/// `bench_flat_fills` placing a fill other than the second preparation
/// does (a fill `validate_placed` refuses).
#[test]
#[ignore = "g3"]
fn bounds_hold_at_the_bench_views() {
    for unit in UNITS {
        let Some(fills) = cases::load(unit) else {
            return;
        };
        let mut checked = 0usize;
        for (v, view) in fills.views.iter().enumerate() {
            let failures: Vec<String> = view
                .iter()
                .filter_map(|&(i, placed)| {
                    let c = flat_common::case(
                        &format!("{unit} view {v} path {i}"),
                        fills.paths[i].clone(),
                        placed,
                    );
                    flat_common::bounds_hold(&c).err()
                })
                .collect();
            assert!(
                failures.is_empty(),
                "{unit} view {v}: {} fail:\n{}",
                failures.len(),
                failures.join("\n")
            );
            checked += view.len();
        }
        assert!(checked > 0, "{unit}: no fill");
    }
}

mod cases {
    use spinext_core::flat::{piece_bound, validate_flat};
    use spinext_core::flat_renderer::FlatRenderer;
    use spinext_core::{FlatPath, Placed, RasterId, Renderer, transform_flat};
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::model::flat::{flat_stage, flat_tables};
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, Stages};
    use spinext_timing::workloads::bench::BENCH_SCENES_VAR;
    use spinext_timing::workloads::flat_bounds::{BenchFlatFills, bench_flat_fills};

    use super::flat_common::{NO_RESERVE, assert_stage_eq};
    use super::harness::{NO_DEVICE, PASSED};

    /// The sort's capacity, 2^21 keys: a chain closes at this much Σ P.
    const PIECE_CAPACITY: u64 = 1 << 21;

    /// `unit`'s fills, or `None` (a skip line) when the scenes'
    /// directory is not named, unless `SPINEXT_REQUIRE_BENCH_SCENES=1`.
    pub fn load(unit: &str) -> Option<BenchFlatFills> {
        if std::env::var_os(BENCH_SCENES_VAR).is_none() {
            assert!(
                std::env::var_os("SPINEXT_REQUIRE_BENCH_SCENES").is_none_or(|v| v != "1"),
                "{BENCH_SCENES_VAR} is not set"
            );
            println!("{unit}: {BENCH_SCENES_VAR} is not set; skipped");
            return None;
        }
        Some(bench_flat_fills(unit).unwrap_or_else(|e| panic!("{unit}: {e}")))
    }

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        objc2::rc::autoreleasepool(|_| match case.rsplit_once('_') {
            Some(("flat_scenes/stage", unit)) => stage(unit),
            Some(("flat_scenes/renderer", unit)) => renderer(unit),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    fn metal() -> MetalRenderer {
        <MetalRenderer as Hooks>::with_stages(Stages::All).expect("a Metal device")
    }

    /// Chain lengths over `fills` in order, each chain closing before the
    /// fill that would take its Σ P past 2^21 (a fill past it alone).
    fn chains_by_bound(fills: &[(&FlatPath, Placed)]) -> Vec<usize> {
        let mut out = Vec::new();
        let (mut len, mut sum) = (0usize, 0u64);
        for (f, placed) in fills {
            let fig = validate_flat(f).expect("a valid path");
            let p = piece_bound(&fig, placed.a);
            if len > 0 && sum + p > PIECE_CAPACITY {
                out.push(len);
                (len, sum) = (0, 0);
            }
            len += 1;
            sum += p;
        }
        if len > 0 {
            out.push(len);
        }
        out
    }

    fn stage(unit: &str) {
        let Some(fills) = load(unit) else {
            return;
        };
        let mut r = metal();
        for (v, view) in fills.views.iter().enumerate() {
            let pairs: Vec<(&FlatPath, Placed)> =
                view.iter().map(|&(i, p)| (&fills.paths[i], p)).collect();
            let chains = chains_by_bound(&pairs);
            let got = r.run_flat_stage(&pairs, &chains);
            let want = flat_stage(flat_tables(&pairs, &chains, NO_RESERVE));
            assert_stage_eq(&format!("{unit} view {v}"), &got, &want);
            println!(
                "{unit} view {v}: {} fills, {} chains, {} slots",
                pairs.len(),
                chains.len(),
                got.segments.len()
            );
        }
    }

    fn renderer(unit: &str) {
        let Some(fills) = load(unit) else {
            return;
        };
        let mut r = metal();
        let ids: Vec<_> = fills
            .paths
            .iter()
            .map(|f| r.upload_flat(f).expect("valid"))
            .collect();
        let mut compared = 0usize;
        for (v, view) in fills.views.iter().enumerate() {
            let pairs: Vec<_> = view.iter().map(|&(i, p)| (ids[i], p)).collect();
            let rasters: Vec<RasterId> = r.rasterize_placed_all(&pairs).expect("valid");
            r.flush();
            assert_eq!(r.bound_overflows(), 0, "{unit} view {v}: bound_overflows");
            assert!(
                r.flush_log().flat_chains >= 1,
                "{unit} view {v}: no flat chain"
            );
            let mut cpu = CpuRenderer::new();
            for (&(i, placed), id) in view.iter().zip(rasters) {
                let want = cpu
                    .rasterize(&transform_flat(&fills.paths[i], &placed))
                    .expect("the reference rasterizes");
                let got = r.raster_value(id).expect("held");
                assert!(
                    got == cpu.raster_value(want).expect("held"),
                    "{unit} view {v} path {i}: differs from cpu's"
                );
                r.release(id).expect("held");
                cpu.release(want).expect("held");
                compared += 1;
            }
        }
        assert!(compared > 0, "{unit}: no fill");
    }
}
