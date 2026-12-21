// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo with levels kept 2 (design/018 section 2 (a), "The demo",
//! and section 5, step h1), `cpu` and `simd` only, no GPU, macOS only.
//!
//! Two scenes, both `demo_frames2.rs`'s snippet: on 320 × 200 the level
//! sequence of `demo_second.rs` (scales 1, 3, 10, 3, 2, 0.5, ‖L‖_F =
//! √2·s: 1.41, 4.24, 14.1, 4.24, 2.83, 0.71), whose levels with levels
//! kept 2 are 2, 8 (kept 2), 16 (third level: 2 retired, kept 8), 16
//! (16 fits 4.24), 8 (16 does not fit 2.83; 8 fits it, and 8 = 16/2:
//! a reversal, kept 16), 1 (third level: 16 retired, kept 8); and on
//! 300 × 200 `crossing_kinds.rs`'s views A (level 4, 8 fills in view)
//! and B (level 16, 7 fills in view).
//!
//! - `kept_levels_and_counts_over_the_sequence`: levels and every
//!   `SecondBuilt` count over the sequence, against a model of the two
//!   held levels computed here from the scene; the renderer's held flats
//!   against `flats_held` and `flat_bytes_held` after every frame.
//! - `kept_frames_equal_across_renderers_and_a_fresh_stage`: `cpu`,
//!   `simd` and `simd` at 1 thread equal byte for byte and in
//!   `SecondBuilt` at every frame; each frame equal to a fresh stage at
//!   levels kept 1 primed at the frame's level (the level is an input:
//!   the kept level changes no pixel beyond what the level itself
//!   changes, design/018 "Bytes").
//! - `back_kinds_upload_nothing_at_levels_kept_2`: the back kinds'
//!   rehearsal on stages at levels kept 2: the timed frame a reversal,
//!   uploading and releasing nothing, both levels held; `simd` = `cpu`.
//! - `crossing_and_cold_kinds_at_levels_kept_1` (not ignored: today's
//!   behaviour): a new stage's levels kept is 1; on it the `crossing`
//!   block's check frames A, B, A and the cold kinds' rehearsals have
//!   design/017's counts.
//! - `stage_setting_survives_a_switch`, `stage_going_to_one_retires`,
//!   `stage_set_levels_kept_panics`, `first_preparation_unchanged`.
//!
//! Every case but `crossing_and_cold_kinds_at_levels_kept_1` needs h1's
//! code and is ignored until then (`#[ignore = "h1"]`).

#![cfg(target_os = "macos")]

use std::collections::BTreeSet;
use std::panic::{AssertUnwindSafe, catch_unwind};

use spinext_core::flat::validate_flat;
use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{Color, SurfaceSize, Target, TileSize, flatten};
use spinext_simd::SimdRenderer;
use spinext_testkit::scene::FillId;
use spinext_timing::demo::clip::{OVERSIZED_PX, transformed_box};
use spinext_timing::demo::frame::{
    Built, DemoRenderer, DemoScene, Preparation, SecondBuilt, Stage, load_scene,
};
use spinext_timing::demo::scenes::Home;
use spinext_timing::demo::view::{Guard, RendererKind, View, place};
use spinext_timing::workloads::bench::{SecondKind, crossing_views};
use spinext_timing::workloads::crossing::crossing_rehearsal;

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
const TILE: TileSize = TileSize::T16;

/// The sequence's scales, as `demo_second.rs`.
const SCALES: [f64; 6] = [1.0, 3.0, 10.0, 3.0, 2.0, 0.5];
/// Their levels with levels kept 2 (module doc).
const LEVELS_KEPT_2: [f64; 6] = [2.0, 8.0, 16.0, 16.0, 8.0, 1.0];

/// `crossing_kinds.rs`'s surface and the hand figures of its views.
const CROSS_DIMS: (u32, u32) = (300, 200);
const CROSS_SIZE: SurfaceSize = SurfaceSize::new(300, 200);
const LEVEL_A: f64 = 4.0;
const LEVEL_B: f64 = 16.0;
const IN_VIEW_A: usize = 8;
const IN_VIEW_B: usize = 7;

