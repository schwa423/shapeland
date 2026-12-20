// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo under the second preparation on `metal` (design/017, "Test
//! surfaces": g7's tests), macOS only and only with
//! `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a pass; with it a
//! Metal device is required), as `demo_frames2.rs`'s GPU case:
//!
//! - `gpu_second_frames_over_levels`: `demo_second.rs`'s level sequence
//!   (levels 2, 8, 16, 16, 4, 1) on `metal`, rendered in place, equal to
//!   `cpu`'s at every frame, and `bound_overflows()` 0 after it.
//!
//! Ignored until g7.

#![cfg(target_os = "macos")]

use spinext_core::{Color, SurfaceSize, Target, TileSize};
use spinext_metal::renderer::testing::Hooks;
use spinext_timing::demo::frame::{DemoRenderer, DemoScene, Preparation, Stage, load_scene};
use spinext_timing::demo::scenes::Home;
use spinext_timing::demo::view::{RendererKind, View};

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";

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

/// The sequence's scales and the levels the layer's rule gives them.
const SCALES: [f64; 6] = [1.0, 3.0, 10.0, 3.0, 2.0, 0.5];
const LEVELS: [f64; 6] = [2.0, 8.0, 16.0, 16.0, 4.0, 1.0];

fn snippet() -> DemoScene {
    load_scene("snippet", SNIPPET, Home::SceneSize, 1).unwrap()
}

/// The level sequence on `metal` under `Second`, each frame rendered in
/// place and its stale rasters released, equal byte for byte to a `cpu`
/// `Second` stage's frame; the levels as on `cpu`; after the sequence
/// and a `flush()`, `bound_overflows()` 0.
#[test]
#[ignore = "g7"]
fn gpu_second_frames_over_levels() {
    if std::env::var(REQUIRE_VAR).map_or(true, |v| v != "1") {
        eprintln!("SKIPPED: gpu_second_frames_over_levels: set {REQUIRE_VAR}=1 to run it");
        return;
    }
    let scene = snippet();
    let mut cpu = Stage::with_preparation(RendererKind::Cpu, Preparation::Second).unwrap();
    let mut metal =
        Stage::with_preparation(RendererKind::Metal, Preparation::Second).expect("a Metal device");
    for (i, &s) in SCALES.iter().enumerate() {
        let what = format!("frame {i} (scale {s})");
        let view = View::new(s, 0.0, [0.0, 0.0]).unwrap();
        let mut target = Target::new(SIZE);
        cpu.draw_into(&scene, &view, Color::WHITE, TileSize::T16, &mut target)
            .unwrap();
        let want = target.into_bytes();
        assert!(want.chunks(4).any(|p| p != [255; 4]), "{what}: blank");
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
        assert_eq!(metal.level(), Some(LEVELS[i]), "{what}: metal's level");
        assert_eq!(
            metal.second().map(|b| b.level),
            Some(LEVELS[i]),
            "{what}: metal's second()"
        );
        assert_eq!(cpu.level(), Some(LEVELS[i]), "{what}: cpu's level");
        if got != want {
            let n = got
                .chunks(4)
                .zip(want.chunks(4))
                .filter(|(a, b)| a != b)
                .count();
            panic!("{what}: metal differs from cpu in {n} pixels");
        }
    }
    let DemoRenderer::Metal(m) = metal.renderer() else {
        panic!("a metal stage");
    };
    m.flush();
    assert_eq!(m.bound_overflows(), 0, "bound_overflows");
}
