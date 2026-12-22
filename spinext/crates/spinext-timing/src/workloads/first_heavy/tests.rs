// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `first-heavy` blocks (design/020 step a7) on small scenes of the
//! tests' own: a typing step of a synthetic desktop of 640 × 400
//! ([`typed`]), and five fills on 320 × 200 through `bench-second`'s frames
//! ([`drawing`]). Tests that draw run only with `SPINEXT_REQUIRE_METAL=1`.
//!
//! **No test depends on the machine's speed.** Frames are told apart by
//! their number and their rows' names; what a frame made is read from the
//! renderer's flush log and timeline, and from pixels. A time is only held
//! against another that contains it (a slot's wall time against its parts',
//! a render's GPU time against its own row), which a slow or busy machine
//! cannot reverse; a wrong frame may then pass on a machine that is held up,
//! but no right one fails.

use std::collections::BTreeSet;
use std::time::Instant;

use spinext_core::{Color, Frame, Target};
use spinext_metal::renderer::testing::Hooks;
use spinext_testkit::multiapp::{
    Config, Granularity, Interaction, MultiApp, TextSource, WindowKind, noto_sans,
};

use super::*;
use crate::compare::{BuildData, Verdict, compare_rows};
use crate::demo::frame::{Preparation, Stage};
use crate::demo::scenes::{BenchScene, Home, TIGER};
use crate::demo::view::RendererKind;
use crate::run::block_items;
use crate::stats::{EstablishedRule, SlowThresholds};
use crate::tsv::{RunRecord, SampleRecord};
use crate::workloads::app_counts::{ratio_pairs, ratio_rows};
use crate::workloads::bench::{SecondKind, scripted_views, second_kinds_of, unit_parts};
use crate::workloads::bench_blocks::bench_scene;
use crate::workloads::gpu_probe::{WorkFactor, take_runs};
use crate::workloads::stages::{cpu_bytes, with_damage};
use crate::workloads::{
    BENCH_SECOND_UNITS, FIRST_HEAVY_UNITS, Params, ProbeWhen, TYPING_STEPS, Unit, frame_records,
    typing_steps,
};

const TILE: TileSize = TileSize::T16;
const LIGHT_ROWS: [&str; 2] = ["light_wall", "light_gpu"];
const HEAVY_ROWS: [&str; 4] = ["heavy_wall", "heavy_cpu", "heavy_prepare", "heavy_gpu"];

const fn paced(light: usize, period_ns: u64, load: Load) -> HeavyBlock {
    HeavyBlock::Paced {
        light,
        period_ns,
        load,
    }
}

fn gpu(test: &str) -> bool {
    if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
        println!("SKIPPED: {test}: SPINEXT_REQUIRE_METAL is not set");
        return false;
    }
    true
}

/// The second step of a synthetic desktop typed into, one fill a glyph: its
/// damage is the typed glyph's and the caret's.
fn typed() -> SceneDesc {
    let mut app = MultiApp::new(Config {
        size: SurfaceSize::new(640, 400),
        granularity: Granularity::Glyph,
        text: TextSource::Synthetic,
        ..Config::default()
    })
    .expect("a synthetic desktop");
    let window = app.window_of(WindowKind::Document).expect("a document");
    let recording = app.interact(Interaction::Type { window, chars: 1 }, 3);
    recording.sequence.steps[1].scene.clone()
}

/// Five fills, one of them a stroke's outline, two of them over the centre.
const DRAWING: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 80">
  <rect x="5" y="5" width="40" height="30" fill="#c03020"/>
  <path d="M 50 10 C 90 0 95 40 60 45 Z" fill="#2050c0" stroke="#000" stroke-width="2"/>
  <circle cx="50" cy="45" r="7" fill="#20a040"/>
  <rect x="20" y="60" width="70" height="9" fill="#806010"/>
</svg>"##;
const FILLS: u32 = 5;

