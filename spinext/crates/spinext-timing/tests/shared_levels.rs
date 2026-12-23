// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `shared-levels` blocks' set-ups and timed frames (design/027
//! section 5, step s2) on `cpu` and `simd`, no GPU, macOS only: what each
//! frame uploads, releases and holds, by the stage's own counts, with the
//! setting off, at step s3's cap and at a cap of 0.
//!
//! The scene is `shared_common`'s snippet (viewBox 160 × 110, 12 fills, 7
//! without curves) on 300 × 200. A is home: scale 200/110 = 1.818, ‖L‖_F =
//! 2.571, level 4. B is A times 4 about the centre, level 16; its guard
//! rectangle covers the scene's x from 38.75 to 121.25 and y from 27.5 to
//! 82.5. The ring (x from 124) and the hexagon (x from 149), both without
//! curves, are out of it; every other fill meets it. So A asks for 12
//! paths, 7 without curves, and B for 10, 5 without.
//!
//! - `figures`: those numbers (not ignored: today's code).
//! - `rehearsals_by_hand`, `rehearsals_equal_frames_drawn_by_hand`,
//!   `a_set_up_forgets_what_came_before`, `zoom_has_no_set_up`: the
//!   snippet.
//! - `tiger_rehearsals`, `paris_rehearsals`: the bench scenes, against
//!   `shared_levels_common::wanted`; with a skip line where the file is
//!   not present.
//!
//! Each test's comment names the mutations it is meant to catch.

#![cfg(target_os = "macos")]

mod shared_common;
mod shared_levels_common;

use shared_common::{BENCH, bench, draw, second, snippet, without_curves};
use shared_levels_common::{CAP, DRAWS, Want, fresh_level, in_view, paris_figures, wanted};
use spinext_core::{SurfaceSize, TileSize};
use spinext_timing::demo::frame::{DemoScene, Stage};
use spinext_timing::demo::scenes::{BenchScene, PARIS, TIGER};
use spinext_timing::demo::view::{RendererKind, View};
use spinext_timing::workloads::bench::{BenchKind, crossing_views, scripted_views};
use spinext_timing::workloads::shared_levels::SharedKind;
use spinext_timing::workloads::shared_levels::blocks::{
    shared_rehearsal, shared_setup, shared_stage,
};

const DIMS: (u32, u32) = (300, 200);
const SIZE: SurfaceSize = SurfaceSize::new(300, 200);
const TILE: TileSize = TileSize::T16;
const KINDS: [RendererKind; 2] = [RendererKind::Cpu, RendererKind::Simd];

fn views(scene: &DemoScene) -> [View; 2] {
    let home = View::home(scene.home, DIMS).unwrap();
    crossing_views(home, DIMS).unwrap()
}

/// The module's figures by hand: from the culling rule, and from a stage
/// without the setting.
#[test]
fn figures() {
    let scene = snippet();
    let free = without_curves(&scene);
    assert_eq!((scene.desc.fills.len(), free.len()), (12, 7));
    for (view, level, paths, without) in [
        (views(&scene)[0], 4.0, 12, 7),
        (views(&scene)[1], 16.0, 10, 5),
    ] {
        let seen = in_view(&scene, &view, DIMS);
        assert_eq!(fresh_level(&view), level);
        assert_eq!(seen.len(), paths);
        assert_eq!(seen.intersection(&free).count(), without);
        let mut stage = second(RendererKind::Cpu, 1);
        let s = draw(&mut stage, &scene, &view, SIZE).unwrap().second;
        assert_eq!((s.level, s.uploaded, s.refused), (level, paths, 0));
    }
}

