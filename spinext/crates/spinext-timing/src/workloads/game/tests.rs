// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `game` blocks (design/020 step a8). The tests that draw do so on
//! 64 × 20 ([`SMALL`]), where every layer's height is a whole number of
//! pixels, from a picture of 182 fills of the tests' own ([`art`]), and run
//! only with `SPINEXT_REQUIRE_METAL=1`; one draws the Tiger at 1920 × 1080
//! and skips where its file is absent.
//!
//! **What a frame should be** is worked out here ([`expected`]) from section
//! 6's table, not from the module's functions, with every copy of a layer
//! drawn whether it shows or not. No test depends on the machine's speed: a
//! time is held only against one that contains it.

use std::collections::{BTreeMap, BTreeSet};

use spinext_core::flat::{place_figures, validate_flat, validate_placed};
use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Color, Fill, FillRule, Frame, Instance, Intermediates, Path, PathCommand, Point, RasterId,
    Rect, Renderer, SurfaceSize, Target, TileSize, Transform, flatten, place, transform_flat,
};
use spinext_metal::renderer::testing::Hooks;
use spinext_simd::SimdRenderer;
use spinext_testkit::flat::level_for;
use spinext_testkit::scene::{FillId, map_points};

use super::*;
use crate::demo::frame::load_scene;
use crate::demo::scenes::Home;
use crate::tsv::SampleRecord;
use crate::workloads::app_counts::{RatioPair, ratio_pairs, ratio_rows};
use crate::workloads::host::{FrameOut, Frames};
use crate::workloads::{GAME_UNITS, Unit};

const TILE: TileSize = TileSize::T16;
const HD: SurfaceSize = SurfaceSize::new(1920, 1080);
const UHD: SurfaceSize = SurfaceSize::new(3840, 2160);
/// The layers' pitches are 8, 9, 10, 11 and 12 px here, so that every layer
/// comes to draw another copy first within 28 frames of either policy; a
/// playfield's row spans 50 px of the 64.
const SMALL: SurfaceSize = SurfaceSize::new(64, 20);
const POLICIES: [Policy; 2] = [Policy::Whole, Policy::Remade];

fn gpu(test: &str) -> bool {
    if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
        println!("SKIPPED: {test}: SPINEXT_REQUIRE_METAL is not set");
        return false;
    }
    true
}

fn point(x: f64, y: f64) -> Point {
    Point { x, y }
}

