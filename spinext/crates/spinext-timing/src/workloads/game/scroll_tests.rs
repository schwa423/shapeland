// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `game`'s `snap` and `phase`, and its paced blocks (design/020 step a9).
//! The tests that draw do so on 64 × 20 ([`SMALL`]) from a picture of the
//! tests' own ([`art`]), and run only with `SPINEXT_REQUIRE_METAL=1`.
//!
//! `remade`'s frames, which [`super::tests`] holds to `simd`'s, are what
//! `phase` must equal and what `snap` is read against. No test depends on
//! the machine's speed, and none waits longer than six slots of 8.33 ms.

use std::collections::BTreeSet;

use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Color, Fill, FillRule, Instance, Path, PathCommand, Point, RasterId, SurfaceSize, TileSize,
    Transform,
};
use spinext_metal::renderer::testing::Hooks;

use super::*;
use crate::workloads::app_counts::{RatioPair, ratio_pairs};
use crate::workloads::host::{Frames, Host, Pace};
use crate::workloads::{GAME_UNITS, Params, Unit};

const TILE: TileSize = TileSize::T16;
/// The layers' pitches are 8, 9, 10, 11 and 12 px: with `remade`'s camera
/// every layer has come to draw another copy first by frame 28, and layer 5
/// by frame 7.
const SMALL: SurfaceSize = SurfaceSize::new(64, 20);

/// The frames of a test that goes until every layer has wrapped.
const WRAPPED: u64 = 30;

fn gpu(test: &str) -> bool {
    if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
        println!("SKIPPED: {test}: SPINEXT_REQUIRE_METAL is not set");
        return false;
    }
    true
}

/// 182 fills in the left half of a square of 200 units: boxes and triangles
/// 16 to 48 units wide, every third one translucent. The right half is
/// empty, so that a layer shows through those before it.
fn art() -> Art {
    let fills = (0..182u32)
        .map(|i| {
            let r = 8.0 + f64::from(i * 7 % 17);
            let x = (3.0 + 7.0 * f64::from(i % 14)).clamp(r + 1.0, 99.0 - r);
            let y = (5.0 + 15.8 * f64::from(i / 14)).clamp(r + 1.0, 199.0 - r);
            let mut commands = vec![
                PathCommand::MoveTo(Point::new(-r, -r)),
                PathCommand::LineTo(Point::new(r, -r)),
                PathCommand::LineTo(Point::new(0.6 * r, r)),
            ];
            if i % 2 == 0 {
                commands.push(PathCommand::LineTo(Point::new(-r, r)));
            }
            commands.push(PathCommand::Close);
            let a = if i % 3 == 0 { 128 } else { 255 };
            let c = |n: u32| (i * n % (a + 1)) as u8;
            ArtFill {
                fill: Fill {
                    path: Path { commands },
                    rule: FillRule::NonZero,
                    transform: Transform::IDENTITY,
                },
                anchor: [x, y],
                color: Color::new(c(37), c(91), c(53), a as u8),
                opacity: if i % 5 == 0 { 200 } else { 255 },
            }
        })
        .collect();
    Art { fills }
}

fn scene(hills: bool) -> Scene {
    Scene {
        size: SMALL,
        art: art(),
        hills,
    }
}

fn b2b(policy: Policy) -> GameBlock {
    GameBlock {
        policy,
        pace: GamePace::B2b,
    }
}

/// One frame as the host runs it.
#[track_caller]
fn step(w: &mut GameFrames, what: &str) {
    w.setup().unwrap_or_else(|e| panic!("{what}: setup: {e}"));
    w.frame().unwrap_or_else(|e| panic!("{what}: frame: {e}"));
}

/// The rasters the renderer holds, of the ids below `below`.
fn held(w: &mut GameFrames, below: u32) -> BTreeSet<RasterId> {
    let r = w.metal();
    (0..below)
        .map(RasterId)
        .filter(|&id| r.ready_at(id).is_ok())
        .collect()
}