fn snippet() -> DemoScene {
    load_scene("snippet", SNIPPET, Home::SceneSize, 1).unwrap()
}

fn sequence() -> Vec<View> {
    SCALES
        .iter()
        .map(|&s| View::new(s, 0.0, [0.0, 0.0]).unwrap())
        .collect()
}

fn cross_views(scene: &DemoScene) -> [View; 2] {
    crossing_views(View::home(scene.home, CROSS_DIMS).unwrap(), CROSS_DIMS).unwrap()
}

/// A stage under `Second` at levels kept 1 (the default).
fn second(kind: RendererKind) -> Stage {
    Stage::with_preparation(kind, Preparation::Second).unwrap()
}

/// A stage under `Second` at levels kept 2.
fn kept2(kind: RendererKind) -> Stage {
    let mut stage = second(kind);
    stage.set_levels_kept(2);
    assert_eq!(stage.levels_kept(), 2);
    stage
}

/// `view` on `stage` into a fresh target of `size` on white: the
/// pixels, the frame and the stage's `second()`.
fn drawn(
    stage: &mut Stage,
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
) -> (Vec<u8>, Built, SecondBuilt) {
    let mut target = Target::new(size);
    let built = stage
        .draw_into(scene, view, Color::WHITE, TILE, &mut target)
        .unwrap();
    (
        target.into_bytes(),
        built,
        stage.second().expect("second()"),
    )
}

/// Panics naming how many pixels differ, unless equal.
fn same(got: &[u8], want: &[u8], what: &str) {
    assert_eq!(got.len(), want.len(), "{what}");
    if got != want {
        let n = got
            .chunks(4)
            .zip(want.chunks(4))
            .filter(|(a, b)| a != b)
            .count();
        panic!("{what}: {n} pixels differ");
    }
}

/// The fills `view` neither culls nor clips, as `demo_second.rs`
/// computes them (no rotation, shear or group clip).
fn kept(scene: &DemoScene, view: &View, size: SurfaceSize) -> BTreeSet<FillId> {
    assert_eq!((view.angle, view.shear), (0.0, 0.0));
    assert!(scene.desc.frame.groups.iter().all(|g| g.clip.is_none()));
    let g = Guard::around(view, (size.width, size.height))
        .rect(view)
        .unwrap();
    let m = view.matrix();
    let mut out = BTreeSet::new();
    for inst in &scene.desc.frame.instances {
        let a = scene.anchors[&inst.fill];
        let f = &scene.desc.fills[&inst.fill];
        let p = place(view, [a[0] + f64::from(inst.dx), a[1] + f64::from(inst.dy)]).unwrap();
        let Some(b) = transformed_box(&f.path, m) else {
            continue;
        };
        let c = [
            p.offset[0] as f64 + p.phase[0],
            p.offset[1] as f64 + p.phase[1],
        ];
        let misses = c[0] + b[2] < g[0] as f64
            || c[0] + b[0] > g[2] as f64
            || c[1] + b[3] < g[1] as f64
            || c[1] + b[1] > g[3] as f64;
        let oversized = b.iter().any(|v| v.abs() > OVERSIZED_PX);
        if !misses && !oversized {
            out.insert(inst.fill);
        }
    }
    out
}

/// The arena's bytes of `fill` flattened at `level`: 8n + 4·subpaths.
fn flat_bytes(scene: &DemoScene, fill: FillId, level: f64) -> u64 {
    let f = &scene.desc.fills[&fill];
    let flat = flatten(&f.path, f.rule, level).unwrap();
    let fig = validate_flat(&flat).unwrap();
    8 * u64::from(fig.segments) + 4 * u64::from(fig.subpaths)
}

