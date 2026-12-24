// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/027 step s2, what only the workloads' own code can reach: the
//! block's frames, its check and items, and the group's one setting. The
//! rest is in `tests/shared_levels_units.rs`, `tests/shared_levels.rs` and
//! `tests/gpu_shared_levels.rs`.
//!
//! The scene is [`SCENE`] on 300 × 200: 7 fills, 4 of them without a
//! curve. Home's scale is 200/110 = 1.818, level 4; B is 4 times it, level
//! 16. B's guard rectangle covers the scene's x from 38.75 to 121.25 and y
//! from 27.5 to 82.5: the ring, one of the 4, is out of it.
//!
//! The cases named `gpu_` draw on `metal`: only with
//! `SPINEXT_REQUIRE_METAL=1`, otherwise a skip line and a pass.

use std::sync::{Mutex, PoisonError};

use objc2::Message;
use spinext_core::{PathCommand, SurfaceSize, Target, TileSize};
use spinext_metal::renderer::testing::Hooks;
use spinext_testkit::hash::fnv1a64;

use super::blocks::{
    SharedFrames, shared_check, shared_levels_blocks, shared_rehearsal, shared_stage,
};
use super::{SHARED_LEVELS_CAP, SharedKind, shared_levels_block, shared_views};
use crate::demo::frame::{DemoRenderer, DemoScene, Preparation, SecondBuilt, Stage, load_scene};
use crate::demo::scenes::Home;
use crate::demo::view::{RendererKind, View};
use crate::workloads::Params;
use crate::workloads::bench::{BenchKind, SecondKind};
use crate::workloads::bench_blocks::BenchUnit;
use crate::workloads::bench_second::second_check;
use crate::workloads::host::{FrameOut, Frames, Host, Pace};

/// `-` for a path without a curve, `~` for one with: a background (-), a
/// cubic (~) and its stroke (~), an ellipse (~), a star (-), a ring (-)
/// that B's guard rectangle leaves out, a hexagon (-).
const SCENE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 110">
  <path d="M 0 0 H 160 V 110 H 0 Z" fill="#e8e4d0"/>
  <path d="M 64 14 C 108 0 118 52 72 58 Z" fill="#1848b8" stroke="#0c0c0c" stroke-width="3" stroke-linejoin="round"/>
  <ellipse cx="60" cy="74" rx="24" ry="15" fill="#18a038" fill-opacity="0.7"/>
  <path d="M 112 52 L 119 70 L 138 70 L 123 82 L 129 101 L 112 90 L 95 101 L 101 82 L 86 70 L 105 70 Z" fill="#5a0090"/>
  <path d="M 124 12 h 26 v 40 h -26 Z M 130 20 h 14 v 24 h -14 Z" fill="#d89800" fill-rule="evenodd"/>
  <path d="M 50 40 L 55 39 L 58 41 L 57 46 L 53 48 L 49 45 Z" fill="#c01060"/>
</svg>"##;

const DIMS: (u32, u32) = (300, 200);
const SIZE: SurfaceSize = SurfaceSize::new(300, 200);
const TILE: TileSize = TileSize::T16;

/// Step s3's cap.
const CAP: u64 = 16_000_000;

/// The settings the cases take: off, s3's, and one every frame is over.
const CAPS: [Option<u64>; 3] = [None, Some(CAP), Some(0)];

/// The kinds with a set-up.
const CROSSINGS: [SharedKind; 3] = [SharedKind::InCold, SharedKind::OutCold, SharedKind::OutSeen];

/// Held while a case uses the GPU, so that cases run one at a time.
static GPU: Mutex<()> = Mutex::new(());

fn gate(case: &str) -> bool {
    if std::env::var("SPINEXT_REQUIRE_METAL").map_or(true, |v| v != "1") {
        eprintln!("SKIPPED: {case}: set SPINEXT_REQUIRE_METAL=1 to run it");
        return false;
    }
    true
}