fn drawing() -> BenchUnit {
    let dims = (320, 200);
    let scene = BenchScene {
        home: Home::SceneSize,
        ..TIGER
    };
    let (demo, home) = bench_scene(&scene, DRAWING, dims).expect("the drawing");
    assert_eq!(demo.desc.frame.instances.len(), FILLS as usize);
    BenchUnit {
        name: "test",
        dims,
        size: SurfaceSize::new(dims.0, dims.1),
        demo,
        home,
        source: "test",
        reference: RendererKind::Cpu,
        reference_note: "equal to cpu",
    }
}

/// `cpu`'s full redraws of the two views a kind's heavy frames take in turn.
fn redraws(u: &BenchUnit, kind: BenchKind) -> Vec<Vec<u8>> {
    let mut stage = Stage::with_preparation(RendererKind::Cpu, Preparation::Second).unwrap();
    scripted_views(kind, u.home, u.dims)
        .expect("two views")
        .iter()
        .map(|v| {
            let mut target = Target::new(u.size);
            stage
                .draw_into(&u.demo, v, u.demo.background, TILE, &mut target)
                .unwrap();
            target.into_bytes()
        })
        .collect()
}

#[track_caller]
fn checked<'a>(block: HeavyBlock, scene: HeavyScene<'a>) -> HeavyFrames<'a> {
    heavy_checked(block, "test", scene, TILE)
        .expect("the check")
        .0
}

/// One frame as the host runs it: `setup`, then `frame`.
#[track_caller]
fn step(w: &mut HeavyFrames<'_>, what: &str) -> FrameOut {
    w.setup().unwrap_or_else(|e| panic!("{what}: setup: {e}"));
    w.frame().unwrap_or_else(|e| panic!("{what}: frame: {e}"))
}

fn names(out: &FrameOut) -> Vec<&str> {
    out.rows.iter().map(|(k, _)| k.as_str()).collect()
}

#[track_caller]
fn row(out: &FrameOut, name: &str) -> f64 {
    let v: Vec<f64> = out
        .rows
        .iter()
        .filter(|(k, _)| k == name)
        .map(|(_, v)| *v)
        .collect();
    assert_eq!(v.len(), 1, "{name}: {:?}", names(out));
    v[0]
}

/// The GPU time of a frame's own render, microseconds.
#[track_caller]
fn render_us(out: &FrameOut) -> f64 {
    let (start, end) = out.gpu.expect("the render's GPU times");
    (end - start) * 1e6
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-6 * a.abs().max(b.abs()).max(1.0)
}

// ------------------------------------------------- names, units and pairs

/// The names of a unit's blocks after `first-heavy/{unit}/`, in order.
const NAMES: [&str; 9] = [
    "b2b",
    "after 1 light; paced 8.33 ms",
    "after 1 light; paced 16.7 ms",
    "after 10 light; paced 8.33 ms",
    "after 10 light; paced 16.7 ms",
    "after 30 light; paced 8.33 ms",
    "after 30 light; paced 16.7 ms",
    "after 30 light; paced 8.33 ms; warm",
    "after 30 light; paced 8.33 ms; spin",
];

fn units() -> [&'static str; 3] {
    FIRST_HEAVY_UNITS.map(|u| match u {
        Unit::FirstHeavy(unit) => unit,
        _ => panic!("{u:?}"),
    })
}

/// Section 5's nine blocks of each unit, in its order, with their periods
/// and names.
///
/// READING: `heavy_blocks`' (N outside, the period inside).
///
/// Catches: `warm` or `spin` at 16.7 ms or at another N; a period rounded
/// to its name (8,330,000 ns); a block left out; a name without its unit.
#[test]
fn the_blocks_and_their_names() {
    const P8: u64 = 8_333_333;
    const P16: u64 = 16_666_667;
    let want = [
        HeavyBlock::B2b,
        paced(1, P8, Load::None),
        paced(1, P16, Load::None),
        paced(10, P8, Load::None),
        paced(10, P16, Load::None),
        paced(30, P8, Load::None),
        paced(30, P16, Load::None),
        paced(30, P8, Load::Warm),
        paced(30, P8, Load::Spin),
    ];
    assert_eq!(heavy_blocks(), want);
    for unit in units() {
        let got: Vec<String> = heavy_blocks().iter().map(|b| b.name(unit)).collect();
        assert_eq!(got, NAMES.map(|n| format!("first-heavy/{unit}/{n}")));
    }
}