/// Every frame of each kind's set-up and its timed frame, by hand:
/// (uploaded, released, held, shared, retired by the cap).
///
/// Off, a frame uploads every path in its view and releases the other
/// level's. On, it uploads the 5 paths with curves, and of the rest those
/// not drawn since the clear: the timed frame of `out-seen` none, of
/// `in-cold` none (B sees fewer than A), of `out-cold` the 2 that B does
/// not see. At a cap of 0, B retires those 2 where A came before, and the
/// next A uploads them again.
///
/// Mutations caught: the setting not given to the stage; levels kept 2;
/// the set-ups swapped, or `out-seen`'s without A; the timed view drawn in
/// the set-up; the clear left out or made between the views;
/// `cap_retired` counting the left level's flats, or always 0.
#[test]
#[ignore = "sl2"]
fn rehearsals_by_hand() {
    type Row = [usize; 5];
    let cases: [(Option<u64>, SharedKind, &[Row]); 9] = [
        (
            None,
            SharedKind::InCold,
            &[[12, 0, 12, 0, 0], [10, 12, 10, 0, 0]],
        ),
        (
            None,
            SharedKind::OutCold,
            &[[10, 0, 10, 0, 0], [12, 10, 12, 0, 0]],
        ),
        (
            None,
            SharedKind::OutSeen,
            &[[12, 0, 12, 0, 0], [10, 12, 10, 0, 0], [12, 10, 12, 0, 0]],
        ),
        (
            Some(CAP),
            SharedKind::InCold,
            &[[12, 0, 12, 7, 0], [5, 5, 12, 7, 0]],
        ),
        (
            Some(CAP),
            SharedKind::OutCold,
            &[[10, 0, 10, 5, 0], [7, 5, 12, 7, 0]],
        ),
        (
            Some(CAP),
            SharedKind::OutSeen,
            &[[12, 0, 12, 7, 0], [5, 5, 12, 7, 0], [5, 5, 12, 7, 0]],
        ),
        (
            Some(0),
            SharedKind::InCold,
            &[[12, 0, 12, 7, 0], [5, 7, 10, 5, 2]],
        ),
        (
            Some(0),
            SharedKind::OutCold,
            &[[10, 0, 10, 5, 0], [7, 5, 12, 7, 0]],
        ),
        (
            Some(0),
            SharedKind::OutSeen,
            &[[12, 0, 12, 7, 0], [5, 7, 10, 5, 2], [7, 5, 12, 7, 0]],
        ),
    ];
    let scene = snippet();
    let views = views(&scene);
    for renderer in KINDS {
        for (cap, kind, want) in cases {
            let what = format!("{renderer:?}, {}, cap {cap:?}", kind.name());
            let mut stage = shared_stage(renderer, cap).unwrap();
            let got = shared_rehearsal(&mut stage, &scene, kind, &views, SIZE, TILE).unwrap();
            let rows: Vec<Row> = got
                .iter()
                .map(|c| {
                    let s = c.second;
                    let (uploaded, released) = (s.uploaded, s.flats_released);
                    [uploaded, released, s.flats_held, c.shared, c.cap_retired]
                })
                .collect();
            assert_eq!(rows, want, "{what}");

            // Every other count, the bytes held among them.
            let (_, draws) = DRAWS.into_iter().find(|d| d.0 == kind).unwrap();
            let got: Vec<Want> = got.iter().map(Want::of).collect();
            assert_eq!(got, wanted(&scene, &views, draws, DIMS, cap), "{what}");
            // The stage is left as the timed frame left it.
            let last = got.last().unwrap();
            assert_eq!(stage.level(), Some(last.level), "{what}");
            assert_eq!(stage.flats_shared(), last.shared, "{what}");
        }
    }
}

/// `shared_setup` is the rehearsal without its last frame, and the
/// rehearsal is the views drawn one after the other on a new stage: the
/// level and every count.
///
/// Mutations caught: a set-up of the rehearsal's own, other than the timed
/// loop's; a set-up that draws the timed view, or leaves a frame out.
#[test]
#[ignore = "sl2"]
fn rehearsals_equal_frames_drawn_by_hand() {
    let scene = snippet();
    let views = views(&scene);
    for cap in [None, Some(CAP), Some(0)] {
        for (kind, draws) in DRAWS {
            let what = format!("{}, cap {cap:?}", kind.name());
            let mut by_hand = second(RendererKind::Cpu, 1);
            by_hand.set_shared_levels(cap);
            let hand: Vec<_> = draws
                .iter()
                .map(|&i| {
                    let shot = draw(&mut by_hand, &scene, &views[i], SIZE).unwrap();
                    (shot.second, by_hand.flats_shared())
                })
                .collect();

            let mut stage = shared_stage(RendererKind::Cpu, cap).unwrap();
            let got = shared_rehearsal(&mut stage, &scene, kind, &views, SIZE, TILE).unwrap();
            let got: Vec<_> = got.iter().map(|c| (c.second, c.shared)).collect();
            assert_eq!(got, hand, "{what}: the rehearsal");

            let mut stage = shared_stage(RendererKind::Cpu, cap).unwrap();
            shared_setup(&mut stage, &scene, kind, &views, SIZE, TILE).unwrap();
            let left = (stage.second().unwrap(), stage.flats_shared());
            assert_eq!(left, hand[hand.len() - 2], "{what}: the set-up");
        }
    }
}