/// [`SCENE`] as a loaded unit.
fn unit() -> BenchUnit {
    let demo = load_scene("snippet", SCENE, Home::SceneSize, 1).unwrap();
    let curved = |c: &PathCommand| matches!(c, PathCommand::QuadTo(..) | PathCommand::CubicTo(..));
    let fills = demo.desc.fills.values();
    let free = fills
        .filter(|f| !f.path.commands.iter().any(curved))
        .count();
    assert_eq!((demo.desc.fills.len(), free), (7, 4));
    let home = View::home(demo.home, DIMS).unwrap();
    BenchUnit {
        name: "snippet",
        dims: DIMS,
        size: SIZE,
        demo,
        home,
        source: "of the test",
        reference: RendererKind::Simd,
        reference_note: "of the test",
    }
}

fn views(u: &BenchUnit, kind: SharedKind) -> [View; 2] {
    shared_views(kind, u.home, DIMS).unwrap()
}

fn value<'a>(items: &'a [(String, String)], name: &str) -> &'a str {
    let mut found = items.iter().filter(|(k, _)| k == name);
    let v = found.next().unwrap_or_else(|| panic!("no item {name}"));
    assert!(found.next().is_none(), "two items {name}");
    &v.1
}

fn names(items: &[(String, String)]) -> Vec<&str> {
    items.iter().map(|(k, _)| k.as_str()).collect()
}

/// `frame` is the timed view's build and render and no more. On a `cpu`
/// stage it builds, then finds no `metal` renderer and refuses, so the
/// stage shows the build's counts. After `setup` the stage is where the
/// rehearsal's set-up left it; the frame's counts are the rehearsal's timed
/// frame; a second `frame` with no `setup` between finds every raster and
/// every flat held, and does nothing.
///
/// Mutations caught: a clear or a set-up frame inside `frame` (the second
/// `frame` would upload); a set-up that leaves out a view, the clear, or
/// its frames' order; the timed view drawn by the set-up; the wrong timed
/// view.
#[test]
fn the_timed_frame_is_the_timed_view_alone() {
    let u = unit();
    for kind in CROSSINGS {
        let views = views(&u, kind);
        for cap in CAPS {
            let what = format!("{}, cap {cap:?}", kind.name());
            let mut fresh = shared_stage(RendererKind::Cpu, cap).unwrap();
            let want = shared_rehearsal(&mut fresh, &u.demo, kind, &views, SIZE, TILE).unwrap();
            let [.., before, timed] = want[..] else {
                panic!("{what}: a set-up frame and a timed one");
            };
            let mut frames = SharedFrames {
                stage: shared_stage(RendererKind::Cpu, cap).unwrap(),
                scene: &u.demo,
                kind,
                views,
                size: SIZE,
                tile: TILE,
            };
            for i in 0..2 {
                let what = format!("{what}, round {i}");
                frames.setup().unwrap();
                let state = |s: &Stage| (s.second(), s.flats_shared());
                assert_eq!(
                    state(&frames.stage),
                    (Some(before.second), before.shared),
                    "{what}: after the set-up"
                );
                assert!(frames.frame().is_err(), "{what}: a cpu stage timed");
                assert_eq!(
                    state(&frames.stage),
                    (Some(timed.second), timed.shared),
                    "{what}: the timed frame"
                );
                assert!(frames.frame().is_err(), "{what}: a cpu stage timed");
                let again = SecondBuilt {
                    placed: 0,
                    placed_segments: 0,
                    refused: 0,
                    uploaded: 0,
                    flats_released: 0,
                    ..timed.second
                };
                assert_eq!(
                    state(&frames.stage),
                    (Some(again), timed.shared),
                    "{what}: the timed frame again, with no set-up"
                );
            }
        }
    }
}

/// [`SharedFrames`] wrapped to record the harness's calls: `s` for a
/// `setup`, `f` for a `frame`, and each frame's counts.
struct Recorder<'a> {
    inner: SharedFrames<'a>,
    calls: String,
    counts: Vec<(Option<SecondBuilt>, usize)>,
}

impl Frames for Recorder<'_> {
    fn setup(&mut self) -> Result<(), String> {
        self.calls.push('s');
        self.inner.setup()
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        self.calls.push('f');
        let out = self.inner.frame();
        let stage = &self.inner.stage;
        self.counts.push((stage.second(), stage.flats_shared()));
        out
    }
}