/// Each unit's frames are section 5's: Glyph's typing step; Paris's move
/// and Tiger's zoom, each a block of the `bench-second` unit of the
/// surface the unit's name gives.
///
/// Catches: Paris's zoom ("not a unit") for its move; Tiger at 1280 × 800;
/// a kind that `bench-second` does not run.
#[test]
fn the_units_frames() {
    let want = [
        HeavyUnit::Typing,
        HeavyUnit::Bench("tiger-2048x2048", BenchKind::Zoom),
        HeavyUnit::Bench("paris-1280x800", BenchKind::Move),
    ];
    assert_eq!(units().map(heavy_unit), want.map(Some));
    for (unit, of) in units().into_iter().zip(want) {
        if let HeavyUnit::Bench(name, kind) = of {
            assert!(BENCH_SECOND_UNITS.contains(&Unit::BenchSecond(name)));
            let (scene, (w, h)) = unit_parts(name).unwrap();
            assert!(second_kinds_of(scene).contains(&SecondKind::Bench(kind)));
            assert!(unit.starts_with(scene) && unit.ends_with(&format!("-{w}x{h}")));
        }
    }
    for no in ["", "glyph", "paris-1280x800", "first-heavy:glyph-1280x800"] {
        assert_eq!(heavy_unit(no), None, "{no:?}");
    }
}

/// `ratio_pairs()` holds section 7's pairs of the group, in order: each of
/// the six paced blocks over `b2b`, `warm` and `spin` over the paced block
/// they repeat, a unit after another, on the `heavy_*` rows, Glyph's without
/// `heavy_prepare`, which is 0 on both sides there. Over samples of one unit
/// alone every ratio is a number.
///
/// READING: `heavy_pairs`'.
///
/// Catches: `b2b` over paced; `warm` over `b2b`, or over 16.7 ms; a
/// `light_*` row, which `b2b` has not (an error in every comparison), or
/// `warm_wall`; Glyph's 0 over 0; a pair left out of `ratio_pairs()`.
#[test]
#[ignore = "a7"]
fn the_pairs() {
    let got: Vec<(String, String, Vec<String>)> = ratio_pairs()
        .into_iter()
        .filter(|p| {
            [&p.num, &p.den]
                .iter()
                .any(|b| b.starts_with("first-heavy/"))
        })
        .map(|p| (p.num, p.den, p.rows))
        .collect();
    let mut want = Vec::new();
    for unit in units() {
        let name = |i: usize| format!("first-heavy/{unit}/{}", NAMES[i]);
        let rows: Vec<String> = HEAVY_ROWS
            .iter()
            .filter(|r| unit != "glyph-1280x800" || **r != "heavy_prepare")
            .map(|r| r.to_string())
            .collect();
        for (num, den) in (1..=6).map(|i| (i, 0)).chain([(7, 5), (8, 5)]) {
            want.push((name(num), name(den), rows.clone()));
        }
    }
    assert_eq!(got, want);

    // One run of the Glyph unit alone: a value a row a block, `heavy_prepare`
    // 0, `light_*` in paced blocks only.
    let mut samples = Vec::new();
    for (i, n) in NAMES.iter().enumerate() {
        let light = LIGHT_ROWS.iter().filter(|_| i > 0);
        for r in HEAVY_ROWS.iter().chain(light) {
            samples.push(SampleRecord {
                run: 1,
                block: format!("first-heavy/glyph-1280x800/{n}"),
                row: r.to_string(),
                value_us: Some(if *r == "heavy_prepare" { 0.0 } else { 2.0 }),
                ..SampleRecord::default()
            });
        }
    }
    let rows = ratio_rows(&samples, &samples, &ratio_pairs()).unwrap();
    assert_eq!(rows.len(), 8 * 3);
    assert!(rows.iter().all(|r| r.median == 1.0), "{rows:?}");
}

