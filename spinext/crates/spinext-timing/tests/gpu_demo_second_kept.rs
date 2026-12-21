// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo with levels kept 2 on `metal` (design/018 section 2 (a) and
//! section 5, step h1), macOS only and only with
//! `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a pass; with it a
//! Metal device is required). The scenes and views are
//! `demo_second_kept.rs`'s.
//!
//! - `gpu_kept_sequence_matches_cpu`: the level sequence (levels 2, 8,
//!   16, 16, 8, 1 at levels kept 2: third levels at frames 2 and 5, a
//!   reversal at frame 4) on `metal`, rendered in place, equal byte for
//!   byte and in `second()` to `cpu` at levels kept 2; after every frame
//!   the renderer holds exactly the flats `flats_held` counts (each id
//!   probed with `flat_bytes`; the arena's live words times 4 equal to
//!   `flat_bytes_held`); `bound_overflows` 0.
//! - `gpu_back_kinds_at_levels_kept_2`: the back kinds' rehearsal on a
//!   `metal` stage at levels kept 2 equal to `cpu`'s, uploading nothing,
//!   the renderer holding both levels' flats and nothing else.
//!
//! The bench's back blocks (their `_T` items at levels kept 2) are
//! pinned by `gpu_crossing_kinds.rs`.
//!
//! Ignored until h1 (`#[ignore = "h1"]`).

#![cfg(target_os = "macos")]

use std::sync::{Mutex, PoisonError};

use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{Color, SurfaceSize, Target, TileSize};
use spinext_metal::renderer::testing::Hooks;
use spinext_timing::demo::frame::{
    DemoRenderer, DemoScene, Preparation, SecondBuilt, Stage, load_scene,
};
use spinext_timing::demo::scenes::Home;
use spinext_timing::demo::view::{RendererKind, View};
use spinext_timing::workloads::bench::{SecondKind, crossing_views};
use spinext_timing::workloads::crossing::crossing_rehearsal;

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";

/// Held while a case uses the GPU, so that cases run one at a time.
static GPU: Mutex<()> = Mutex::new(());

/// `demo_frames2.rs`'s snippet scene.
const SNIPPET: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 110">
  <rect x="9" y="11" width="47" height="31" fill="#b02818"/>
  <path d="M 64 14 C 108 0 118 52 72 58 Z" fill="#1848b8" stroke="#0c0c0c" stroke-width="3" stroke-linejoin="round"/>
  <g opacity="0.55">
    <ellipse cx="40" cy="74" rx="24" ry="15" fill="#18a038" fill-opacity="0.7"/>
    <path d="M 12 96 L 70 80 L 118 98" fill="none" stroke="#7a3c00" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/>
  </g>
  <path d="M 84 70 L 104 62 L 112 84 L 96 76" fill="none" stroke="#5a0090" stroke-width="2.25" stroke-linejoin="miter"/>
  <path d="M 124 12 h 26 v 60 h -26 Z M 130 24 h 14 v 36 h -14 Z" fill="#d89800" fill-rule="evenodd"/>
  <path d="M 120 100 Q 140 70 156 104 Z" fill="#006070"/>
</svg>"##;

const SIZE: SurfaceSize = SurfaceSize::new(320, 200);
const SCALES: [f64; 6] = [1.0, 3.0, 10.0, 3.0, 2.0, 0.5];
const LEVELS_KEPT_2: [f64; 6] = [2.0, 8.0, 16.0, 16.0, 8.0, 1.0];
const CROSS_DIMS: (u32, u32) = (300, 200);

fn gate(case: &str) -> bool {
    if std::env::var(REQUIRE_VAR).map_or(true, |v| v != "1") {
        eprintln!("SKIPPED: {case}: set {REQUIRE_VAR}=1 to run it");
        return false;
    }
    true
}

fn snippet() -> DemoScene {
    load_scene("snippet", SNIPPET, Home::SceneSize, 1).unwrap()
}

/// A stage under `Second` at levels kept 2.
fn kept2(kind: RendererKind) -> Stage {
    let mut stage = Stage::with_preparation(kind, Preparation::Second).expect("a stage");
    stage.set_levels_kept(2);
    assert_eq!(stage.levels_kept(), 2);
    stage
}

/// The flats the `metal` stage's renderer holds, probed by `flat_bytes`
/// over every id below 4096 (ids are issued 0, 1, 2, ... and never
/// reused): how many, their Σ bytes, and the arena's live words times 4.
fn metal_flats(stage: &mut Stage) -> (usize, u64, u64) {
    let DemoRenderer::Metal(m) = stage.renderer() else {
        panic!("a metal stage");
    };
    let held: Vec<u64> = (0..4096)
        .filter_map(|i| m.flat_bytes(FlatId(i)).ok())
        .collect();
    (held.len(), held.iter().sum(), 4 * m.arena_log().live)
}