/// How many paths the renderer holds.
fn paths(w: &mut GameFrames) -> usize {
    let r = w.metal();
    (0..2000)
        .filter(|&i| r.flat_bytes(FlatId(i)).is_ok())
        .count()
}

/// The pixels that differ in any channel.
fn differing(a: &[u8], b: &[u8]) -> usize {
    assert_eq!((a.len(), b.len()), (64 * 20 * 4, 64 * 20 * 4));
    (0..64 * 20)
        .filter(|i| a[4 * i..4 * i + 4] != b[4 * i..4 * i + 4])
        .count()
}

// ------------------------------------------------- names, plans and pairs

/// A unit's ten blocks by section 6's names: four policies back to back,
/// and all but `snap` at each of two periods.
///
/// READING: [`game_blocks`]' order.
///
/// Catches: a paced `snap`; a block left out or twice; `paced 16.67 ms`;
/// `phase` away from the `snap` it is read over; the periods swapped.
#[test]
fn ten_blocks_a_unit_and_snap_back_to_back_only() {
    for unit in GAME_UNITS {
        let Unit::Game(unit) = unit else {
            panic!("{unit:?}");
        };
        let names: Vec<String> = game_blocks().iter().map(|b| b.name(unit)).collect();
        let want = [
            "whole; metal in place; b2b warm",
            "remade; metal in place; b2b warm",
            "snap; metal in place; b2b warm",
            "phase; metal in place; b2b warm",
            "whole; metal in place; paced 16.7 ms",
            "remade; metal in place; paced 16.7 ms",
            "phase; metal in place; paced 16.7 ms",
            "whole; metal in place; paced 8.33 ms",
            "remade; metal in place; paced 8.33 ms",
            "phase; metal in place; paced 8.33 ms",
        ]
        .map(|b| format!("game/{unit}/{b}"));
        assert_eq!(names, want);
    }
}

/// What the host is asked for: back to back `b2b_samples` frames; paced,
/// `paced_frames` after `paced_warmup`, a frame every 16,666,667 or
/// 8,333,333 ns as the name says, whatever `period_ns` is.
///
/// READING: [`GameBlock::plan`]'s.
///
/// Catches: the parameters' period for the block's own; the samples of the
/// other pace; the warm-up counted in the frames.
#[test]
#[ignore = "a9"]
fn a_paced_block_keeps_its_own_period() {
    let p = Params {
        b2b_samples: 5,
        paced_frames: 7,
        paced_warmup: 11,
        period_ns: 1_000_000,
        ..Params::default()
    };
    for block in game_blocks() {
        let name = block.name("1920x1080");
        let (pace, frames) = block.plan(&p);
        let got = match pace {
            Pace::B2b => (0, 0, frames),
            Pace::Paced { period_ns, warmup } => (period_ns, warmup, frames),
            Pace::Display { .. } => panic!("{name}: a display's pace"),
        };
        let want = match name.rsplit("; ").next().unwrap() {
            "b2b warm" => (0, 0, 5),
            "paced 16.7 ms" => (16_666_667, 11, 7),
            "paced 8.33 ms" => (8_333_333, 11, 7),
            other => panic!("{other}"),
        };
        assert_eq!(got, want, "{name}");
    }
}

/// `ratio_pairs()` holds section 7's `phase` over `snap` for each unit, back
/// to back, once.
///
/// READING: [`phase_over_snap`]'s units and rows.
///
/// Catches: `snap` over `phase`; `phase` over `remade`; a unit left out; a
/// paced `phase`, which has no `snap` beside it.
#[test]
#[ignore = "a9"]
fn phase_is_read_over_snap() {
    let got: Vec<RatioPair> = ratio_pairs()
        .into_iter()
        .filter(|p| p.num.starts_with("game/") && !p.num.contains("/whole;"))
        .collect();
    let want = ["1920x1080", "3840x2160", "hills-1920x1080"].map(|unit| RatioPair {
        num: format!("game/{unit}/phase; metal in place; b2b warm"),
        den: format!("game/{unit}/snap; metal in place; b2b warm"),
        rows: ["frame_wall", "frame_cpu", "gpu_frame"]
            .map(String::from)
            .into(),
    });
    assert_eq!(got, want);
}