/// 182 fills in the left half of a square of 200 units, each with an anchor:
/// boxes, blobs of two quadratics and triangles, 16 to 48 units wide, every
/// third one translucent, no two alike. The right half is empty, so that a
/// layer shows through those before it. The last is below the square: a
/// layer draws it past the surface's bottom edge.
fn art() -> Art {
    let fills = (0..182u32)
        .map(|i| {
            let (col, row) = (f64::from(i % 14), f64::from(i / 14));
            let r = 8.0 + f64::from(i * 7 % 17);
            let x = (3.0 + 7.0 * col).clamp(r + 1.0, 99.0 - r);
            let y = match i {
                181 => 320.0,
                _ => (5.0 + 15.8 * row).clamp(r + 1.0, 199.0 - r),
            };
            let commands = match i % 4 {
                0 => vec![
                    PathCommand::MoveTo(point(-r, -r)),
                    PathCommand::LineTo(point(r, -r)),
                    PathCommand::LineTo(point(r, r * 0.4)),
                    PathCommand::LineTo(point(-r, r * 0.4)),
                    PathCommand::Close,
                ],
                1 | 3 => vec![
                    PathCommand::MoveTo(point(-r, 0.0)),
                    PathCommand::QuadTo(point(0.0, -1.9 * r), point(r, 0.0)),
                    PathCommand::QuadTo(point(0.3 * r, 1.9 * r), point(-r, 0.0)),
                    PathCommand::Close,
                ],
                _ => vec![
                    PathCommand::MoveTo(point(-r, r)),
                    PathCommand::LineTo(point(0.2 * r, -r)),
                    PathCommand::LineTo(point(r, 0.7 * r)),
                    PathCommand::Close,
                ],
            };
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

fn block(policy: Policy) -> GameBlock {
    GameBlock {
        policy,
        pace: GamePace::B2b,
    }
}

/// The frames `f` for which the camera of 64 steps forth and back is at
/// step n.
fn wave(f: u64) -> f64 {
    let at = f % 128;
    if at <= 64 {
        at as f64
    } else {
        (128 - at) as f64
    }
}

/// Frame `f` of `scene` under `policy` as section 6's table has it, on a new
/// `simd`: every fill by `place` and `transform_flat` at its whole offset,
/// 24 copies of a layer in a row, enough for the camera's whole way.
fn expected(scene: &Scene, policy: Policy, f: u64) -> Vec<u8> {
    let size = scene.size;
    let (w, h) = (f64::from(size.width), f64::from(size.height));
    // Quarters of a pixel, so that no share of the way is rounded.
    let quarters = match policy {
        Policy::Whole => 40.0,
        Policy::Remade => 10.0,
        _ => unreachable!("a8's tests hold whole and remade only"),
    } * wave(f);
    let mut simd = SimdRenderer::new();
    let mut frame = Frame::new(size, Color::WHITE);
    let clip = Rect::of_surface(size);
    let mut raster = |path: &Path, m: Transform, t: [f64; 2]| -> RasterId {
        let norm = (m.m00 * m.m00 + m.m01 * m.m01 + m.m10 * m.m10 + m.m11 * m.m11).sqrt();
        let flat = flatten(path, FillRule::NonZero, level_for(norm)).expect("flattens");
        let placed = place(&flat, m, t).expect("placed");
        simd.rasterize(&transform_flat(&flat, &placed))
            .expect("rasterizes")
    };
    let mut put = |raster: RasterId, (color, opacity): (Color, u8), dx: i32, dy: i32| {
        frame.instances.push(Instance {
            raster,
            dx,
            dy,
            color,
            opacity,
            clip,
            group: 0,
        });
    };
    // The picture's fill with its points where they are in the square.
    let whole: Vec<Path> = scene
        .art
        .fills
        .iter()
        .map(|a| {
            map_points(&a.fill.path, |p| {
                point(p.x + a.anchor[0], p.y + a.anchor[1])
            })
        })
        .collect();
    let look = |i: usize| (scene.art.fills[i].color, scene.art.fills[i].opacity);
    let scale = |s: f64| Transform::new(s, 0.0, 0.0, s);

    let sky = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]].map(|[x, y]| point(x, y));
    let mut commands = vec![PathCommand::MoveTo(sky[0])];
    commands.extend(sky[1..].iter().map(|&p| PathCommand::LineTo(p)));
    commands.push(PathCommand::Close);
    let sky = raster(&Path { commands }, scale(1.0), [0.0; 2]);
    put(sky, (SKY, 255), 0, 0);

    let parts = [
        (0.40, 1.0, 0.35, 0.9),
        (0.45, 2.0, 0.45, 0.7),
        (0.50, 3.0, 0.55, 0.5),
        (0.55, 5.0, 0.65, 0.4),
        (0.60, 7.0, 0.75, 0.3),
    ];
    for (n, (g, tenths, b, wave)) in parts.into_iter().enumerate() {
        let moved = tenths * quarters / 40.0;
        if scene.hills {
            let tau = std::f64::consts::TAU;
            let mut commands = vec![PathCommand::MoveTo(point(0.0, h))];
            for i in 0..=2 * size.width / 16 {
                let x = 16.0 * f64::from(i);
                let turns = x / (wave * w);
                let sum = (tau * turns).sin() + 0.5 * (2.7 * tau * turns).sin();
                commands.push(PathCommand::LineTo(point(x, h * (b - 0.08 * sum))));
            }
            commands.push(PathCommand::LineTo(point(2.0 * w, h)));
            commands.push(PathCommand::Close);
            let hill = raster(&Path { commands }, scale(1.0), [-moved, 0.0]);
            put(hill, (GREENS[n], 255), 0, 0);
            continue;
        }
        let height = (g * h).round();
        let start = -(0.2 * (n + 1) as f64 * height + 1e-9).floor();
        let t = [start - moved, h - height];
        let layer: Vec<RasterId> = whole
            .iter()
            .map(|path| raster(path, scale(height / 200.0), t))
            .collect();
        for copy in 0..24 {
            for (i, &id) in layer.iter().enumerate() {
                put(id, look(i), copy * height as i32, 0);
            }
        }
    }
    // Every place of the playfield is as far past a whole pixel.
    let past = [(400.0 - quarters / 4.0).fract(), 0.0];
    let playfield: Vec<RasterId> = (0..20)
        .map(|k| raster(&whole[9 * k], scale(0.25 * h / 200.0), past))
        .collect();
    for i in 0..500u32 {
        let k = i as usize % 20;
        let mut x = f64::from((i % 50) * (size.width / 50)) - quarters / 4.0;
        while x < 0.0 {
            x += w;
        }
        let y = (i / 50 * (size.height / 10)) as i32;
        put(playfield[k], look(9 * k), x as i32, y);
    }
    for c in 0..8u64 {
        let eighths = ((f + 2 * c) % 16) as f64 / 8.0;
        let (sin, cos) = (0.2 * (std::f64::consts::PI * eighths).sin()).sin_cos();
        let s = h / 1080.0;
        let m = Transform::new(s * cos, s * -sin, s * sin, s * cos);
        let centre = [(c as f64 + 0.5) * w / 8.0, 0.75 * h];
        let t = [
            centre[0] - 100.0 * s * (cos - sin),
            centre[1] - 100.0 * s * (sin + cos),
        ];
        for k in (0..182).step_by(2) {
            put(raster(&whole[k], m, t), look(k), 0, 0);
        }
    }
    let mut target = Target::new(size);
    simd.render(&frame, TILE, &mut target).expect("simd draws");
    target.into_bytes()
}

/// One frame as the host runs it: `setup`, then `frame`.
#[track_caller]
fn step(w: &mut GameFrames, what: &str) -> FrameOut {
    w.setup().unwrap_or_else(|e| panic!("{what}: setup: {e}"));
    w.frame().unwrap_or_else(|e| panic!("{what}: frame: {e}"))
}

/// The rasters the renderer holds, of the ids issued so far.
fn held(w: &mut GameFrames) -> BTreeSet<RasterId> {
    let last = w.drawn().instances.iter().map(|i| i.raster.0).max();
    let r = w.metal();
    // Past the last frame's ids, in case one was made and not drawn.
    (0..last.expect("a frame drawn") + 2000)
        .map(RasterId)
        .filter(|&id| r.ready_at(id).is_ok())
        .collect()
}

/// The paths the renderer holds.
fn paths(w: &mut GameFrames) -> Vec<u32> {
    let r = w.metal();
    (0..2000)
        .filter(|&i| r.flat_bytes(FlatId(i)).is_ok())
        .collect()
}

#[track_caller]
fn assert_pixels(got: &[u8], want: &[u8], what: &str) {
    assert_eq!(got.len(), want.len(), "{what}");
    let differ = got.chunks(4).zip(want.chunks(4)).filter(|(a, b)| a != b);
    let n = differ.count();
    assert_eq!(n, 0, "{what}: {n} pixels differ");
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0)
}