/// The flats `stage`'s renderer (`cpu` or `simd`) holds, probed by
/// `flat_bytes` over every id below 4096 (the stores issue ids 0, 1, 2,
/// ... and never reuse one): how many and their Σ bytes.
fn renderer_flats(stage: &mut Stage) -> (usize, u64) {
    let r: &dyn FlatRenderer = match stage.renderer() {
        DemoRenderer::Cpu(r) => r,
        DemoRenderer::Simd(r) => r,
        DemoRenderer::Metal(_) => panic!("cpu or simd"),
    };
    let held: Vec<u64> = (0..4096)
        .filter_map(|i| r.flat_bytes(FlatId(i)).ok())
        .collect();
    (held.len(), held.iter().sum())
}

/// A held level of the model: its level and the fills it holds.
type Held = Option<(f64, BTreeSet<FillId>)>;

/// Over the sequence on `cpu` at levels kept 2: each frame's level as
/// the module doc derives it, and its counts against a model of the two
/// held levels: a frame at the current level adds its fills in view; at
/// the kept level the two swap (nothing released) and it adds them
/// there; at a third level the kept level's fills are released
/// (`flats_released` their number, the demo releasing every retiree at
/// once) and the current level becomes kept. `paths_uploaded` is the
/// frame's fills in view not held at its level; `flats_held` both
/// levels' fills; `flat_bytes_held` their Σ (8n + 4·subpaths) at each
/// level; `fills_placed` the fills in view (none refused). After every
/// frame the renderer holds exactly `flats_held` flats of
/// `flat_bytes_held` bytes (no leak). The reversal at frame 4 is pinned
/// by hand too: it releases nothing.
///
/// Mutations caught: the stage not passing levels kept to the layer;
/// a reversal releasing the level it leaves, or re-uploading; the
/// third level not releasing the kept one (renderer holding more).
#[test]
#[ignore = "h1"]
fn kept_levels_and_counts_over_the_sequence() {
    let scene = snippet();
    let mut stage = kept2(RendererKind::Cpu);
    let mut cur: Held = None;
    let mut kept_level: Held = None;
    for (i, view) in sequence().iter().enumerate() {
        let level = LEVELS_KEPT_2[i];
        let what = format!("frame {i} (scale {}, level {level})", SCALES[i]);
        let mut released = 0;
        match (&cur, &kept_level) {
            (Some((l, _)), _) if *l == level => {}
            (_, Some((l, _))) if *l == level => std::mem::swap(&mut cur, &mut kept_level),
            _ => {
                released = kept_level.take().map_or(0, |(_, s)| s.len());
                kept_level = cur.take();
                cur = Some((level, BTreeSet::new()));
            }
        }
        let in_view = kept(&scene, view, SIZE);
        let set = &mut cur.as_mut().unwrap().1;
        let uploaded = in_view.difference(set).count();
        set.extend(in_view.iter().copied());
        let held: usize = [&cur, &kept_level]
            .iter()
            .filter_map(|h| h.as_ref().map(|(_, s)| s.len()))
            .sum();
        let bytes: u64 = [&cur, &kept_level]
            .iter()
            .filter_map(|h| h.as_ref())
            .map(|(l, s)| s.iter().map(|&f| flat_bytes(&scene, f, *l)).sum::<u64>())
            .sum();

        let (_, built, s) = drawn(&mut stage, &scene, view, SIZE);
        assert_eq!(s.level, level, "{what}: level");
        assert_eq!(stage.level(), Some(level), "{what}: the stage's level");
        assert_eq!(s.placed, in_view.len(), "{what}: fills_placed");
        assert_eq!(s.refused, 0, "{what}: fills_refused");
        assert_eq!(built.frame.instances.len(), in_view.len(), "{what}");
        assert_eq!(s.uploaded, uploaded, "{what}: paths_uploaded");
        assert_eq!(s.flats_released, released, "{what}: flats_released");
        assert_eq!(s.flats_held, held, "{what}: flats_held");
        assert_eq!(s.flat_bytes_held, bytes, "{what}: flat_bytes_held");
        assert_eq!(
            renderer_flats(&mut stage),
            (held, bytes),
            "{what}: the renderer's flats"
        );
        if i == 4 {
            assert_eq!(s.flats_released, 0, "{what}: a reversal releases nothing");
        }
    }
}