/// On a stage that drew both views before, twice over, and one that ran
/// another kind, each rehearsal's counts are a new stage's, and the
/// setting is still the stage's.
///
/// Mutations caught: a set-up without the clear (with the setting on every
/// curve-free path would be held already); a count of what was held before
/// a frame kept across the clear.
#[test]
#[ignore = "sl2"]
fn a_set_up_forgets_what_came_before() {
    let scene = snippet();
    let views = views(&scene);
    for cap in [None, Some(CAP), Some(0)] {
        for (kind, _) in DRAWS {
            let what = format!("{}, cap {cap:?}", kind.name());
            let run = |stage: &mut Stage, k| {
                shared_rehearsal(stage, &scene, k, &views, SIZE, TILE).unwrap()
            };
            let want = run(&mut shared_stage(RendererKind::Cpu, cap).unwrap(), kind);
            let mut used = shared_stage(RendererKind::Cpu, cap).unwrap();
            for v in [0, 1, 0, 1, 0] {
                draw(&mut used, &scene, &views[v], SIZE).unwrap();
            }
            assert_eq!(run(&mut used, kind), want, "{what}: after both views");
            for (other, _) in DRAWS {
                run(&mut used, other);
                assert_eq!(run(&mut used, kind), want, "{what}: after {other:?}");
            }
            assert_eq!(used.shared_levels(), cap, "{what}");
        }
    }
}

/// `zoom` has nothing to set up or rehearse: both refuse it, and draw
/// nothing. Its views, drawn in turn, stay at one level, so that with the
/// setting on or off no frame after the first uploads or releases a path.
///
/// Mutations caught: `zoom` given a set-up, and so a clear before each of
/// its frames.
#[test]
#[ignore = "sl2"]
fn zoom_has_no_set_up() {
    let scene = snippet();
    let home = View::home(scene.home, DIMS).unwrap();
    let views = scripted_views(BenchKind::Zoom, home, DIMS).unwrap();
    for cap in [None, Some(CAP), Some(0)] {
        let mut stage = shared_stage(RendererKind::Cpu, cap).unwrap();
        let kind = SharedKind::Zoom;
        assert!(shared_setup(&mut stage, &scene, kind, &views, SIZE, TILE).is_err());
        assert!(shared_rehearsal(&mut stage, &scene, kind, &views, SIZE, TILE).is_err());
        assert_eq!((stage.second(), stage.level()), (None, None));
        for (i, view) in [0, 1, 0, 1].map(|i| views[i]).iter().enumerate() {
            let s = draw(&mut stage, &scene, view, SIZE).unwrap().second;
            let first = if i == 0 { 12 } else { 0 };
            assert_eq!((s.uploaded, s.flats_released), (first, 0), "frame {i}");
            assert_eq!((s.placed, s.flats_held), (12, 12), "frame {i}");
        }
    }
}

/// `scene`'s rehearsals on `simd` as the bench loads it, with the setting
/// off and at s3's cap, against the counts from the loaded scene.
fn rehearsals(scene: &BenchScene, test: &str) -> Option<(DemoScene, [View; 2])> {
    let (scene, home) = bench(scene, BENCH, test)?;
    let dims = (BENCH.width, BENCH.height);
    let views = crossing_views(home, dims).unwrap();
    for cap in [None, Some(CAP)] {
        for (kind, draws) in DRAWS {
            let what = format!("{}, {}, cap {cap:?}", scene.name, kind.name());
            let mut stage = shared_stage(RendererKind::Simd, cap).unwrap();
            let got = shared_rehearsal(&mut stage, &scene, kind, &views, BENCH, TILE).unwrap();
            let got: Vec<Want> = got.iter().map(Want::of).collect();
            assert_eq!(got, wanted(&scene, &views, draws, dims, cap), "{what}");
        }
    }
    Some((scene, views))
}

/// Tiger has no path without a curve: nothing is shared, and the setting
/// changes no count.
///
/// Mutations caught: as `rehearsals_by_hand`; a path with a curve shared.
#[test]
#[ignore = "sl2"]
fn tiger_rehearsals() {
    let Some((scene, _)) = rehearsals(&TIGER, "tiger_rehearsals") else {
        return;
    };
    assert!(without_curves(&scene).is_empty());
}

/// Paris, with step s3's figures ([`paris_figures`]): with the setting on
/// the timed frames of `out-seen`, `in-cold` and `out-cold` upload 14,744,
/// about 5,840 and about 35,860 paths.
///
/// Mutations caught: as `rehearsals_by_hand`, at 50,620 paths.
#[test]
#[ignore = "sl2"]
fn paris_rehearsals() {
    if let Some((scene, views)) = rehearsals(&PARIS, "paris_rehearsals") {
        paris_figures(&scene, &views, (BENCH.width, BENCH.height));
    }
}