/// The typing unit's scene is step 15 of the recording, the one of
/// [`TYPING_STEPS`]' three between 1 and 29.
///
/// Catches: step 1 or 29, or an index taken for a step.
#[test]
#[ignore = "a7"]
fn the_typing_step() {
    if noto_sans().is_none() {
        println!("SKIPPED: the_typing_step: the corpus has no Noto Sans");
        return;
    }
    assert_eq!(TYPING_STEPS, [1, 15, 29]);
    let steps = typing_steps("glyph").unwrap();
    assert!(steps[0] != steps[1] && steps[1] != steps[2]);
    let got = typing_scene().unwrap();
    assert!(got == steps[1], "damage {:?}", got.frame.damage);
}

// ---------------------------------------------------------------- the cycle

/// The warm-up is the smallest multiple of N + 1 at or over 30, the timed
/// frames 31 cycles'.
///
/// Catches: 30 for every N (the timed frames then start inside a cycle);
/// the multiple below 30, or over it where 30 is one; 31 frames for 31
/// cycles, or cycles of N.
#[test]
#[ignore = "a7"]
fn the_warm_up_and_the_timed_frames() {
    for (light, want) in [
        (1, 30),
        (2, 30),
        (4, 30),
        (6, 35),
        (10, 33),
        (29, 30),
        (30, 31),
    ] {
        assert_eq!(warmup_frames(light), want, "N = {light}");
    }
    assert_eq!(CYCLES, 31);
    for (light, want) in [(1, 62), (10, 341), (30, 961)] {
        assert_eq!(timed_frames(light, CYCLES), want, "N = {light}");
    }
    assert_eq!(timed_frames(1, 2), 4);
}

/// Exactly one heavy slot in every N + 1 frames, the last of them, from the
/// first warm-up frame to the last timed one; the first timed frame starts
/// a cycle; in `b2b` every frame is heavy.
///
/// Catches: the design's mutation, a heavy slot every cycle but one; a
/// cycle of N frames; the heavy frame first; a cycle counted from the first
/// timed frame alone or from 1.
#[test]
#[ignore = "a7"]
fn one_heavy_slot_a_cycle_at_the_same_place() {
    for light in [1, 2, 10, 30] {
        let block = paced(light, 8_333_333, Load::None);
        let warmup = warmup_frames(light);
        let all: Vec<Slot> = (0..warmup + timed_frames(light, CYCLES))
            .map(|f| slot(block, f as u64))
            .collect();
        let mut cycle = vec![Slot::Light; light];
        cycle.push(Slot::Heavy);
        assert_eq!(all.len() % cycle.len(), 0, "N = {light}");
        assert!(all.chunks(light + 1).all(|c| c == cycle), "N = {light}");
        assert_eq!(all[warmup..].chunks(light + 1).count(), CYCLES);
    }
    assert!((0..100).all(|f| slot(HeavyBlock::B2b, f) == Slot::Heavy));
}

// --------------------------------------------------------------- the frames

/// A colour no scene here has.
const POISON: Color = Color {
    r: 255,
    g: 0,
    b: 255,
    a: 255,
};

/// The renderer's whole target set to [`POISON`].
fn poison(w: &mut HeavyFrames<'_>, size: SurfaceSize) {
    let r = w.metal();
    let blank = Frame::new(size, POISON);
    r.render_in_place(&blank, TILE, &blank.damage)
        .unwrap()
        .wait();
    r.take_render_times();
}

/// `redraw` in the tiles `damage` touches, which are what a render in place
/// draws, [`POISON`] outside them.
fn over_poison(redraw: &[u8], size: SurfaceSize, damage: &[Rect]) -> Vec<u8> {
    let mut out = [255, 0, 255, 255].repeat(redraw.len() / 4);
    let t = TILE.pixels() as i32;
    for d in damage {
        for (i, px) in out.chunks_mut(4).enumerate() {
            let (x, y) = (i as i32 % size.width as i32, i as i32 / size.width as i32);
            let (x0, y0) = (x / t * t, y / t * t);
            if d.x0 < x0 + t && x0 < d.x1 && d.y0 < y0 + t && y0 < d.y1 {
                px.copy_from_slice(&redraw[4 * i..4 * i + 4]);
            }
        }
    }
    out
}