// ----------------------------------------------------------------- offsets

/// `snap` and `phase` move with `remade`'s camera, and with it every offset
/// is an exact quarter of a pixel, at the units' sizes and the tests': the
/// layers' shares of 2.5 px are 0.25, 0.5, 0.75, 1.25 and 1.75, their
/// starts and pitches, the playfield's columns and W are whole. The
/// fractions a layer, a hill and the playfield come to over the wave are
/// those `phase` holds sets for, no fewer and no more: two of layer 2 and
/// of the playfield, four of each other layer.
///
/// Catches: `whole`'s camera; a set missing, or one that no frame uses
/// (four for layer 2); fractions of the camera's way in place of the
/// offset's, which is to the left.
#[test]
#[ignore = "a9"]
fn the_offsets_are_the_quarters_that_are_held() {
    for f in 0..=128 {
        let want = 2.5 * if f <= 64 { f as f64 } else { (128 - f) as f64 };
        assert_eq!(camera(Policy::Snap, f), want, "snap {f}");
        assert_eq!(camera(Policy::Phase, f), want, "phase {f}");
    }
    // Quarters past a whole pixel, exactly, over the wave.
    let seen = |x: &dyn Fn(f64) -> f64| -> Vec<f64> {
        let quarters: BTreeSet<i64> = (0..=64)
            .map(|n| {
                let q = 4.0 * x(2.5 * n as f64);
                assert_eq!(q.fract(), 0.0, "step {n}: {q} quarters");
                (q as i64).rem_euclid(4)
            })
            .collect();
        quarters.into_iter().map(|q| q as f64 / 4.0).collect()
    };
    let two = vec![0.0, 0.5];
    let four = vec![0.0, 0.25, 0.5, 0.75];
    for size in [
        SurfaceSize::new(1920, 1080),
        SurfaceSize::new(3840, 2160),
        SMALL,
    ] {
        for k in 1..=LAYERS {
            let want = if k == 2 { &two } else { &four };
            assert_eq!(&layer_phases(k), want, "layer {k}");
            assert_eq!(&seen(&|c| layer_x(k, size, c)), want, "{size:?} layer {k}");
            assert_eq!(&seen(&|c| hill_x(k, c)), want, "hill {k}");
        }
        assert_eq!(playfield_phases(), two);
        for i in [0, 1, 49, 50, 499] {
            assert_eq!(seen(&|c| playfield_at(i, size, c)[0]), two, "instance {i}");
        }
    }
}

/// `snap`'s whole pixel is the nearest, and a half goes right on both sides
/// of 0, so that a layer that moves half a pixel a frame moves a whole one
/// every second frame, through 0 as elsewhere.
///
/// READING: [`snapped`]'s, as section 6 says "rounded to whole pixels".
///
/// Catches: `f64::round`, whose halves go away from 0; halves to even;
/// `floor`; a cast, which goes toward 0.
#[test]
#[ignore = "a9"]
fn a_half_is_snapped_to_the_right() {
    for (x, want) in [
        (0.0, 0),
        (0.25, 0),
        (0.5, 1),
        (0.75, 1),
        (1.5, 2),
        (2.5, 3),
        (63.5, 64),
        (-0.25, 0),
        (-0.5, 0),
        (-0.75, -1),
        (-1.25, -1),
        (-1.5, -1),
        (-1.75, -2),
        (-2.5, -2),
        (-3.5, -3),
        (-648.0, -648),
    ] {
        assert_eq!(snapped(x), want, "{x}");
    }
    let steps: Vec<i32> = (-5..=5).map(|n| snapped(0.5 * f64::from(n))).collect();
    assert_eq!(steps, [-2, -2, -1, -1, 0, 0, 1, 1, 2, 2, 3]);
}