/// A block's frames under the host's b2b loop on `metal`: every warm-up
/// and timed frame directly after a `setup`, the counts of each the
/// rehearsal's timed frame on `cpu`.
///
/// Mutations caught: on `metal` too, those of the case above; state that
/// grows from one timed frame to the next.
#[test]
fn gpu_the_set_up_runs_before_every_frame() {
    if !gate("gpu_the_set_up_runs_before_every_frame") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let u = unit();
    let params = Params {
        b2b_samples: 3,
        ..Params::default()
    };
    let mut h = Host::for_tests(params).unwrap();
    for kind in CROSSINGS {
        let what = kind.name();
        let cap = Some(CAP);
        let views = views(&u, kind);
        let mut cpu = shared_stage(RendererKind::Cpu, cap).unwrap();
        let want = shared_rehearsal(&mut cpu, &u.demo, kind, &views, SIZE, TILE).unwrap();
        let want = want.last().unwrap();
        let mut stage = shared_stage(RendererKind::Metal, cap).unwrap();
        let DemoRenderer::Metal(r) = stage.renderer() else {
            panic!("a metal stage");
        };
        let device = r.device().retain();
        let mut rec = Recorder {
            inner: SharedFrames {
                stage,
                scene: &u.demo,
                kind,
                views,
                size: SIZE,
                tile: TILE,
            },
            calls: String::new(),
            counts: Vec::new(),
        };
        let name = what.to_string();
        h.block(name, Pace::B2b, 3, &device, &mut rec, Vec::new())
            .unwrap();
        let block = h.blocks.last().unwrap();
        assert_eq!(block.frames.len(), 3, "{what}: timed frames");
        let warmup: usize = value(&block.items, "warmup_frames").parse().unwrap();
        let n = warmup + 3;
        assert_eq!(rec.calls, "sf".repeat(n), "{what}: calls");
        assert_eq!(
            rec.counts,
            vec![(Some(want.second), want.shared); n],
            "{what}: every frame's counts"
        );
    }
}

/// The items of the `bench-second` block of the same views.
fn bench_seconds(u: &BenchUnit, kind: SharedKind) -> Vec<(String, String)> {
    let second = match kind {
        SharedKind::InCold => SecondKind::CrossingIn,
        // `bench-second` has no block with `out-seen`'s set-up. Its check
        // frames, and with the setting off its timed frame, are
        // `crossing-back-out`'s without that kind's kept level, so
        // `crossing-out`'s.
        SharedKind::OutCold | SharedKind::OutSeen => SecondKind::CrossingOut,
        SharedKind::Zoom => SecondKind::Bench(BenchKind::Zoom),
    };
    second_check("bench-second", u, second, &views(u, kind), TILE)
        .unwrap()
        .2
}

/// With the setting off, each block's items are the `bench-second`
/// block's of the same views, name by name and value by value (but for
/// `pixels` and `note`, which say what this block does), then the new
/// ones, in the module's order, the counts among them 0.
///
/// Mutations caught: an item left out, renamed, moved or taken from
/// another frame; levels kept 2; the rehearsal not run, or run before the
/// check's frames; `_T` items on `zoom`; a set-up's render times left.
#[test]
fn gpu_items_are_bench_seconds_then_the_new_ones() {
    if !gate("gpu_items_are_bench_seconds_then_the_new_ones") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let u = unit();
    for kind in SharedKind::ALL {
        let what = kind.name();
        let views = views(&u, kind);
        let (mut stage, _, items) = shared_check(what, &u, kind, &views, TILE, None).unwrap();
        let theirs = bench_seconds(&u, kind);
        let (old, new) = items.split_at(theirs.len());
        for (a, b) in old.iter().zip(&theirs) {
            assert_eq!(a.0, b.0, "{what}: an item's name or place");
            if !["pixels", "note"].contains(&a.0.as_str()) {
                assert_eq!(a.1, b.1, "{what}: {}", a.0);
            }
        }
        assert!(
            value(old, "pixels").starts_with("equal to simd"),
            "{what}: pixels: {}",
            value(old, "pixels")
        );
        assert!(value(old, "note").contains(what), "{what}: note");
        let frames: &[&str] = match kind {
            SharedKind::Zoom => &["A", "B", "A2"],
            _ => &["A", "B", "A2", "T"],
        };
        let mut want: Vec<String> = Vec::new();
        for count in ["flats_shared", "flats_cap_retired"] {
            want.extend(frames.iter().map(|f| format!("{count}_{f}")));
        }
        for n in &want {
            assert_eq!(value(new, n), "0", "{what}: {n}");
        }
        want.extend(["A", "B", "A2"].map(|f| format!("frame_fnv_{f}")));
        assert_eq!(names(new), want, "{what}: the new items");
        // What the timed frames are drawn on: no render's time is left
        // for the first of them to report.
        let DemoRenderer::Metal(r) = stage.renderer() else {
            panic!("{what}: a metal stage");
        };
        assert!(r.take_render_times().is_empty(), "{what}: render times");
    }
}