/// Three cycles of two light frames and a heavy one of `scene`, a frame at
/// a time:
///
/// - the rows are the light ones on a light frame and the heavy ones on a
///   heavy one, in section 5's order;
/// - the renderer's flush log, emptied before the frame, holds `made` fills
///   after a heavy frame and none after a light one;
/// - in the first and third cycle the pixels after each frame are the full
///   redraw of the last heavy frame's view, `redraws` holding `cpu`'s of
///   each view and the heavy frames taking them in turn;
/// - in the second the target is poisoned before each frame, so that the
///   pixels show what the frame drew: `light` on a light frame, the whole
///   surface on a heavy one.
fn frames_as_the_table(
    scene: HeavyScene<'_>,
    size: SurfaceSize,
    redraws: &[Vec<u8>],
    light: &[Rect],
    made: u32,
) {
    for redraw in redraws {
        assert!(!redraw.chunks(4).any(|p| p == [255, 0, 255, 255]));
    }
    if let [a, b] = redraws {
        let [a, b] = [a, b].map(|r| over_poison(r, size, light));
        assert!(a != b, "the views look alike in the light frames' damage");
    }
    let mut w = checked(paced(2, 8_333_333, Load::None), scene);
    // The view of the last heavy frame, set by the first frame's pixels.
    let mut view = None;
    for f in 0..9 {
        let heavy = f % 3 == 2;
        let poisoned = f / 3 == 1;
        if poisoned {
            poison(&mut w, size);
        }
        w.metal().flush();
        let out = step(&mut w, &format!("frame {f}"));
        let want: &[&str] = if heavy { &HEAVY_ROWS } else { &LIGHT_ROWS };
        assert_eq!(names(&out), want, "frame {f}");
        let fills = w.metal().flush_log().fills;
        assert_eq!(fills, if heavy { made } else { 0 }, "frame {f}: rasters");
        let got = w.pixels().unwrap();
        if f == 0 {
            view = redraws.iter().position(|r| *r == got);
            assert!(view.is_some(), "frame 0 is no full redraw");
            continue;
        }
        let mut v = view.unwrap();
        if heavy {
            v = (v + 1) % redraws.len();
            view = Some(v);
        }
        if poisoned && !heavy {
            let want = over_poison(&redraws[v], size, light);
            assert!(got == want, "frame {f}: the light frame's damage");
        } else {
            assert!(got == redraws[v], "frame {f}: not view {v}'s full redraw");
        }
    }
}

/// `glyph`'s frames as [`frames_as_the_table`]: the light one draws the
/// step's damage; neither makes a raster.
///
/// Catches: the light frame over the whole surface or over the centre; the
/// heavy one over the step's damage; rasters made each heavy frame.
#[test]
#[ignore = "a7"]
fn typing_frames() {
    if !gpu("typing_frames") {
        return;
    }
    let desc = typed();
    let (size, damage) = (desc.frame.size, desc.frame.damage.clone());

    let redraw = cpu_bytes(&with_damage(&desc, vec![Rect::of_surface(size)]), TILE).unwrap();
    frames_as_the_table(HeavyScene::Typing(&desc), size, &[redraw], &damage, 0);
}