/// `cpu`, `simd` and `simd` at 1 thread at levels kept 2 over the
/// sequence: equal byte for byte and in `second()` at every frame; and
/// each frame equal byte for byte to a fresh `cpu` stage at levels kept
/// 1 that first draws a view of scale 0.6·level (norm 0.85·level, so its
/// level is the frame's) and then the frame's view (its norm in (level/4,
/// level], so the level stays): design/018 claims bytes unchanged for a
/// given level sequence (R46), the kept level being no input of the
/// pixels.
///
/// Mutations caught: a reversal drawing a flat of the other level; the
/// kept level's flats placed under the current level's key.
#[test]
#[ignore = "h1"]
fn kept_frames_equal_across_renderers_and_a_fresh_stage() {
    let scene = snippet();
    let mut one = kept2(RendererKind::Simd);
    *one.renderer() = DemoRenderer::Simd(SimdRenderer::with_threads(1));
    let mut stages = [
        ("cpu", kept2(RendererKind::Cpu)),
        ("simd", kept2(RendererKind::Simd)),
        ("simd 1 thread", one),
    ];
    for (i, view) in sequence().iter().enumerate() {
        let level = LEVELS_KEPT_2[i];
        let what = format!("frame {i} (scale {})", SCALES[i]);
        let mut first: Option<(Vec<u8>, SecondBuilt)> = None;
        for (name, stage) in &mut stages {
            let (bytes, _, s) = drawn(stage, &scene, view, SIZE);
            assert_eq!(s.level, level, "{what} {name}");
            match &first {
                None => {
                    assert!(bytes.chunks(4).any(|p| p != [255; 4]), "{what}: blank");
                    first = Some((bytes, s));
                }
                Some((want, ws)) => {
                    same(&bytes, want, &format!("{what}: {name} against cpu"));
                    assert_eq!(&s, ws, "{what}: {name}'s second() against cpu");
                }
            }
        }
        let norm = std::f64::consts::SQRT_2 * SCALES[i];
        assert!(norm <= level && norm > level / 4.0, "{what}: in the band");
        let mut fresh = second(RendererKind::Cpu);
        let prime = View::new(0.6 * level, 0.0, [0.0, 0.0]).unwrap();
        drawn(&mut fresh, &scene, &prime, SIZE);
        let (bytes, _, s) = drawn(&mut fresh, &scene, view, SIZE);
        assert_eq!(s.level, level, "{what}: the fresh stage's level");
        same(
            &bytes,
            &first.as_ref().unwrap().0,
            &format!("{what}: the fresh stage at levels kept 1 against levels kept 2"),
        );
    }
}