// ------------------------------------------------- names, units and pairs

/// The blocks of a unit begin with `whole` and `remade`, back to back, by
/// section 6's names. (Step a9 adds its blocks after them.)
///
/// Catches: another order or name; a block without its unit's name.
#[test]
fn the_blocks_and_their_names() {
    let blocks = game_blocks();
    assert_eq!(blocks[..2], POLICIES.map(block));
    for (u, unit) in GAME_UNITS
        .into_iter()
        .zip(["1920x1080", "3840x2160", "hills-1920x1080"])
    {
        assert_eq!(u, Unit::Game(unit));
        let names: Vec<String> = blocks[..2].iter().map(|b| b.name(unit)).collect();
        assert_eq!(
            names,
            [
                format!("game/{unit}/whole; metal in place; b2b warm"),
                format!("game/{unit}/remade; metal in place; b2b warm"),
            ]
        );
    }
}

/// Each unit's surface is the one its name gives, and only `hills-` has
/// hills.
///
/// Catches: 4K's width with 1080p's height; hills on a Tiger unit.
#[test]
fn the_units_scenes() {
    assert_eq!(game_unit("1920x1080"), Some((HD, false)));
    assert_eq!(game_unit("3840x2160"), Some((UHD, false)));
    assert_eq!(game_unit("hills-1920x1080"), Some((HD, true)));
    for no in ["", "game:1920x1080", "hills", "hills-3840x2160"] {
        assert_eq!(game_unit(no), None, "{no:?}");
    }
}

/// `ratio_pairs()` holds section 7's pair of the hills, `whole` over the
/// Tigers' `whole` at 1920 × 1080, once, and a comparison of the group gives
/// its rows. Only the pairs whose numerator is that block are read, so that
/// step a9's do not matter here.
///
/// READING: `hills_over_tigers`' rows.
///
/// Catches: the Tigers over the hills; the 4K unit's block; a pair left out
/// of `ratio_pairs()`; `gpu_flush`, which is 0 over 0 where no flush is
/// early.
#[test]
fn the_hills_pair() {
    let num = "game/hills-1920x1080/whole; metal in place; b2b warm";
    let den = "game/1920x1080/whole; metal in place; b2b warm";
    let got: Vec<RatioPair> = ratio_pairs().into_iter().filter(|p| p.num == num).collect();
    let rows = ["frame_wall", "frame_cpu", "gpu_frame"];
    let want = RatioPair {
        num: num.into(),
        den: den.into(),
        rows: rows.map(String::from).into(),
    };
    assert_eq!(got, [want]);
    let mut samples = Vec::new();
    for (block, v) in [(num, 3.0), (den, 4.0)] {
        for row in rows {
            samples.push(SampleRecord {
                run: 1,
                block: block.into(),
                row: row.into(),
                value_us: Some(v),
                ..SampleRecord::default()
            });
        }
    }
    let table = ratio_rows(&samples, &samples, &got).unwrap();
    assert_eq!(table.len(), 3);
    assert!(table.iter().all(|r| r.median == 0.75), "{table:?}");
}

// ---------------------------------------------------- the scene by numbers

/// The camera at frames worked by hand: 10 px a step for `whole`, 2.5 for
/// `remade`, 64 steps forth, then back.
///
/// Catches: a step of the other policy; a wave of another length, or one
/// that jumps back to 0.
#[test]
fn the_camera() {
    for (f, whole, remade) in [
        (0, 0.0, 0.0),
        (1, 10.0, 2.5),
        (3, 30.0, 7.5),
        (64, 640.0, 160.0),
        (65, 630.0, 157.5),
        (127, 10.0, 2.5),
        (128, 0.0, 0.0),
        (131, 30.0, 7.5),
    ] {
        assert_eq!(camera(Policy::Whole, f), whole, "whole {f}");
        assert_eq!(camera(Policy::Remade, f), remade, "remade {f}");
    }
}

