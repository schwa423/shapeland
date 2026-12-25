// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/018 step h2-t, the demo (h2): section 3 makes the demo's
//! second preparation request its paths with `request_flat_checked` and
//! place them with `Make::PlacedChecked`; its frames and counts must not
//! change. `cpu` and `simd` only, no GPU, macOS only.
//!
//! On the snippet scene of `demo_frames2.rs` at 320 × 200, scales 1,
//! 1.2, 3, 2, 1.2, 3, 3.3 (‖L‖_F = √2·s: 1.41, 1.70, 4.24, 2.83, 1.70,
//! 4.24, 4.67), whose levels are 2, 2, 8, 8, 2, 8, 8 at levels kept 1
//! and 2 alike: the first frame, zoom frames (1, 3, 6), a crossing (2),
//! and returns (4 and 5: reversals to the kept level at levels kept 2,
//! cold crossings at 1).
//!
//! - `checked_frames_as_recorded`: at levels kept 1 and 2, `cpu`, `simd`
//!   at all threads and `simd` at 1 thread give at every frame the
//!   level by hand, byte-equal frames and equal `SecondBuilt`; each
//!   frame's FNV-1a hash and `SecondBuilt` equal those recorded here:
//!   `SecondBuilt` from the demo at `78cc801` (before h2), through the
//!   same public surface; the hashes from `cpu`'s frames on the coverage
//!   rule of design/034 (SPEC R24 to R26), which moves slanted edges and
//!   none of the counts.
//!
//! The test guards h2's change to the demo. `gpu_demo_second_checked.rs`
//! is its `metal` twin.

#![cfg(target_os = "macos")]

use spinext_core::{Color, SurfaceSize, Target, TileSize};
use spinext_simd::SimdRenderer;
use spinext_testkit::hash::fnv1a64;
use spinext_timing::demo::frame::{
    DemoRenderer, DemoScene, Preparation, SecondBuilt, Stage, load_scene,
};
use spinext_timing::demo::scenes::Home;
use spinext_timing::demo::view::{RendererKind, View};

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

/// The sequence's scales.
const SCALES: [f64; 7] = [1.0, 1.2, 3.0, 2.0, 1.2, 3.0, 3.3];
/// Their levels at levels kept 1 and 2: 2 is the smallest power of two
/// at least 1.41; 1.70 is in (2/4, 2]; 4.24 is past 2, giving 8; 2.83 is
/// in (8/4, 8]; 1.70 is not, and 2 is the fresh level (and, at levels
/// kept 2, the kept one); 4.24 gives 8 (the kept one at levels kept 2);
/// 4.67 is in (2, 8].
const LEVELS: [f64; 7] = [2.0, 2.0, 8.0, 8.0, 2.0, 8.0, 8.0];

/// A frame as recorded: the FNV-1a hash of its bytes and its
/// `SecondBuilt` (level; placed, placed_segments, refused, uploaded,
/// flats_released, flats_held; flat_bytes_held).
///
/// Read by hand from the tables: every frame places all 8 fills (none
/// refused); a frame that keeps its level uploads nothing; at levels kept
/// 1 every level change uploads 8 and releases the 8 left; at levels kept
/// 2 the first change to 8 keeps level 2's 8 (16 held, 2424 + 4416 =
/// 6840 bytes) and the returns (frames 4 and 5) upload and release
/// nothing; frames 1 and 4 (scale 1.2, level 2) and 2 and 5 (scale 3,
/// level 8) are the same bytes.
type Recorded = (u64, f64, [usize; 6], u64);

/// The frames at levels kept 1: the hashes of `cpu`'s frames on
/// design/034's rule, the rest recorded at `78cc801`.
const RECORDED_KEPT_1: [Recorded; 7] = [
    (8948152216114287054, 2.0, [8, 298, 0, 8, 0, 8], 2424),
    (4888044484634478009, 2.0, [8, 298, 0, 0, 0, 8], 2424),
    (8050976760751965619, 8.0, [8, 547, 0, 8, 8, 8], 4416),
    (6706897715846536247, 8.0, [8, 547, 0, 0, 0, 8], 4416),
    (4888044484634478009, 2.0, [8, 298, 0, 8, 8, 8], 2424),
    (8050976760751965619, 8.0, [8, 547, 0, 8, 8, 8], 4416),
    (17551244940191926055, 8.0, [8, 547, 0, 0, 0, 8], 4416),
];

