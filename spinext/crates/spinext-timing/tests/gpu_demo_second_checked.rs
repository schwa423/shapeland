// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/018 step h2-t, the demo on `metal` (h2), the twin of
//! `demo_second_checked.rs`: macOS only and only with
//! `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a pass; with it a
//! Metal device is required).
//!
//! - `gpu_checked_frames_match_cpu`: the snippet's sequence of
//!   `demo_second_checked.rs` (levels 2, 2, 8, 8, 2, 8, 8: zoom, crossing
//!   and return frames) at levels kept 1 and 2 on `metal`, rendered in
//!   place, equal byte for byte and in `second()` to `cpu`; after every
//!   frame the renderer holds exactly the flats `flats_held` counts
//!   (each id probed with `flat_bytes`; the arena's live words times 4
//!   equal to `flat_bytes_held`); `bound_overflows` 0. `cpu`'s frames are
//!   pinned to the values recorded before h2 by `demo_second_checked.rs`.
//!
//! It holds before h2 as after it, so it is not ignored: it guards
//! `metal`'s overrides under the demo.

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
/// `demo_second_checked.rs`'s scales and their levels.
const SCALES: [f64; 7] = [1.0, 1.2, 3.0, 2.0, 1.2, 3.0, 3.3];
const LEVELS: [f64; 7] = [2.0, 2.0, 8.0, 8.0, 2.0, 8.0, 8.0];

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

/// A stage under `Second` at `kept` levels kept.
fn second(kind: RendererKind, kept: u8) -> Stage {
    let mut stage = Stage::with_preparation(kind, Preparation::Second).expect("a stage");
    stage.set_levels_kept(kept);
    assert_eq!(stage.levels_kept(), kept);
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

/// The sequence at levels kept 1 and 2 on `metal` (built, rendered in
/// place, stale rasters released) against `cpu`: bytes, `second()` and
/// level at every frame; the renderer's flats against `flats_held` and
/// `flat_bytes_held` after every frame; then `bound_overflows` 0.
///
/// Mutations caught: `metal`'s `upload_checked` storing figures or points
/// other than the witness's (a frame differs); its `rasterize_checked_all`
/// using another pair's bounds or refusing a fitting witness (a fill
/// missing, or the frame fails); an upload of a held path under a
/// checked request (the flats counted differ from the renderer's).
#[test]
fn gpu_checked_frames_match_cpu() {
    if !gate("gpu_checked_frames_match_cpu") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let scene = snippet();
    for kept in [1, 2] {
        let mut cpu = second(RendererKind::Cpu, kept);
        let mut metal = second(RendererKind::Metal, kept);
        for (i, &s) in SCALES.iter().enumerate() {
            let what = format!("levels kept {kept}, frame {i} (scale {s})");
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
            assert_eq!(ms.level, LEVELS[i], "{what}: metal's level");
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
        assert_eq!(
            m.bound_overflows(),
            0,
            "levels kept {kept}: bound_overflows"
        );
    }
}