/// Each block's check frames have the same bytes, by their hashes, with
/// the setting off, at s3's cap and at a cap every frame is over: those of
/// a `simd` stage made here, without the setting, drawing the views. The
/// items that are not the flats' are the same too, and the flats' are as
/// counted by hand: 7 paths in view of A, 6 of B, 4 and 3 without curves;
/// `zoom`'s views see all 7 at one level.
///
/// Mutations caught: bytes that depend on the setting; a hash of another
/// frame, or of one stage's twice; the check's or the rehearsal's stage
/// made without the setting; a retired flat of the level left counted as
/// the cap's, or the other way round.
#[test]
fn gpu_check_frames_equal_with_and_without() {
    if !gate("gpu_check_frames_equal_with_and_without") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let u = unit();
    for kind in SharedKind::ALL {
        let views = views(&u, kind);
        let mut simd = Stage::with_preparation(RendererKind::Simd, Preparation::Second).unwrap();
        let mut target = Target::new(SIZE);
        let fnv = [views[0], views[1], views[0]].map(|v| {
            let background = u.demo.background;
            simd.draw_into(&u.demo, &v, background, TILE, &mut target)
                .unwrap();
            format!("{:016x}", fnv1a64(target.as_bytes()))
        });
        assert_ne!(fnv[0], fnv[1], "{}: A and B draw alike", kind.name());
        let run = |cap| {
            shared_check(kind.name(), &u, kind, &views, TILE, cap)
                .unwrap()
                .2
        };
        let off = run(None);
        for cap in CAPS {
            let what = format!("{}, cap {cap:?}", kind.name());
            let items = run(cap);
            assert_eq!(names(&items), names(&off), "{what}: the items");
            for (n, v) in &items {
                let flats = ["paths_uploaded", "flats_", "flat_bytes"];
                if !flats.iter().any(|f| n.starts_with(f)) {
                    assert_eq!(v, value(&off, n), "{what}: {n}");
                }
            }
            for (f, want) in ["A", "B", "A2"].iter().zip(&fnv) {
                let n = format!("frame_fnv_{f}");
                assert_eq!(value(&items, &n), want, "{what}: {n}");
            }
            // paths_uploaded, flats_released, flats_held, flats_shared and
            // flats_cap_retired after A, B, A and the timed frame.
            let want: Vec<[u32; 5]> = match (kind, cap) {
                (SharedKind::Zoom, None) => vec![[7, 0, 7, 0, 0], [0, 0, 7, 0, 0], [0, 0, 7, 0, 0]],
                (SharedKind::Zoom, _) => vec![[7, 0, 7, 4, 0], [0, 0, 7, 4, 0], [0, 0, 7, 4, 0]],
                (_, None) => {
                    let (a, b) = ([7, 6, 7, 0, 0], [6, 7, 6, 0, 0]);
                    let timed = if kind == SharedKind::InCold { b } else { a };
                    vec![[7, 0, 7, 0, 0], b, a, timed]
                }
                (_, Some(0)) => {
                    let (a, b) = ([4, 3, 7, 4, 0], [3, 4, 6, 3, 1]);
                    let timed = if kind == SharedKind::InCold { b } else { a };
                    vec![[7, 0, 7, 4, 0], b, a, timed]
                }
                (_, Some(_)) => {
                    let seen = [3, 3, 7, 4, 0];
                    let timed = match kind {
                        SharedKind::OutCold => [4, 3, 7, 4, 0],
                        _ => seen,
                    };
                    vec![[7, 0, 7, 4, 0], seen, seen, timed]
                }
            };
            for (f, want) in ["A", "B", "A2", "T"].iter().zip(want) {
                let got = [
                    "paths_uploaded",
                    "flats_released",
                    "flats_held",
                    "flats_shared",
                    "flats_cap_retired",
                ]
                .map(|n| value(&items, &format!("{n}_{f}")).parse::<u32>().unwrap());
                assert_eq!(got, want, "{what}: frame {f}");
            }
        }
    }
}