/// The frames at levels kept 2: as [`RECORDED_KEPT_1`]. The hashes are the
/// same, since the levels are.
const RECORDED_KEPT_2: [Recorded; 7] = [
    (8948152216114287054, 2.0, [8, 298, 0, 8, 0, 8], 2424),
    (4888044484634478009, 2.0, [8, 298, 0, 0, 0, 8], 2424),
    (8050976760751965619, 8.0, [8, 547, 0, 8, 0, 16], 6840),
    (6706897715846536247, 8.0, [8, 547, 0, 0, 0, 16], 6840),
    (4888044484634478009, 2.0, [8, 298, 0, 0, 0, 16], 6840),
    (8050976760751965619, 8.0, [8, 547, 0, 0, 0, 16], 6840),
    (17551244940191926055, 8.0, [8, 547, 0, 0, 0, 16], 6840),
];

fn snippet() -> DemoScene {
    load_scene("snippet", SNIPPET, Home::SceneSize, 1).unwrap()
}

/// A stage under `Second` at `kept` levels kept.
fn second(kind: RendererKind, kept: u8) -> Stage {
    let mut stage = Stage::with_preparation(kind, Preparation::Second).unwrap();
    stage.set_levels_kept(kept);
    assert_eq!(stage.levels_kept(), kept);
    stage
}

/// `cpu`, `simd` at its default threads and `simd` at 1 thread, each
/// under `Second` at `kept` levels kept.
fn three_stages(kept: u8) -> [(&'static str, Stage); 3] {
    let mut one = second(RendererKind::Simd, kept);
    *one.renderer() = DemoRenderer::Simd(SimdRenderer::with_threads(1));
    one.set_levels_kept(kept);
    [
        ("cpu", second(RendererKind::Cpu, kept)),
        ("simd", second(RendererKind::Simd, kept)),
        ("simd 1 thread", one),
    ]
}

/// `s` as a [`Recorded`] with hash `h`.
fn recorded(h: u64, s: &SecondBuilt) -> Recorded {
    (
        h,
        s.level,
        [
            s.placed,
            s.placed_segments,
            s.refused,
            s.uploaded,
            s.flats_released,
            s.flats_held,
        ],
        s.flat_bytes_held,
    )
}

/// The sequence on the three stages at `kept` levels kept: the frames as
/// [`Recorded`], after checking the levels by hand and the stages equal.
fn run(kept: u8) -> Vec<Recorded> {
    let scene = snippet();
    let mut stages = three_stages(kept);
    let mut out = Vec::new();
    for (i, &s) in SCALES.iter().enumerate() {
        let what = format!("levels kept {kept}, frame {i} (scale {s})");
        let view = View::new(s, 0.0, [0.0, 0.0]).unwrap();
        let mut first: Option<(Vec<u8>, SecondBuilt)> = None;
        for (name, stage) in &mut stages {
            let mut target = Target::new(SIZE);
            stage
                .draw_into(&scene, &view, Color::WHITE, TileSize::T16, &mut target)
                .unwrap_or_else(|e| panic!("{what} {name}: {e}"));
            let bytes = target.into_bytes();
            let sb = stage.second().expect("second()");
            assert_eq!(sb.level, LEVELS[i], "{what} {name}: level");
            match &first {
                None => first = Some((bytes, sb)),
                Some((b, f)) => {
                    assert_eq!(&sb, f, "{what}: {name}'s second() against cpu's");
                    assert!(&bytes == b, "{what}: {name}'s frame against cpu's");
                }
            }
        }
        let (bytes, sb) = first.expect("three stages");
        out.push(recorded(fnv1a64(&bytes), &sb));
    }
    out
}

/// The frames and counts at levels kept 1 and 2 as recorded, equal on
/// `cpu` and `simd`.
///
/// Mutations caught: the demo's checked requests refusing a path the
/// unchecked ones accepted (the witness's level not the frame's: a
/// fill falls back to R19, `refused` and the bytes change); a placement
/// placed under another fill's witness (bytes change); `request_flat`
/// or `request_flat_checked` uploading a held path again (`uploaded`
/// changes on a zoom or a return frame); `rasterize_checked_all` on
/// `cpu` or `simd` dropping a pair.
#[test]
fn checked_frames_as_recorded() {
    assert_eq!(run(1), RECORDED_KEPT_1, "levels kept 1");
    assert_eq!(run(2), RECORDED_KEPT_2, "levels kept 2");
}