// ---------------------------------------------------------------- the frames

/// `phase`'s frames 0 to 30, on both scenes, equal `remade`'s byte for byte:
/// every quarter four times or more, and every layer past a wrap. A frame
/// rasterizes the characters' 728 fills and nothing else, frame 0 included,
/// and uploads no path. The rasters held after each frame are those held
/// before the first: the sky's, 18 sets of the layers' (four a layer, two of
/// layer 2) and two of the playfield's; and by the last frame each has been
/// drawn. A layer's instances of a frame are all of one set.
///
/// Catches: a phase off by one, or of the camera's fraction; the set of the
/// frame before; whole pixels rounded where the fraction is kept; a set
/// made in the frame that first needs it, or released after it; a set that
/// no frame draws; the characters' rasters kept; set-up's rasters left for
/// frame 0's flush.
#[test]
#[ignore = "a9"]
fn phase_equals_remade_and_makes_the_characters_only() {
    if !gpu("phase_equals_remade_and_makes_the_characters_only") {
        return;
    }
    for hills in [false, true] {
        let scene = scene(hills);
        let mut w = GameFrames::new(Policy::Phase, &scene, TILE).unwrap();
        let mut remade = GameFrames::new(Policy::Remade, &scene, TILE).unwrap();
        let sets = if hills { 1 } else { 182 };
        let still = held(&mut w, 8000);
        assert_eq!(still.len(), 1 + 18 * sets + 2 * 20, "hills {hills}");
        let uploaded = paths(&mut w);
        let mut drawn = BTreeSet::new();
        for f in 0..=WRAPPED {
            let what = format!("hills {hills}, frame {f}");
            step(&mut w, &what);
            step(&mut remade, &what);
            let log = w.metal().flush_log();
            assert_eq!((log.fills, log.flat_fills), (728, 728), "{what}");
            let n = differing(&w.pixels(), &remade.pixels());
            assert_eq!(n, 0, "{what}: {n} pixels differ");

            let instances = &w.drawn().instances;
            assert_eq!(instances.len(), remade.drawn().instances.len(), "{what}");
            let scrolled = &instances[..instances.len() - 728];
            let now: BTreeSet<RasterId> = scrolled.iter().map(|i| i.raster).collect();
            assert_eq!(now.len(), 1 + 5 * sets + 20, "{what}: one set a part");
            drawn.extend(now);
            // Past every id so far: 728 a frame.
            assert_eq!(held(&mut w, 8000 + 728 * 31), still, "{what}: held");
        }
        assert_eq!(drawn, still, "hills {hills}: a set no frame draws");
        assert_eq!(paths(&mut w), uploaded, "hills {hills}");
    }
}