/// The group's one setting reaches every block: with the setting given to
/// [`shared_levels_blocks`] alone changed, `flats_shared` goes from 0 to
/// the 4 paths without curves in every block and at every frame. The
/// blocks are the group's, in order, each of the samples asked for.
///
/// Mutations caught: a block whose `metal` stage, the one it times on, has
/// a setting of its own; a block left out or run twice; kinds out of
/// order; `bench-second`'s name on a block. Not caught: the `simd`
/// reference at another setting, which shows in no byte and no item.
#[test]
fn gpu_every_block_takes_the_one_setting() {
    if !gate("gpu_every_block_takes_the_one_setting") {
        return;
    }
    let _one = GPU.lock().unwrap_or_else(PoisonError::into_inner);
    let u = unit();
    let params = Params {
        b2b_samples: 2,
        ..Params::default()
    };
    for (cap, all, seen_by_b) in [(None, "0", "0"), (Some(CAP), "4", "4"), (Some(0), "4", "3")] {
        let mut h = Host::for_tests(params).unwrap();
        shared_levels_blocks(&mut h, &u, cap).unwrap();
        let names: Vec<&str> = h.blocks.iter().map(|b| b.name.as_str()).collect();
        let want = SharedKind::ALL.map(|k| shared_levels_block("snippet", DIMS, k));
        assert_eq!(names, want, "cap {cap:?}: the blocks");
        for (b, kind) in h.blocks.iter().zip(SharedKind::ALL) {
            let what = format!("cap {cap:?}, {}", b.name);
            assert_eq!(b.frames.len(), 2, "{what}: samples");
            let zoom = kind == SharedKind::Zoom;
            let b_frame = if zoom { all } else { seen_by_b };
            let timed = match kind {
                SharedKind::InCold => Some(seen_by_b),
                SharedKind::OutCold | SharedKind::OutSeen => Some(all),
                SharedKind::Zoom => None,
            };
            let frames = [("A", Some(all)), ("B", Some(b_frame)), ("A2", Some(all))];
            for (f, want) in frames.into_iter().chain([("T", timed)]) {
                let n = format!("flats_shared_{f}");
                match want {
                    Some(want) => assert_eq!(value(&b.items, &n), want, "{what}: {n}"),
                    None => assert!(!b.items.iter().any(|(k, _)| *k == n), "{what}: {n}"),
                }
            }
        }
    }
}

/// [`shared_stage`] is what the group's stages are: the second
/// preparation, levels kept 1, the cap given, nothing held.
///
/// Mutations caught: levels kept 2, the cap dropped or another; the first
/// preparation.
#[test]
fn a_stage_of_the_group() {
    for kind in [RendererKind::Cpu, RendererKind::Simd] {
        for cap in [None, Some(CAP), Some(0), SHARED_LEVELS_CAP] {
            let stage = shared_stage(kind, cap).unwrap();
            assert_eq!(stage.kind(), kind);
            assert!(stage.preparation() == Preparation::Second, "{kind:?}");
            assert_eq!(stage.levels_kept(), 1, "{kind:?}");
            assert_eq!(stage.shared_levels(), cap, "{kind:?}");
            assert_eq!((stage.level(), stage.flats_shared()), (None, 0));
        }
    }
}

/// The figures by hand of the module, which the cases above count from:
/// 7 fills in view of A at level 4, 6 of B at level 16.
#[test]
fn figures_of_the_scene() {
    let u = unit();
    let scene: &DemoScene = &u.demo;
    assert_eq!(scene.desc.frame.instances.len(), 7);
    let views = crate::workloads::bench::crossing_views(u.home, DIMS).unwrap();
    for (view, level, in_view) in [(views[0], 4.0, 7), (views[1], 16.0, 6)] {
        let mut stage = Stage::with_preparation(RendererKind::Cpu, Preparation::Second).unwrap();
        let mut target = Target::new(SIZE);
        let built = stage
            .draw_into(scene, &view, scene.background, TILE, &mut target)
            .unwrap();
        assert_eq!(built.frame.instances.len(), in_view);
        assert_eq!(stage.level(), Some(level));
    }
}