/// A move frame's and a zoom frame's as [`frames_as_the_table`]: the light
/// one draws the last heavy frame again over the 64 × 64 px at the centre;
/// a zoom makes every raster, a move and a light frame none.
///
/// Catches: a light frame that builds its view again or draws the other
/// view, or a frame of rasters since released; a heavy frame that keeps one
/// view (no raster to make); a light frame over the whole surface.
#[test]
#[ignore = "a7"]
fn bench_frames() {
    if !gpu("bench_frames") {
        return;
    }
    let of = |w, h| centre(SurfaceSize::new(w, h));
    assert_eq!(of(1280, 800), Rect::new(608, 368, 672, 432));
    assert_eq!(of(2048, 2048), Rect::new(992, 992, 1056, 1056));
    let u = drawing();
    for (kind, made) in [(BenchKind::Move, 0), (BenchKind::Zoom, FILLS)] {
        let light = [Rect::new(128, 68, 192, 132)];
        let scene = HeavyScene::Bench(&u, kind);
        frames_as_the_table(scene, u.size, &redraws(&u, kind), &light, made);
    }
}

/// `*_gpu` is the render's GPU time and that of the flushes made in command
/// buffers of their own before it. On a zoom frame whose flush is made early
/// (the tail floor set to 1 piece, as Tiger's at 2048 × 2048 is by its size)
/// `heavy_gpu` is above the render's alone; on a move frame, a typing frame
/// and every light frame, which flush nothing apart, it equals it. The rows
/// of a heavy frame fit in one another; `heavy_prepare` is the bench frames'
/// build and release, and 0 on the typing frame.
///
/// READING: `heavy_prepare` on Glyph, as the module has it.
///
/// Catches: `gpu_cb_plain` for `gpu_frame`, which loses design/019's early
/// chains; a flush or a render of the check or of the frame before counted
/// in; `heavy_prepare` left at 0, or `heavy_wall` in its place.
#[test]
#[ignore = "a7"]
fn gpu_rows_hold_the_early_flush() {
    if !gpu("gpu_rows_hold_the_early_flush") {
        return;
    }
    let u = drawing();
    let desc = typed();
    let zoom = HeavyScene::Bench(&u, BenchKind::Zoom);
    for (what, scene, early) in [
        ("zoom, early", zoom, 1),
        ("move", HeavyScene::Bench(&u, BenchKind::Move), 0),
        ("typing", HeavyScene::Typing(&desc), 0),
    ] {
        let mut w = checked(paced(1, 8_333_333, Load::None), scene);
        w.metal().set_tail_floor(1);
        for f in 0..4 {
            w.metal().flush();
            let out = step(&mut w, what);
            let render = render_us(&out);
            assert!(render > 0.0, "{what} {f}");
            if f % 2 == 0 {
                assert!(near(row(&out, "light_gpu"), render), "{what} {f}");
                continue;
            }
            assert_eq!(w.metal().flush_log().early, early, "{what} {f}");
            let gpu = row(&out, "heavy_gpu");
            if early > 0 {
                assert!(gpu > render && !near(gpu, render), "{what} {f}");
            } else {
                assert!(near(gpu, render), "{what} {f}: {gpu} {render}");
            }
            let [wall, cpu, prepare] =
                ["heavy_wall", "heavy_cpu", "heavy_prepare"].map(|r| row(&out, r));
            assert!(cpu > 0.0 && render < wall, "{what} {f}: {:?}", out.rows);
            if matches!(scene, HeavyScene::Typing(_)) {
                assert_eq!(prepare, 0.0, "{what} {f}");
            } else {
                assert!(prepare > 0.0 && prepare < wall, "{what} {f}: {prepare}");
            }
        }
    }
}

/// `b2b` draws heavy frames only, with their rows and no load.
///
/// Catches: light frames, or a `warm_wall`, in `b2b`.
#[test]
#[ignore = "a7"]
fn b2b_is_heavy_frames_only() {
    if !gpu("b2b_is_heavy_frames_only") {
        return;
    }
    let u = drawing();
    let mut w = checked(HeavyBlock::B2b, HeavyScene::Bench(&u, BenchKind::Zoom));
    for f in 0..4 {
        w.metal().flush();
        let out = step(&mut w, "b2b");
        assert_eq!(names(&out), HEAVY_ROWS, "frame {f}");
        assert_eq!(w.metal().flush_log().fills, FILLS, "frame {f}");
        assert_eq!(w.load(), None, "frame {f}");
    }
}