/// `snap`'s frames 0 to 8, on both scenes: the instances `remade` draws, in
/// its order, each at the nearest whole pixel to its offset (a half to the
/// right, layer 5 past a wrap), from one set of rasters, made at set-up; a
/// frame rasterizes the characters' 728 fills alone. On frames 0 and 8, all
/// of whose offsets are whole, its pixels are `remade`'s, characters
/// included.
///
/// READING: [`snapped`]'s: each instance's x is rounded, so all of a layer
/// move together, and a playfield instance at 63.5 goes to 64.
///
/// Catches: offsets rounded down, or halves to the left; the camera rounded
/// in place of the offsets; an instance rounded before the modulo; `whole`'s
/// step; the layers rasterized again, or at a fraction.
#[test]
#[ignore = "a9"]
fn snap_moves_remades_instances_by_whole_pixels() {
    if !gpu("snap_moves_remades_instances_by_whole_pixels") {
        return;
    }
    for hills in [false, true] {
        let scene = scene(hills);
        let mut w = GameFrames::new(Policy::Snap, &scene, TILE).unwrap();
        let mut remade = GameFrames::new(Policy::Remade, &scene, TILE).unwrap();
        let sets = if hills { 1 } else { 182 };
        let still = held(&mut w, 4000);
        assert_eq!(still.len(), 1 + 5 * sets + 20, "hills {hills}");
        let mut ids: Vec<RasterId> = Vec::new();
        for f in 0..=8u64 {
            let what = format!("hills {hills}, frame {f}");
            step(&mut w, &what);
            step(&mut remade, &what);
            let log = w.metal().flush_log();
            assert_eq!((log.fills, log.flat_fills), (728, 728), "{what}");
            assert_eq!(held(&mut w, 4000 + 728 * 9), still, "{what}: held");

            // Where each instance goes, and which raster it names, counted
            // from the sky's.
            let nearest = |quarters: i32| (quarters + 2).div_euclid(4);
            let moved = 10 * f as i32;
            let mut want: Vec<(usize, [i32; 2])> = vec![(0, [0, 0])];
            for k in 0..5 {
                let step = [1, 2, 3, 5, 7][k] * moved / 10;
                let raster = |n: usize| 1 + k * sets + n;
                if hills {
                    want.push((raster(0), [nearest(-step), 0]));
                    continue;
                }
                let start = [1, 3, 6, 8, 12][k];
                let pitch = [8, 9, 10, 11, 12][k];
                for copy in 0..20 {
                    let x = 4 * (copy * pitch - start) - step;
                    if x + 4 * pitch > 0 && x < 4 * 64 {
                        want.extend((0..sets).map(|n| (raster(n), [nearest(x), 0])));
                    }
                }
            }
            for i in 0..500 {
                let x = (4 * (i % 50) - moved).rem_euclid(4 * 64);
                let at = [nearest(x), i / 50 * 2];
                want.push((1 + 5 * sets + i as usize % 20, at));
            }
            let instances = &w.drawn().instances;
            let scrolled = &instances[..instances.len() - 728];
            if f == 0 {
                // In the order they are first drawn: the parts', in theirs.
                for i in scrolled {
                    if !ids.contains(&i.raster) {
                        ids.push(i.raster);
                    }
                }
                assert_eq!(ids.len(), still.len(), "{what}");
            }
            let got: Vec<(usize, [i32; 2])> = scrolled
                .iter()
                .map(|i| {
                    let n = ids.iter().position(|&id| id == i.raster);
                    (n.expect("a raster of frame 0"), [i.dx, i.dy])
                })
                .collect();
            assert_eq!(got, want, "{what}");
            let looks = |i: &Instance| (i.color, i.opacity, i.clip, i.group);
            let theirs = &remade.drawn().instances;
            assert!(
                instances.iter().map(looks).eq(theirs.iter().map(looks)),
                "{what}: other fills than remade's"
            );
            if f % 8 == 0 {
                let n = differing(&w.pixels(), &remade.pixels());
                assert_eq!(n, 0, "{what}: {n} pixels differ");
            }
        }
    }
}