/// The back kinds on stages at levels kept 2: `crossing-back-in`'s
/// set-up B, A leaves B's level (16) kept, so its timed B returns to it
/// (16 fits B's 10.285 and is f); `crossing-back-out`'s set-up A, B
/// leaves 4 kept, and A's 2.571 returns to it. The timed frame:
/// `paths_uploaded` 0, `flats_released` 0, its level the timed view's,
/// `fills_placed` its fills in view, `flats_held` 8 + 7 = 15 and
/// `flat_bytes_held` A's fills at 4 plus B's at 16; the renderer holds
/// exactly those; `simd` equal to `cpu`.
///
/// Mutations caught: the swap re-uploading or retiring; the kept level
/// left out of the counts.
#[test]
#[ignore = "h1"]
fn back_kinds_upload_nothing_at_levels_kept_2() {
    let scene = snippet();
    let views = cross_views(&scene);
    let [a, b] = views;
    let in_a = kept(&scene, &a, CROSS_SIZE);
    let in_b = kept(&scene, &b, CROSS_SIZE);
    assert_eq!((in_a.len(), in_b.len()), (IN_VIEW_A, IN_VIEW_B));
    let bytes: u64 = in_a
        .iter()
        .map(|&f| flat_bytes(&scene, f, LEVEL_A))
        .chain(in_b.iter().map(|&f| flat_bytes(&scene, f, LEVEL_B)))
        .sum();
    for (kind, level, n) in [
        (SecondKind::CrossingBackIn, LEVEL_B, IN_VIEW_B),
        (SecondKind::CrossingBackOut, LEVEL_A, IN_VIEW_A),
    ] {
        let what = kind.name();
        let mut cpu = kept2(RendererKind::Cpu);
        let s = crossing_rehearsal(&mut cpu, &scene, kind, &views, CROSS_SIZE, TILE).unwrap();
        assert_eq!(s.level, level, "{what}: level");
        assert_eq!(s.uploaded, 0, "{what}: paths_uploaded");
        assert_eq!(s.flats_released, 0, "{what}: flats_released");
        assert_eq!((s.placed, s.refused), (n, 0), "{what}: placed, refused");
        assert_eq!(s.flats_held, IN_VIEW_A + IN_VIEW_B, "{what}: flats_held");
        assert_eq!(s.flat_bytes_held, bytes, "{what}: flat_bytes_held");
        assert_eq!(
            renderer_flats(&mut cpu),
            (IN_VIEW_A + IN_VIEW_B, bytes),
            "{what}: the renderer's flats"
        );
        let mut simd = kept2(RendererKind::Simd);
        let t = crossing_rehearsal(&mut simd, &scene, kind, &views, CROSS_SIZE, TILE).unwrap();
        assert_eq!(t, s, "{what}: simd against cpu");
    }
}

/// A new stage is at levels kept 1. On new stages (as the `crossing`
/// block's check and the cold blocks run): the check frames A, B, A
/// upload 8, 7, 8, release 0, 8, 7 flats and hold 8, 7, 8; the cold
/// kinds' rehearsals upload the timed view's fills in view and release
/// the set-up level's (design/017's counts, every frame a cold crossing).
///
/// Mutations caught: the default levels kept 2.
#[test]
fn crossing_and_cold_kinds_at_levels_kept_1() {
    let scene = snippet();
    let views = cross_views(&scene);
    let [a, b] = views;
    let mut stage = second(RendererKind::Cpu);
    assert_eq!(stage.levels_kept(), 1, "the default");
    let want = [
        (LEVEL_A, IN_VIEW_A, 0, IN_VIEW_A),
        (LEVEL_B, IN_VIEW_B, IN_VIEW_A, IN_VIEW_B),
        (LEVEL_A, IN_VIEW_A, IN_VIEW_B, IN_VIEW_A),
    ];
    for (i, (view, w)) in [a, b, a].iter().zip(want).enumerate() {
        let (_, _, s) = drawn(&mut stage, &scene, view, CROSS_SIZE);
        assert_eq!(
            (s.level, s.uploaded, s.flats_released, s.flats_held),
            w,
            "check frame {i}"
        );
    }
    for (kind, level, n, released) in [
        (SecondKind::CrossingIn, LEVEL_B, IN_VIEW_B, IN_VIEW_A),
        (SecondKind::CrossingOut, LEVEL_A, IN_VIEW_A, IN_VIEW_B),
    ] {
        let mut stage = second(RendererKind::Cpu);
        let s = crossing_rehearsal(&mut stage, &scene, kind, &views, CROSS_SIZE, TILE).unwrap();
        assert_eq!(
            (s.level, s.uploaded, s.flats_released, s.flats_held),
            (level, n, released, n),
            "{}",
            kind.name()
        );
    }
}