/// The sequence at levels kept 2 on `metal` (built, rendered in place,
/// stale rasters released) against `cpu` at levels kept 2: bytes,
/// `second()` and level at every frame; the renderer's flats against
/// `flats_held` and `flat_bytes_held` after every frame, the third
/// levels (frames 2 and 5) and the reversal (frame 4) among them; then
/// `bound_overflows` 0.
#[test]
#[ignore = "h1"]
fn gpu_kept_sequence_matches_cpu() {
    if !gate("gpu_kept_sequence_matches_cpu") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let scene = snippet();
    let mut cpu = kept2(RendererKind::Cpu);
    let mut metal = kept2(RendererKind::Metal);
    for (i, &s) in SCALES.iter().enumerate() {
        let what = format!("frame {i} (scale {s}, level {})", LEVELS_KEPT_2[i]);
        let view = View::new(s, 0.0, [0.0, 0.0]).unwrap();
        let mut target = Target::new(SIZE);
        cpu.draw_into(&scene, &view, Color::WHITE, TileSize::T16, &mut target)
            .unwrap();
        let want = target.into_bytes();
        let built = metal.build(&scene, &view, SIZE, Color::WHITE).unwrap();
        let DemoRenderer::Metal(m) = metal.renderer() else {
            panic!("a metal stage");
        };
        let token = m
            .render_in_place(&built.frame, TileSize::T16, &built.frame.damage)
            .unwrap();
        let got = token.pixels();
        drop(token);
        metal.release(&built.stale).unwrap();
        let ms: SecondBuilt = metal.second().expect("metal's second()");
        assert_eq!(ms.level, LEVELS_KEPT_2[i], "{what}: metal's level");
        assert_eq!(cpu.second(), Some(ms), "{what}: second() against cpu");
        if got != want {
            let n = got
                .chunks(4)
                .zip(want.chunks(4))
                .filter(|(a, b)| a != b)
                .count();
            panic!("{what}: metal differs from cpu in {n} pixels");
        }
        let (n, bytes, live) = metal_flats(&mut metal);
        assert_eq!(n, ms.flats_held, "{what}: flats on the renderer");
        assert_eq!(bytes, ms.flat_bytes_held, "{what}: their bytes");
        assert_eq!(live, ms.flat_bytes_held, "{what}: the arena's live words");
    }
    let DemoRenderer::Metal(m) = metal.renderer() else {
        panic!("a metal stage");
    };
    m.flush();
    assert_eq!(m.bound_overflows(), 0, "bound_overflows");
}

/// The back kinds' rehearsal on `metal` at levels kept 2: equal to
/// `cpu`'s at levels kept 2; `paths_uploaded` 0; the renderer holds
/// exactly `flats_held` flats (A's and B's) of `flat_bytes_held` bytes;
/// `bound_overflows` 0 after a flush.
#[test]
#[ignore = "h1"]
fn gpu_back_kinds_at_levels_kept_2() {
    if !gate("gpu_back_kinds_at_levels_kept_2") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let scene = snippet();
    let home = View::home(scene.home, CROSS_DIMS).unwrap();
    let views = crossing_views(home, CROSS_DIMS).unwrap();
    let size = SurfaceSize::new(CROSS_DIMS.0, CROSS_DIMS.1);
    for k in [SecondKind::CrossingBackIn, SecondKind::CrossingBackOut] {
        let what = k.name();
        let mut cpu = kept2(RendererKind::Cpu);
        let want = crossing_rehearsal(&mut cpu, &scene, k, &views, size, TileSize::T16).unwrap();
        let mut metal = kept2(RendererKind::Metal);
        let got = crossing_rehearsal(&mut metal, &scene, k, &views, size, TileSize::T16)
            .unwrap_or_else(|e| panic!("{what}: {e}"));
        assert_eq!(got, want, "{what}: metal against cpu");
        assert_eq!(got.uploaded, 0, "{what}: paths_uploaded");
        let (n, bytes, live) = metal_flats(&mut metal);
        assert_eq!(n, got.flats_held, "{what}: flats on the renderer");
        assert_eq!(bytes, got.flat_bytes_held, "{what}: their bytes");
        assert_eq!(live, got.flat_bytes_held, "{what}: the arena's live words");
        let DemoRenderer::Metal(m) = metal.renderer() else {
            panic!("a metal stage");
        };
        m.flush();
        assert_eq!(m.bound_overflows(), 0, "{what}: bound_overflows");
    }
}