/// A checked block's items. `snap_diff_px`, `snap`'s alone, is the number of
/// pixels in which its frames 0 and 1 differ from `remade`'s, as this test
/// counts them on frames of its own: 0 and more than 0. `phases_held` is 4
/// for `phase` and 1 for `snap`, `rasters_held` every set. The frame after
/// the check is frame 2.
///
/// READING: `snap_diff_px` over the two check frames, joined by a comma as
/// the counts are; frame 0's offsets are whole.
///
/// Catches: channels or bytes counted for pixels; a difference from
/// `whole`'s frame, or from the frame before; `rasters_held` of one set for
/// `phase`; a check that leaves the wave at frame 0.
#[test]
#[ignore = "a9"]
fn the_items_of_snap_and_phase() {
    if !gpu("the_items_of_snap_and_phase") {
        return;
    }
    for hills in [false, true] {
        let scene = scene(hills);
        let mut frames = Vec::new();
        for policy in [Policy::Remade, Policy::Snap, Policy::Phase] {
            let mut w = GameFrames::new(policy, &scene, TILE).unwrap();
            let pixels: Vec<Vec<u8>> = (0..3)
                .map(|f| {
                    step(&mut w, &format!("{policy:?} frame {f}"));
                    w.pixels()
                })
                .collect();
            frames.push(pixels);
        }
        let diffs = [0, 1].map(|f| differing(&frames[0][f], &frames[1][f]));
        assert!(diffs[0] == 0 && diffs[1] > 0, "hills {hills}: {diffs:?}");
        let layers = if hills { 1 } else { 182 };
        for (n, policy, phases, rasters) in [
            (1, Policy::Snap, 1, 1 + 5 * layers + 20),
            (2, Policy::Phase, 4, 1 + 18 * layers + 40),
        ] {
            let what = format!("{policy:?}, hills {hills}");
            let (mut w, items) = game_checked(b2b(policy), "test", &scene, TILE).unwrap();
            let of = |name: &str| -> Vec<&str> {
                let named = items.iter().filter(|(k, _)| k == name);
                named.map(|(_, v)| v.as_str()).collect()
            };
            assert_eq!(of("pixels").len(), 1, "{what}");
            assert_eq!(of("phases_held"), [format!("{phases},{phases}")], "{what}");
            let held = format!("{rasters},{rasters}");
            assert_eq!(of("rasters_held"), [held], "{what}");
            let diff = format!("{},{}", diffs[0], diffs[1]);
            let want = if n == 1 { vec![diff] } else { vec![] };
            assert_eq!(of("snap_diff_px"), want, "{what}");
            step(&mut w, &what);
            assert_eq!(differing(&w.pixels(), &frames[n][2]), 0, "{what}: frame 2");
        }
    }
}

/// `phase` paced at 8.33 ms through the host, two frames of warm-up and four
/// timed: the block's name, its period and warm-up as items, a sample a
/// timed frame with section 6's rows, and `compactions` as every block's.
///
/// Speed: a late frame skips slots; frames are counted, not slots.
///
/// Catches: a paced block run back to back; the parameters' period; the
/// back-to-back sample count; the item `compactions` left out where the
/// block is paced.
#[test]
#[ignore = "a9"]
fn a_paced_block_through_the_host() {
    if !gpu("a_paced_block_through_the_host") {
        return;
    }
    let params = Params {
        b2b_samples: 3,
        paced_frames: 4,
        paced_warmup: 2,
        period_ns: 1_000_000,
        ..Params::default()
    };
    let block = GameBlock {
        policy: Policy::Phase,
        pace: GamePace::Paced8,
    };
    let mut h = Host::for_tests(params).unwrap();
    game_block(&mut h, "test", &scene(true), block).unwrap();
    assert_eq!(h.blocks.len(), 1);
    let b = &h.blocks[0];
    assert_eq!(b.name, "game/test/phase; metal in place; paced 8.33 ms");
    assert_eq!(b.frames.len(), 4);
    for (i, f) in b.frames.iter().enumerate() {
        assert_eq!(f.sample, i as u32);
        let rows: Vec<&str> = f.rows.iter().map(|(k, _)| k.as_str()).collect();
        let want = [
            "frame_wall",
            "frame_cpu",
            "prepare_wall",
            "gpu_flush",
            "gpu_frame",
        ];
        assert_eq!(rows, want, "sample {i}");
    }
    let of = |name: &str| -> Vec<&str> {
        let named = b.items.iter().filter(|(k, _)| k == name);
        named.map(|(_, v)| v.as_str()).collect()
    };
    assert_eq!(of("period_ns"), ["8333333"]);
    assert_eq!(of("warmup_frames"), ["2"]);
    assert_eq!(of("phases_held"), ["4,4"]);
    let compactions = of("compactions");
    assert_eq!(compactions.len(), 1);
    assert!(compactions[0].parse::<u32>().unwrap() <= 4);
}