/// `Stage::switch` keeps the stage's setting: a stage at 2 switched to
/// a new `cpu` renderer reports 2, and on the new renderer A, B, A makes
/// the last A a reversal (no upload, nothing released).
///
/// Mutations caught: the switch's new layer back at 1.
#[test]
#[ignore = "h1"]
fn stage_setting_survives_a_switch() {
    let scene = snippet();
    let [a, b] = cross_views(&scene);
    let mut stage = kept2(RendererKind::Cpu);
    drawn(&mut stage, &scene, &a, CROSS_SIZE);
    stage.switch(RendererKind::Cpu).unwrap();
    assert_eq!(stage.levels_kept(), 2, "after the switch");
    let (_, _, s) = drawn(&mut stage, &scene, &a, CROSS_SIZE);
    assert_eq!(s.uploaded, IN_VIEW_A, "the new renderer holds nothing");
    drawn(&mut stage, &scene, &b, CROSS_SIZE);
    let (_, _, s) = drawn(&mut stage, &scene, &a, CROSS_SIZE);
    assert_eq!(
        (s.level, s.uploaded, s.flats_released, s.flats_held),
        (LEVEL_A, 0, 0, IN_VIEW_A + IN_VIEW_B),
        "A after B at levels kept 2"
    );
}

/// A stage at 2 that drew A then B (A's 8 flats kept) goes to 1: it
/// reports 1; the next frame (B again) releases A's 8 flats, uploads
/// nothing and holds 7; the renderer then holds 7.
///
/// Mutations caught: `Stage::set_levels_kept` not reaching the layer.
#[test]
#[ignore = "h1"]
fn stage_going_to_one_retires() {
    let scene = snippet();
    let [a, b] = cross_views(&scene);
    let mut stage = kept2(RendererKind::Cpu);
    drawn(&mut stage, &scene, &a, CROSS_SIZE);
    let (_, _, s) = drawn(&mut stage, &scene, &b, CROSS_SIZE);
    assert_eq!(s.flats_held, IN_VIEW_A + IN_VIEW_B);
    stage.set_levels_kept(1);
    assert_eq!(stage.levels_kept(), 1);
    let (_, _, s) = drawn(&mut stage, &scene, &b, CROSS_SIZE);
    assert_eq!(
        (s.level, s.uploaded, s.flats_released, s.flats_held),
        (LEVEL_B, 0, IN_VIEW_A, IN_VIEW_B)
    );
    assert_eq!(renderer_flats(&mut stage).0, IN_VIEW_B);
}

/// `Stage::set_levels_kept` panics as the layer's does on a value other
/// than 1 or 2.
///
/// Mutations caught: the stage recording a value the layer refuses.
#[test]
#[ignore = "h1"]
fn stage_set_levels_kept_panics() {
    let mut stage = second(RendererKind::Cpu);
    stage.set_levels_kept(2);
    assert_eq!(stage.levels_kept(), 2);
    for n in [0u8, 3, u8::MAX] {
        let mut stage = second(RendererKind::Cpu);
        let r = catch_unwind(AssertUnwindSafe(|| stage.set_levels_kept(n)));
        assert!(r.is_err(), "set_levels_kept({n}) returned");
    }
}

/// Under the first preparation levels kept changes nothing drawn: a
/// `Stage::new` at 2 draws the sequence byte for byte as one at 1, with
/// as many fills prepared.
///
/// Mutations caught: the setting reaching the first preparation's path.
#[test]
#[ignore = "h1"]
fn first_preparation_unchanged() {
    let scene = snippet();
    let mut one = Stage::new(RendererKind::Cpu).unwrap();
    let mut two = Stage::new(RendererKind::Cpu).unwrap();
    two.set_levels_kept(2);
    assert_eq!(two.levels_kept(), 2);
    for (i, view) in sequence().iter().enumerate() {
        let mut t1 = Target::new(SIZE);
        let b1 = one
            .draw_into(&scene, view, Color::WHITE, TILE, &mut t1)
            .unwrap();
        let mut t2 = Target::new(SIZE);
        let b2 = two
            .draw_into(&scene, view, Color::WHITE, TILE, &mut t2)
            .unwrap();
        assert_eq!(b1.prepared, b2.prepared, "frame {i}: prepared");
        same(&t2.into_bytes(), &t1.into_bytes(), &format!("frame {i}"));
        assert_eq!(two.second(), None, "frame {i}: no second() under First");
    }
}