/// The loads, on four frames of each kind of paced block at N = 1:
///
/// - a light frame, `setup`, and every frame of a block without a load run
///   none;
/// - `warm`'s heavy slot runs the probe's largest dispatch, for at least
///   10 ms; `spin`'s takes at least 10 ms and runs no probe; each ends before
///   the frame's render starts on the GPU;
/// - `warm_wall` is on `warm`'s heavy frames alone and at least 10 ms, and
///   neither load is in a `heavy_*` row: the slot's wall time holds the load
///   and `heavy_wall`, one beside the other;
/// - every frame commits one command buffer on the renderer's timeline, its
///   render, whatever its slot runs first.
///
/// The harness submits to the GPU in two places, the renderer and
/// `GpuProbe::run`: the timeline counts the first, `take_runs` the second.
/// A command buffer made elsewhere would not be seen. That the probe's queue
/// is not the renderer's is `GpuProbe::new`'s.
///
/// Speed: a load ends when its time has passed, so 10 ms is its least; the
/// rest is what one span contains.
///
/// Catches: a load in `setup`, before the sleep to the slot; one after the
/// frame, or in every slot; `spin` as a `warm` whose row is left out;
/// `heavy_wall` or `heavy_cpu` with the load in it; `WorkFactor::One`; a
/// load of the renderer's own work.
#[test]
#[ignore = "a7"]
fn warm_loads_the_gpu_and_spin_the_thread() {
    if !gpu("warm_loads_the_gpu_and_spin_the_thread") {
        return;
    }
    let desc = typed();
    let ms10 = 10_000.0;
    for load in [Load::None, Load::Warm, Load::Spin] {
        let mut w = checked(paced(1, 8_333_333, load), HeavyScene::Typing(&desc));
        for f in 0..4 {
            let what = format!("{load:?} frame {f}");
            take_runs();
            w.setup().unwrap();
            assert_eq!(take_runs(), [], "{what}: setup");
            let before = w.metal().completed();
            let t0 = Instant::now();
            let out = w.frame().unwrap();
            let slot_us = t0.elapsed().as_secs_f64() * 1e6;
            let runs = take_runs();
            let committed = w.metal().completed().get() - before.get();
            assert_eq!(committed, 1, "{what}: command buffers");
            let run = w.load().cloned();
            if f % 2 == 0 {
                assert_eq!(names(&out), LIGHT_ROWS, "{what}");
                assert_eq!((run, runs), (None, vec![]), "{what}");
                continue;
            }
            let wall = row(&out, "heavy_wall");
            // A thread's CPU time over a span is at most the span, but for
            // the reads of the two clocks.
            assert!(row(&out, "heavy_cpu") <= wall + 100.0, "{what}");
            let render = out.gpu.expect("the render's GPU times").0;
            if let Some(run) = &run {
                // The load ends before the render is even encoded.
                assert!(run.end <= render, "{what}: a load after the frame");
            }
            let mut want = HEAVY_ROWS.to_vec();
            match (load, run) {
                (Load::None, run) => assert_eq!((run, runs), (None, vec![]), "{what}"),
                (Load::Spin, Some(run)) => {
                    assert_eq!((run.gpu, runs), (vec![], vec![]), "{what}");
                    assert!(run.wall_us >= ms10, "{what}: {}", run.wall_us);
                    assert!(run.wall_us + wall <= slot_us, "{what}");
                }
                (Load::Warm, Some(run)) => {
                    want.push("warm_wall");
                    assert!(!runs.is_empty(), "{what}");
                    assert_eq!(runs, vec![WorkFactor::Four; run.gpu.len()], "{what}");
                    assert!(run.gpu.iter().all(|g| g.end > g.start), "{what}");
                    assert!(run.gpu.windows(2).all(|g| g[0].end <= g[1].start));
                    assert!(run.gpu[run.gpu.len() - 1].end <= render, "{what}");
                    let warm = row(&out, "warm_wall");
                    assert_eq!(warm, run.wall_us, "{what}");
                    assert!(warm >= ms10, "{what}: {warm}");
                    assert!(warm + wall <= slot_us, "{what}");
                }
                (load, None) => panic!("{what}: no {load:?} load"),
            }
            assert_eq!(names(&out), want, "{what}");
        }
    }
}