/// The layers' heights, pitches and left edges, worked by hand from the
/// table at both sizes, and with the camera of `whole`'s frame 9 (90 px) and
/// of `remade`'s frame 3 (7.5 px).
///
/// Catches: a start rounded to nearest or not at all; a speed of another
/// layer; a pitch rounded down (at 1081 px high).
#[test]
fn the_layers_places() {
    let of = |size: SurfaceSize, camera: f64| -> Vec<f64> {
        (1..=LAYERS).map(|k| layer_x(k, size, camera)).collect()
    };
    let pitches = |size| -> Vec<i32> { (1..=LAYERS).map(|k| layer_pitch(k, size)).collect() };
    assert_eq!(pitches(HD), [432, 486, 540, 594, 648]);
    assert_eq!(pitches(UHD), [864, 972, 1080, 1188, 1296]);
    assert_eq!(
        pitches(SurfaceSize::new(1920, 1081)),
        [433, 487, 541, 595, 649]
    );
    for k in 1..=LAYERS {
        assert_eq!(layer_height(k, HD), f64::from(pitches(HD)[k - 1]), "{k}");
    }
    assert_eq!(layer_height(1, SurfaceSize::new(1920, 1081)), 432.4);
    // 86.4, 194.4, 324, 475.2 and 648 down.
    assert_eq!(of(HD, 0.0), [-86.0, -194.0, -324.0, -475.0, -648.0]);
    assert_eq!(of(UHD, 0.0), [-172.0, -388.0, -648.0, -950.0, -1296.0]);
    // Less 9, 18, 27, 45 and 63.
    assert_eq!(of(HD, 90.0), [-95.0, -212.0, -351.0, -520.0, -711.0]);
    // Less 0.75, 1.5, 2.25, 3.75 and 5.25.
    assert_eq!(of(HD, 7.5), [-86.75, -195.5, -326.25, -478.75, -653.25]);
    // Every step of either policy is exact: whole, and on quarters.
    for f in 0..=64 {
        for x in of(HD, 10.0 * f as f64) {
            assert_eq!(x.fract(), 0.0, "whole {f}: {x}");
        }
        for x in of(HD, 2.5 * f as f64) {
            assert_eq!((4.0 * x).fract(), 0.0, "remade {f}: {x}");
        }
    }
}

/// The copies of each layer at 1920 × 1080, counted by hand with the camera
/// at 0 and at 640 px, and at every camera of both sizes the row covers the
/// surface with no gap and no copy off it.
///
/// READING: `layer_copies`' (a copy is drawn when its slot meets the
/// surface).
///
/// Catches: a number of copies fixed at camera 0, which leaves the right
/// edge bare; one copy too many at either side; a pitch other than
/// [`layer_pitch`].
#[test]
fn the_layers_copies() {
    let counts = |camera| [1, 2, 3, 4, 5].map(|k| layer_copies(k, HD, camera).len());
    // Layer 1 from −86: 5 slots of 432 reach 2074. Layer 5 from −648: the
    // first slot ends at 0, and 3 more reach 1944.
    assert_eq!(counts(0.0), [5, 5, 5, 5, 3]);
    // From −150, −322, −516, −795 (its first ends at −201) and −1096 (its
    // first ends at −448).
    assert_eq!(counts(640.0), [5, 5, 5, 4, 4]);
    assert_eq!(layer_copies(4, HD, 640.0), [-201.0, 393.0, 987.0, 1581.0]);
    for size in [HD, UHD, SMALL] {
        for f in 0..=256 {
            for k in 1..=LAYERS {
                let xs = layer_copies(k, size, 2.5 * f as f64);
                let pitch = f64::from(layer_pitch(k, size));
                let what = format!("{size:?} layer {k} step {f}: {xs:?}");
                assert!(xs[0] <= 0.0 && xs[0] + pitch > 0.0, "{what}");
                let last = xs[xs.len() - 1];
                let w = f64::from(size.width);
                assert!(last < w && last + pitch >= w, "{what}");
                assert!(xs.windows(2).all(|p| p[1] - p[0] == pitch), "{what}");
            }
        }
    }
}

/// The playfield's instances, by hand: columns of ⌊1920/50⌋ = 38 px and
/// rows of 108, less the camera, modulo 1920.
///
/// Catches: a column of 38.4 px; a remainder with the sign of the
/// dividend, or modulo the columns' span of 1900; rows that move.
#[test]
fn the_playfield() {
    let at = |i, camera| playfield_at(i, HD, camera);
    assert_eq!(at(0, 0.0), [0.0, 0.0]);
    assert_eq!(at(49, 0.0), [1862.0, 0.0]);
    assert_eq!(at(50, 0.0), [0.0, 108.0]);
    assert_eq!(at(499, 0.0), [1862.0, 972.0]);
    assert_eq!(at(0, 10.0), [1910.0, 0.0]);
    assert_eq!(at(1, 10.0), [28.0, 0.0]);
    assert_eq!(at(0, 7.5), [1912.5, 0.0]);
    assert_eq!(at(120, 640.0), [2040.0 - 1920.0, 216.0]);
    assert_eq!(playfield_at(499, UHD, 0.0), [3724.0, 1944.0]);
}

/// The characters' centres and angles by hand: a period of 16 frames, each
/// character two frames ahead of the one before, 0.2 rad at most.
///
/// Catches: a phase of c instead of 2c; degrees; a centre on W/8's lines.
#[test]
fn the_characters_places() {
    assert_eq!(character_centre(0, HD), [120.0, 810.0]);
    assert_eq!(character_centre(7, HD), [1800.0, 810.0]);
    assert_eq!(character_centre(3, UHD), [1680.0, 1620.0]);
    let eighth = 0.2 * std::f64::consts::FRAC_1_SQRT_2;
    for (c, f, want) in [
        (0, 0, 0.0),
        (0, 2, eighth),
        (0, 4, 0.2),
        (0, 8, 0.0),
        (0, 12, -0.2),
        (0, 18, eighth),
        (1, 0, eighth),
        (2, 0, 0.2),
        (3, 6, -0.2),
        (7, 0, -eighth),
        (7, 1024 + 6, 0.2),
    ] {
        let got = character_angle(c, f);
        assert!((got - want).abs() < 1e-12, "{c} at {f}: {got} for {want}");
    }
}

/// The levels, by hand from √2 times each part's scale: at 1920 × 1080 4,
/// 4, 4, 8, 8 for the layers (3.05 to 4.58), 2 for the playfield (1.91) and
/// for the characters (1.41); at 3840 × 2160 one power higher; and `place`
/// takes each, and at 4 refuses layer 4.
///
/// READING: `level`'s (design/017's level is of ‖M‖_F).
///
/// Catches: the power of two at or above the scale alone; a level twice
/// what is needed.
#[test]
fn the_levels() {
    for (size, layers, rest) in [(HD, [4.0, 4.0, 4.0, 8.0, 8.0], 2.0), {
        (UHD, [8.0, 8.0, 8.0, 16.0, 16.0], 4.0)
    }] {
        for k in 1..=LAYERS {
            let s = layer_height(k, size) / 200.0;
            assert_eq!(level(s), layers[k - 1], "{size:?} layer {k}");
        }
        let h = f64::from(size.height);
        assert_eq!(level(0.25 * h / 200.0), rest);
        assert_eq!(level(h / 1080.0), rest);
    }
    let path = &art().fills[1].fill.path;
    let s = layer_height(4, HD) / 200.0;
    let placed = |level| {
        let flat = flatten(path, FillRule::NonZero, level).unwrap();
        place(&flat, Transform::new(s, 0.0, 0.0, s), [0.0; 2])
    };
    assert!(placed(level(s)).is_ok());
    assert!(placed(4.0).is_err());
}

/// The hills' outlines: a sample every 16 px over 2 W, by hand at x = 0
/// (H b) and at a quarter of each wave, where both sines are known: 1 and
/// sin(1.35π); every sample as the formula gives it; closed along the
/// bottom edge. The hills' left edges with the camera at 90 px. Five
/// different opaque greens, and an opaque sky.
///
/// READING: `hill_x`'s (a hill starts at 0).
///
/// Catches: b counted from the bottom; 5.4π x/λ inside the first sine's
/// weight; samples over W alone; a hill that ends above the bottom edge;
/// 0.7 · 90 as an f64 product, 62.99999999999999.
#[test]
fn the_hills() {
    // 1080 · (b − 0.08 · (1 + 0.5 · sin(1.35π))), sin(1.35π) =
    // −0.891006524188368.
    let quarter = [
        (432, 330.0914818),
        (336, 438.0914818),
        (240, 546.0914818),
        (192, 654.0914818),
        (144, 762.0914818),
    ];
    for k in 1..=LAYERS {
        let path = hill_path(k, HD);
        let points: Vec<Point> = path
            .commands
            .iter()
            .filter_map(|c| match *c {
                PathCommand::MoveTo(p) | PathCommand::LineTo(p) => Some(p),
                PathCommand::Close => None,
                _ => panic!("hill {k} has a curve"),
            })
            .collect();
        let on = |x: f64, y: f64| {
            let near = |p: &&Point| (p.x - x).abs() < 1e-6 && (p.y - y).abs() < 1e-4;
            assert!(points.iter().any(|p| near(&p)), "hill {k} at ({x}, {y})");
        };
        let b = 0.25 + 0.1 * k as f64;
        let (x, y) = quarter[k - 1];
        on(0.0, 1080.0 * b);
        on(f64::from(x), y);
        let wave = 4.0 * f64::from(x);
        for i in 0..=240 {
            let x = 16.0 * f64::from(i);
            let a = std::f64::consts::PI * x / wave;
            let y = 1080.0 * (b - 0.08 * ((2.0 * a).sin() + 0.5 * (5.4 * a).sin()));
            on(x, y);
        }
        on(0.0, 1080.0);
        on(3840.0, 1080.0);
        // The 241 samples and the corners below them.
        assert!(points.len() <= 244, "hill {k}: {} points", points.len());
        let (lo, hi) = points
            .iter()
            .fold((f64::MAX, f64::MIN), |(l, h), p| (l.min(p.y), h.max(p.y)));
        assert!(lo > 0.0 && hi == 1080.0, "hill {k}: {lo} to {hi}");
    }
    let at = |camera| [1, 2, 3, 4, 5].map(|k| hill_x(k, camera));
    assert_eq!(at(0.0), [0.0; 5]);
    assert_eq!(at(90.0), [-9.0, -18.0, -27.0, -45.0, -63.0]);
    assert_eq!(at(7.5), [-0.75, -1.5, -2.25, -3.75, -5.25]);
    assert_eq!(SKY.a, 255);
    for (i, g) in GREENS.iter().enumerate() {
        assert!(g.a == 255 && g.g > g.r && g.g > g.b, "{g:?}");
        assert!(!GREENS[..i].contains(g), "{g:?} twice");
    }
}