// ------------------------------------------------------------ a host block

/// A paced block run by the host at 1 ms, N = 1, two cycles, one slot in 5 a
/// probe slot: four timed frames after 30 of warm-up, light and heavy in
/// turn whatever slots the probes took or a late frame skipped; its items;
/// and in a comparison every row of it reported as `paced`, where the same
/// rows of `b2b`, which has no `period_ns`, are not.
///
/// Speed: a frame over 1 ms skips slots, and frames, not slots, are counted;
/// by the grid's rule a block of at least 5 slots runs a probe.
///
/// Catches: a cycle that a probe slot shifts, or that starts at the first
/// timed frame's sample; the parameters' period, warm-up or frame count for
/// the block's own; rows of a light frame on a heavy one's sample; an item
/// or a row lost on the way.
#[test]
#[ignore = "a7"]
fn a_host_block_of_two_cycles() {
    if !gpu("a_host_block_of_two_cycles") {
        return;
    }
    let u = drawing();
    let block = paced(1, 1_000_000, Load::None);
    let name = block.name("test-320x200");
    let scene = HeavyScene::Bench(&u, BenchKind::Move);
    let params = Params {
        probe_every: 5,
        ..Params::default()
    };
    let mut h = Host::for_tests(params).unwrap();
    let ready = heavy_checked(block, &name, scene, TILE).unwrap();
    run_heavy(&mut h, name.clone(), ready, 2).unwrap();
    assert_eq!(h.blocks.len(), 1);
    let b = &h.blocks[0];
    assert_eq!(b.name, name);

    assert_eq!(b.frames.len(), 4);
    for (i, f) in b.frames.iter().enumerate() {
        assert_eq!(f.sample, i as u32);
        let got: Vec<&str> = f.rows.iter().map(|(k, _)| k.as_str()).collect();
        let want: &[&str] = if i % 2 == 1 { &HEAVY_ROWS } else { &LIGHT_ROWS };
        assert_eq!(got, want, "sample {i}");
        assert!(f.gpu.is_some(), "sample {i}");
    }
    let cadence = b.probes.iter().filter(|p| p.when == ProbeWhen::Cadence);
    assert!(cadence.count() >= 1, "no probe slot taken");

    let item = |k: &str| {
        let v: Vec<&str> = b
            .items
            .iter()
            .filter(|(n, _)| n == k)
            .map(|(_, v)| v.as_str())
            .collect();
        assert_eq!(v.len(), 1, "{k}: {:?}", b.items);
        v[0].to_string()
    };
    assert_eq!(item("period_ns"), "1000000");
    assert_eq!(item("warmup_frames"), "30");
    assert_eq!(item("frames"), "4");
    assert!(item("pixels").contains("equal to cpu"));
    item("missed_frames");

    // The run, with its samples again under a back-to-back block's name.
    let b2b = HeavyBlock::B2b.name("test-320x200");
    let run = RunRecord {
        run: 1,
        build: "x".into(),
        flags: String::new(),
        items: block_items(b).into_iter().collect(),
    };
    let mut samples = frame_records(1, &name, &b.frames, None);
    samples.extend(frame_records(1, &b2b, &b.frames, None));
    let data = || BuildData {
        runs: std::slice::from_ref(&run),
        samples: &samples,
    };
    let rule = EstablishedRule::default();
    let rows = compare_rows(data(), data(), &SlowThresholds::default(), &rule);
    let of = |block: &str, paced: bool| -> BTreeSet<&str> {
        rows.iter()
            .filter(|r| r.block == block && (r.verdict == Verdict::Paced) == paced)
            .map(|r| r.row.as_str())
            .collect()
    };
    let all: BTreeSet<&str> = LIGHT_ROWS.into_iter().chain(HEAVY_ROWS).collect();
    assert_eq!(of(&name, true), all);
    assert_eq!(of(&b2b, false), all);
}