/// [`Art::of`] a document the demo loads: its fills in paint order with
/// their colours, each point where the document puts it; a picture that is
/// not 200 units square, or with a translucent group, is refused.
///
/// Catches: the fills by id, or the anchors left out; a group's opacity
/// lost.
#[test]
fn the_picture_of_a_scene() {
    let load = |body: &str, side: u32| {
        let text = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {side} {side}">{body}</svg>"##
        );
        load_scene("test", &text, Home::SceneSize, 0).unwrap()
    };
    let rects = r##"<rect x="30" y="50" width="20" height="10" fill="#ff0000"/>
        <rect x="35" y="5" width="60" height="40" fill="#0000ff"/>
        <rect x="80" y="70" width="4" height="8" fill="#00ff00"/>"##;
    let demo = load(&format!("<g>{rects}</g>"), 200);
    let art = Art::of(&demo).unwrap();
    let got: Vec<([f64; 4], Color)> = art
        .fills
        .iter()
        .map(|a| {
            let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
            map_points(&a.fill.path, |p| {
                let (x, y) = (p.x + a.anchor[0], p.y + a.anchor[1]);
                assert!(x.is_finite() && y.is_finite());
                p
            });
            for c in &a.fill.path.commands {
                if let PathCommand::MoveTo(p) | PathCommand::LineTo(p) = *c {
                    let (x, y) = (p.x + a.anchor[0], p.y + a.anchor[1]);
                    b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
                }
            }
            (b, a.color)
        })
        .collect();
    let want = [
        ([30.0, 50.0, 50.0, 60.0], Color::new(255, 0, 0, 255)),
        ([35.0, 5.0, 95.0, 45.0], Color::new(0, 0, 255, 255)),
        ([80.0, 70.0, 84.0, 78.0], Color::new(0, 255, 0, 255)),
    ];
    assert_eq!(got, want);
    // The same frame with its ids the other way round.
    let mut turned = demo.clone();
    let turn = |id: FillId| FillId(100 - id.0);
    let desc = &mut turned.desc;
    desc.fills = desc
        .fills
        .iter()
        .map(|(&i, f)| (turn(i), f.clone()))
        .collect();
    for i in &mut desc.frame.instances {
        i.fill = turn(i.fill);
    }
    turned.anchors = demo.anchors.iter().map(|(&i, &a)| (turn(i), a)).collect();
    turned.control_boxes = BTreeMap::new();
    assert_eq!(Art::of(&turned).unwrap(), art);
    assert!(Art::of(&load(rects, 100)).is_err(), "100 units square");
    let faint = load(&format!(r#"<g opacity="0.5">{rects}</g>"#), 200);
    assert!(Art::of(&faint).is_err(), "a translucent group");
}

// ---------------------------------------------------------------- the frames

/// The fills a frame rasterizes: the characters' 8 · 91, and with `remade`
/// every scrolled one, 20 of the playfield and the layers' (5 · 182, or 5
/// hills).
fn made(policy: Policy, hills: bool) -> u64 {
    let layers = if hills { 5 } else { 5 * 182 };
    match policy {
        Policy::Whole => 728,
        Policy::Remade => 728 + 20 + layers,
        _ => unreachable!("a8's tests hold whole and remade only"),
    }
}

/// Each frame of both policies, on both scenes, until every layer has come to
/// draw another copy first (frames 0 to 8 of `whole`, 0 to 30 of `remade`),
/// on `metal`:
///
/// - equals [`expected`] byte for byte;
/// - rasterizes 728 fills for `whole` (section 6's count), frame 0
///   included, and 1,658 or 753 for `remade`, every one from an uploaded
///   path;
/// - has the instances of the sky, the copies the frame shows, the
///   playfield and the characters;
/// - leaves held exactly the rasters it drew less the characters', so as
///   many after every frame, and none of a frame before that it did not
///   ask for;
/// - uploads no path.
///
/// Catches: an offset off by a pixel or a quarter; a camera of the wrong
/// frame; a layer that does not wrap; parts out of order; characters
/// turned the other way or about their corner; the layers rasterized again
/// by `whole`, or kept by `remade`; set-up's rasters left for frame 0's
/// flush; rasters that are not released, or the sky's released; paths
/// flattened and uploaded a frame; fills prepared on the CPU.
#[test]
fn frames_equal_simds() {
    if !gpu("frames_equal_simds") {
        return;
    }
    for hills in [false, true] {
        let scene = scene(hills);
        for policy in POLICIES {
            let mut w = GameFrames::new(policy, &scene, TILE).unwrap();
            let uploaded = paths(&mut w);
            let mut before: BTreeSet<RasterId> = BTreeSet::new();
            let last = match policy {
                Policy::Whole => 8,
                Policy::Remade => 30,
                _ => unreachable!("a8's tests hold whole and remade only"),
            };
            for k in 1..=LAYERS {
                let pitch = f64::from(layer_pitch(k, SMALL));
                let passed = |f| (-layer_x(k, SMALL, camera(policy, f)) / pitch).floor();
                assert!(passed(last) > passed(0), "{policy:?}, layer {k}");
            }
            for f in 0..=last {
                let what = format!("{policy:?}, hills {hills}, frame {f}");
                step(&mut w, &what);
                let log = w.metal().flush_log();
                let fills = made(policy, hills);
                assert_eq!(u64::from(log.fills), fills, "{what}");
                assert_eq!(log.flat_fills, log.fills, "{what}");
                assert_pixels(&w.pixels(), &expected(&scene, policy, f), &what);

                let camera = camera(policy, f);
                let copies: usize = (1..=LAYERS)
                    .map(|k| layer_copies(k, SMALL, camera).len())
                    .sum();
                let layers = if hills { 5 } else { 182 * copies };
                let drawn = w.drawn().instances.clone();
                assert_eq!(drawn.len(), 1 + layers + 500 + 728, "{what}");
                let kept: BTreeSet<RasterId> =
                    drawn[..1 + layers + 500].iter().map(|i| i.raster).collect();
                let now = held(&mut w);
                assert_eq!(now, kept, "{what}: held");
                let sets = if hills { 5 } else { 910 };
                assert_eq!(now.len(), 1 + sets + 20, "{what}");
                let same = now.intersection(&before).count();
                match policy {
                    _ if f == 0 => {}
                    Policy::Whole => assert_eq!(same, now.len(), "{what}: kept"),
                    Policy::Remade => assert_eq!(same, 1, "{what}: the sky's alone"),
                    _ => unreachable!("a8's tests hold whole and remade only"),
                }
                before = now;
            }
            assert_eq!(paths(&mut w), uploaded, "{policy:?}, hills {hills}");
        }
    }
}

/// A frame's rows are section 6's, in its order; `gpu_frame` is the
/// render's GPU time and `gpu_flush`; `prepare_wall` is within `frame_wall`.
/// On this small scene no flush is early. With the renderer's floor for an
/// early flush at 1 piece (design/019's T2), each frame's one call makes
/// one early flush, whose GPU time is `gpu_flush`, and the pixels are the
/// same.
///
/// Catches: early flushes turned off, as `frame-gpuflat-metal` has them;
/// `gpu_cb_plain` for `gpu_frame`; a flush of an earlier frame counted; the
/// layers and the characters rasterized by two calls.
#[test]
fn the_rows() {
    if !gpu("the_rows") {
        return;
    }
    let scene = scene(false);
    for policy in POLICIES {
        let mut w = GameFrames::new(policy, &scene, TILE).unwrap();
        for f in 0..4 {
            if f == 2 {
                w.metal().set_tail_floor(1);
            }
            let what = format!("{policy:?} frame {f}");
            let out = step(&mut w, &what);
            let names: Vec<&str> = out.rows.iter().map(|(k, _)| k.as_str()).collect();
            assert_eq!(
                names,
                [
                    "frame_wall",
                    "frame_cpu",
                    "prepare_wall",
                    "gpu_flush",
                    "gpu_frame"
                ],
                "{what}"
            );
            let v: Vec<f64> = out.rows.iter().map(|(_, v)| *v).collect();
            let (start, end) = out.gpu.expect("the render's GPU times");
            let render = (end - start) * 1e6;
            assert!(render > 0.0 && near(v[4], render + v[3]), "{what}: {v:?}");
            assert!(v[2] > 0.0 && v[2] <= v[0], "{what}: {v:?}");
            let early = u32::from(f >= 2);
            assert_eq!(w.metal().flush_log().early, early, "{what}");
            assert_eq!(v[3] > 0.0, f >= 2, "{what}: gpu_flush {}", v[3]);
            assert_pixels(&w.pixels(), &expected(&scene, policy, f), &what);
        }
    }
}

/// A checked block's items: `pixels`, then the counts by section 6's names
/// over frames 0 and 1, each worked out here; and its next frame is frame 2.
///
/// READING: `GameCounts`' (`fills_in_view` counts a raster once, and only
/// with an instance whose bound's box meets the surface; what is held is
/// read after the releases); one value a check frame.
///
/// Catches: pieces of set-up's rasters, or of the characters left out;
/// bytes of released rasters; chains of the last flush only; a check that
/// leaves the wave at frame 0.
#[test]
fn the_check_gives_the_items() {
    if !gpu("the_check_gives_the_items") {
        return;
    }
    for hills in [false, true] {
        let scene = scene(hills);
        for policy in POLICIES {
            let what = format!("{policy:?}, hills {hills}");
            let (mut w, items) = game_checked(block(policy), "test", &scene, TILE).unwrap();
            let names: Vec<&str> = items.iter().map(|(k, _)| k.as_str()).collect();
            assert_eq!(names[0], "pixels", "{what}");
            let counts = [
                "fills_in_view",
                "instances",
                "pieces_bound",
                "candidates",
                "keys_skipped",
                "chains",
                "rasters_held",
                "raster_bytes",
                "phases_held",
            ];
            let of = |name: &str| -> Vec<u64> {
                let (_, v) = items
                    .iter()
                    .find(|(k, _)| k == name)
                    .unwrap_or_else(|| panic!("{what}: no item {name}"));
                v.split(',').map(|v| v.parse().unwrap()).collect()
            };
            for name in counts {
                assert_eq!(of(name).len(), 2, "{what}: {name}");
            }
            // Another block of the same frames, for what the renderer says.
            let mut again = GameFrames::new(policy, &scene, TILE).unwrap();
            for f in 0..2u64 {
                let what = format!("{what}, frame {f}");
                let i = f as usize;
                step(&mut again, &what);
                let (pieces, seen) = bounds(&scene, policy, f);
                assert_eq!(of("pieces_bound")[i], pieces, "{what}");
                assert_eq!(of("fills_in_view")[i], seen, "{what}");
                let drawn = again.drawn().instances.len() as u64;
                assert_eq!(of("instances")[i], drawn, "{what}");
                let r = again.metal();
                assert_eq!(of("candidates")[i], r.key_log().candidates, "{what}");
                assert_eq!(of("keys_skipped")[i], r.keys_skipped(), "{what}");
                let chains = u64::from(r.flush_log().chains);
                assert_eq!(of("chains")[i], chains, "{what}");
                r.flush();
                let held = held(&mut again);
                assert_eq!(of("rasters_held")[i], held.len() as u64, "{what}");
                let r = again.metal();
                let bytes: u64 = held
                    .iter()
                    .map(|&id| Intermediates::bytes(r, id).unwrap().bytes)
                    .sum();
                assert_eq!(of("raster_bytes")[i], bytes, "{what}");
                assert_eq!(of("phases_held")[i], 1, "{what}");
            }
            // Five layers of a fill that never shows.
            let made = of("rasters_held")[0] + 728;
            let unseen = if hills { 0 } else { 5 };
            assert_eq!(of("fills_in_view")[0], made - unseen, "{what}");
            if hills {
                // The sky and the hills are opaque and wide.
                assert!(of("keys_skipped")[0] > 0, "{what}");
            }
            step(&mut w, &what);
            assert_pixels(&w.pixels(), &expected(&scene, policy, 2), &what);
        }
    }
}

/// Σ of the piece bounds of the fills frame `f` rasterizes, and how many
/// distinct fills have an instance whose bound's box meets the surface.
fn bounds(scene: &Scene, policy: Policy, f: u64) -> (u64, u64) {
    let (size, camera) = (scene.size, camera(policy, f));
    let (w, h) = (f64::from(size.width), f64::from(size.height));
    let (mut pieces, mut seen) = (0, 1);
    // A fill's pieces, and whether it shows with its corner at any of `at`.
    let mut add = |a: &ArtFill, s: f64, turn: f64, at: &[[f64; 2]], new: bool| {
        let (sin, cos) = turn.sin_cos();
        let m = Transform::new(s * cos, s * -sin, s * sin, s * cos);
        let flat = flatten(&a.fill.path, a.fill.rule, level(s)).unwrap();
        let figures = validate_flat(&flat).unwrap();
        let mut shows = false;
        for (n, at) in at.iter().enumerate() {
            let t = [
                m.m00 * a.anchor[0] + m.m01 * a.anchor[1] + at[0],
                m.m10 * a.anchor[0] + m.m11 * a.anchor[1] + at[1],
            ];
            let p = place_figures(&figures, m, t).unwrap();
            let b = validate_placed(&figures, &p).unwrap();
            if n == 0 && new {
                pieces += b.pieces;
            }
            shows |= b.column0 < size.width as i32
                && b.column0 + b.columns as i32 > 0
                && b.row0 < size.height as i32
                && b.row0 + b.rows as i32 > 0;
        }
        seen += u64::from(shows);
    };
    let again = policy == Policy::Remade;
    for k in 1..=LAYERS {
        if scene.hills {
            let hill = ArtFill {
                fill: Fill {
                    path: hill_path(k, size),
                    rule: FillRule::NonZero,
                    transform: Transform::IDENTITY,
                },
                anchor: [0.0; 2],
                color: GREENS[k - 1],
                opacity: 255,
            };
            add(&hill, 1.0, 0.0, &[[hill_x(k, camera), 0.0]], again);
            continue;
        }
        let height = layer_height(k, size);
        let at: Vec<[f64; 2]> = layer_copies(k, size, camera)
            .iter()
            .map(|&x| [x, h - height])
            .collect();
        for a in &scene.art.fills {
            add(a, height / 200.0, 0.0, &at, again);
        }
    }
    for k in 0..20 {
        let at: Vec<[f64; 2]> = (k..500)
            .step_by(20)
            .map(|i| playfield_at(i, size, camera))
            .collect();
        add(&scene.art.fills[9 * k], 0.25 * h / 200.0, 0.0, &at, again);
    }
    for c in 0..CHARACTERS {
        let (s, turn) = (h / 1080.0, character_angle(c, f));
        let (sin, cos) = turn.sin_cos();
        let at = [
            (c as f64 + 0.5) * w / 8.0 - 100.0 * s * (cos - sin),
            0.75 * h - 100.0 * s * (sin + cos),
        ];
        for a in scene.art.fills.iter().step_by(2) {
            add(a, s, turn, &[at], true);
        }
    }
    (pieces, seen)
}

/// The unit `game:1920x1080`'s scene is the Tiger's, 182 fills whose ink
/// lies within its square's sides; `whole` passes its check, rasterizes 728
/// fills a frame and draws 23 Tigers in the layers: 5,415 instances. Skips
/// where the Tiger's file is absent.
///
/// Catches: a level that `place` refuses at the real scales; a count that
/// holds on the tests' picture only.
#[test]
fn the_tigers_frames() {
    if !gpu("the_tigers_frames") {
        return;
    }
    let scene = match game_scene("1920x1080") {
        Err(e) if e.contains("the demo needs the file") => {
            println!("SKIPPED: the_tigers_frames: the Tiger's file is absent");
            return;
        }
        other => other.unwrap(),
    };
    assert_eq!((scene.size, scene.hills), (HD, false));
    assert_eq!(scene.art.fills.len(), 182);
    let xs = scene.art.fills.iter().flat_map(|a| {
        let mut xs = Vec::new();
        for c in &a.fill.path.commands {
            match *c {
                PathCommand::MoveTo(p) | PathCommand::LineTo(p) => xs.push(p.x),
                PathCommand::QuadTo(c, p) => xs.extend([c.x, p.x]),
                PathCommand::CubicTo(c, d, p) => xs.extend([c.x, d.x, p.x]),
                PathCommand::Close => {}
            }
        }
        xs.into_iter().map(|x| x + a.anchor[0])
    });
    let (lo, hi) = xs.fold((f64::MAX, f64::MIN), |(l, h), x| (l.min(x), h.max(x)));
    assert!(lo >= 0.0 && hi <= 200.0, "ink from {lo} to {hi}");
    let (mut w, _) = game_checked(block(Policy::Whole), "test", &scene, TILE).unwrap();
    step(&mut w, "frame 2");
    assert_eq!(w.metal().flush_log().fills, 728);
    assert_eq!(w.drawn().instances.len(), 1 + 23 * 182 + 500 + 728);
}
