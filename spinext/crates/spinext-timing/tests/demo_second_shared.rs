// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/027 step s1, the demo's use of shared flats, on `cpu` and
//! `simd` (no GPU, macOS only): with `Stage::set_shared_levels` on, a
//! fill whose path has no curve is flattened once at the shared level and
//! held for every level. `gpu_demo_second_shared.rs` is the `metal` twin.
//!
//! **The mark** (which fills are curve-free, found at load):
//! `a_path_is_curve_free_without_quad_or_cubic`,
//! `the_loaders_mark_every_fill`, `bench_scenes_are_marked`.
//!
//! **The refusal** (section 1, "G2 under S"), which no demo frame takes,
//! on the helper alone: `place_shared_by_hand`,
//! `place_shared_is_placing_at_the_level`.
//!
//! **Nothing drawn changes** ([`shared_common::run_pair`]: bytes, every
//! raster's value, the frame, `Built`, `SecondBuilt` less its flat
//! counts): `frames_equal_with_and_without`,
//! `frames_equal_across_changes_of_the_setting`,
//! `multiapp_frames_equal_with_and_without`,
//! `refused_and_degenerate_fills_draw_alike`,
//! `tiger_frames_equal_with_and_without`,
//! `paris_frames_equal_on_simd`, `paris_frames_equal_on_cpu`,
//! `first_preparation_is_unchanged`.
//!
//! **What is held**: `counts_by_hand`, `counts_follow_the_model`.
//!
//! **The setting**: `off_by_default`, `the_setting_outlives_the_renderer`.
//!
//! Each test's comment names the mutations it is meant to catch.

#![cfg(target_os = "macos")]

mod shared_common;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use shared_common::{
    BENCH, MULTI, NO_CAP, SIZE, Seen, Step, at, bench, changes, crossings, draw, glyphs, moved,
    panned, renderer_flats, run_pair, second, sequence, snippet, windows, without_curves,
};
use spinext_core::flat::{CheckedFlat, CheckedPlaced, place_figures, validate_flat};
use spinext_core::{
    Color, Error, Fill, FillRule, Path, PathCommand, Point, Refusal, SurfaceSize, Target, TileSize,
    Transform, flatten,
};
use spinext_retain::SHARED_LEVEL;
use spinext_testkit::scene::{FillId, FrameDesc, SceneDesc};
use spinext_timing::demo::clip::{OVERSIZED_PX, transformed_box};
use spinext_timing::demo::frame::{
    DemoScene, Preparation, Stage, curve_free_fills, multiapp_scene, place_shared,
};
use spinext_timing::demo::scenes::{MultiAppKind, PARIS, TIGER};
use spinext_timing::demo::view::{Guard, RendererKind, View, place};

// ---------------------------------------------------------------------
// The mark.

/// A scene of one fill per path, ids 0, 1, ..., and no instance.
fn desc_of(paths: &[Path]) -> SceneDesc {
    let fills = paths.iter().enumerate().map(|(i, path)| {
        let fill = Fill {
            path: path.clone(),
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        };
        (FillId(i as u32), Arc::new(fill))
    });
    SceneDesc {
        fills: fills.collect(),
        frame: FrameDesc::new(SIZE, Color::WHITE),
    }
}

/// `curve_free_fills` by hand: a path counts exactly when it has no
/// `QuadTo` and no `CubicTo`, whatever else it lacks (no command, moves
/// only, closed without a line), and wherever the curve is; a curve whose
/// points are on one line, or are one point, is still a curve.
///
/// Mutations caught: only `CubicTo`, or only `QuadTo`, looked for; only
/// the first or the last drawing command looked at; "has a `LineTo`" in
/// place of "has no curve"; empty paths left out; flat curves counted as
/// lines.
#[test]
#[ignore = "sl1"]
fn a_path_is_curve_free_without_quad_or_cubic() {
    use PathCommand::{Close, CubicTo, LineTo, MoveTo, QuadTo};
    let p = Point::new;
    let (o, a, b, c) = (p(0.0, 0.0), p(4.0, 0.0), p(8.0, 0.0), p(3.0, 9.0));
    let cases: Vec<(&str, Vec<PathCommand>, bool)> = vec![
        ("no command", vec![], true),
        ("one move", vec![MoveTo(a)], true),
        ("moves only", vec![MoveTo(o), MoveTo(a), MoveTo(c)], true),
        ("closed without a line", vec![MoveTo(a), Close], true),
        ("a line", vec![MoveTo(o), LineTo(c)], true),
        (
            "a triangle",
            vec![MoveTo(o), LineTo(a), LineTo(c), Close],
            true,
        ),
        ("a line to its start", vec![MoveTo(o), LineTo(o)], true),
        ("a quadratic", vec![MoveTo(o), QuadTo(c, b)], false),
        ("a cubic", vec![MoveTo(o), CubicTo(c, a, b)], false),
        (
            "lines, then a quadratic",
            vec![MoveTo(o), LineTo(a), LineTo(c), QuadTo(b, o), Close],
            false,
        ),
        (
            "a cubic, then lines",
            vec![MoveTo(o), CubicTo(c, a, b), LineTo(c), LineTo(a), Close],
            false,
        ),
        (
            "a curve between lines",
            vec![MoveTo(o), LineTo(a), QuadTo(c, b), LineTo(c), Close],
            false,
        ),
        (
            "a curve in the second subpath",
            vec![
                MoveTo(o),
                LineTo(a),
                LineTo(c),
                Close,
                MoveTo(b),
                CubicTo(a, c, o),
                Close,
            ],
            false,
        ),
        (
            "a quadratic on one line",
            vec![MoveTo(o), QuadTo(a, b)],
            false,
        ),
        (
            "a cubic of one point",
            vec![MoveTo(a), CubicTo(a, a, a)],
            false,
        ),
    ];
    let paths: Vec<Path> = cases
        .iter()
        .map(|(_, commands, _)| Path {
            commands: commands.clone(),
        })
        .collect();
    let got = curve_free_fills(&desc_of(&paths));
    for (i, (what, _, want)) in cases.iter().enumerate() {
        assert_eq!(got.contains(&FillId(i as u32)), *want, "{what}");
    }
    assert!(got.iter().all(|id| (id.0 as usize) < cases.len()));
}

/// The scene's mark is found by both loaders, for every fill, those of
/// the group clips too: the snippet's 7 of 12 (`shared_common`'s list, in
/// paint order), and the multi-app scenes' against the definition, with
/// some fills of each kind.
///
/// Mutations caught: a loader that leaves the set empty; group clips'
/// fills, which no instance names, left out.
#[test]
#[ignore = "sl1"]
fn the_loaders_mark_every_fill() {
    let scene = snippet();
    assert_eq!(scene.curve_free, without_curves(&scene));
    assert_eq!((scene.desc.fills.len(), scene.curve_free.len()), (12, 7));
    let clips: Vec<bool> = (scene.desc.frame.groups.iter())
        .filter_map(|g| g.clip)
        .map(|c| scene.curve_free.contains(&FillId(c.raster.0)))
        .collect();
    assert_eq!(clips, [true, false], "the triangle's and the circle's");

    for kind in [
        MultiAppKind::Glyph,
        MultiAppKind::Line,
        MultiAppKind::Paragraph,
    ] {
        let scene = multiapp_scene("multi", kind, MULTI).unwrap();
        let want = without_curves(&scene);
        assert!(!want.is_empty(), "{kind:?}: no curve-free fill");
        assert!(want.len() < scene.desc.fills.len(), "{kind:?}: no curve");
        assert_eq!(scene.curve_free, want, "{kind:?}");
    }
}

/// Tiger's and Paris's marks against the definition, where their files
/// are present; Paris's 35,876 of 50,620 are the figures of design/027's
/// "Context", counted there by a script of its own; Tiger, its strokes
/// outlined, has none.
///
/// Mutations caught: as above, on scenes with every kind of path.
#[test]
#[ignore = "sl1"]
fn bench_scenes_are_marked() {
    for scene in [&TIGER, &PARIS] {
        let Some((loaded, _)) = bench(scene, BENCH, "bench_scenes_are_marked") else {
            continue;
        };
        assert_eq!(loaded.curve_free, without_curves(&loaded), "{}", scene.name);
        let counts = (loaded.desc.fills.len(), loaded.curve_free.len());
        println!("{}: {counts:?} fills, curve-free fills", scene.name);
        let want = [(50_620, 35_876), (182, 0)][usize::from(scene == &TIGER)];
        assert_eq!(counts, want, "{}", scene.name);
    }
}

// ---------------------------------------------------------------------
// The refusal.

/// A closed path through `points`; empty without one.
fn polygon(points: &[(f64, f64)]) -> Path {
    let mut path = Path::new();
    for (i, &(x, y)) in points.iter().enumerate() {
        if i == 0 {
            path.move_to(x, y);
        } else {
            path.line_to(x, y);
        }
    }
    path
}

fn checked(path: &Path, level: f64) -> CheckedFlat {
    CheckedFlat::new(flatten(path, FillRule::NonZero, level).unwrap()).unwrap()
}

/// `place_shared` at one level by hand. ‖M‖_F of `diag(v, 0)` is v, of
/// (l/2)·[[1, 1], [1, −1]] exactly l: a norm equal to the level is placed
/// and the next one above it is refused as G2 refuses it; an empty path
/// is placed at any finite M, as G1 alone reads it, but a path of one
/// `MoveTo` is not empty; what `place_figures` itself refuses under S
/// keeps its name, and a matrix that is not finite is G1's error, not a
/// refusal.
///
/// Mutations caught: `>=` for `>`; the empty path refused; `segments ==
/// 0` for `empty`; the refusal before `place_figures` (names change); no
/// refusal; the largest entry, or ‖M‖_F squared, in place of ‖M‖_F; the
/// figures' level in place of the frame's.
#[test]
#[ignore = "sl1"]
fn place_shared_by_hand() {
    let diag = |v: f64| Transform::new(v, 0.0, 0.0, 0.0);
    let all = |v: f64| Transform::new(v, v, v, -v);
    let line = checked(
        &polygon(&[(0.0, 0.0), (3.0, 1.0), (1.0, 4.0)]),
        SHARED_LEVEL,
    );
    let one = checked(&polygon(&[(3.0, -7.0)]), SHARED_LEVEL);
    let empty = checked(&Path::new(), SHARED_LEVEL);
    assert!(empty.figures().empty && !one.figures().empty);
    assert_eq!((one.figures().segments, empty.figures().segments), (0, 0));
    let t = [0.0, 0.25];
    let level = Err(Error::Refused(Refusal::Level));
    for l in [0.5, 2.0, 16.0] {
        for (what, flat, m, refused) in [
            ("at the level", &line, diag(l), false),
            ("next above", &line, diag(l.next_up()), true),
            ("four entries at the level", &line, all(l / 2.0), false),
            ("four entries over it", &line, all(l * 0.75), true),
            ("one move at the level", &one, diag(l), false),
            ("one move over it", &one, diag(l.next_up()), true),
            ("empty, over it", &empty, diag(9.0 * l), false),
        ] {
            let got = place_shared(flat.figures(), m, t, l);
            if refused {
                assert_eq!(got, level, "level {l}: {what}");
            } else {
                let want = place_figures(flat.figures(), m, t);
                assert!(want.is_ok(), "level {l}: {what}");
                assert_eq!(got, want, "level {l}: {what}");
            }
        }
    }
    let figures = line.figures();
    assert_eq!(
        place_shared(figures, diag(1e6), t, 2.0),
        Err(Error::Refused(Refusal::Range)),
        "over the level and out of range"
    );
    for flat in [&line, &empty] {
        assert_eq!(
            place_shared(flat.figures(), diag(f64::NAN), t, 2.0),
            Err(Error::NonFiniteTransform)
        );
    }
}

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in [−1, 1).
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 52) as f64 - 1.0
    }
}

/// 4,000 seeded polygons of 0 to 6 points under seeded matrices whose
/// norms fall on both sides of the level: `place_shared` of the flat at S
/// succeeds exactly when `place_figures` of the flat at the frame's level
/// does, with the same placement, whose witness ([`CheckedPlaced::new`])
/// is the same too; a refusal is G2's unless `place_figures` refuses at S
/// already. Every outcome occurs.
///
/// Mutations caught: as `place_shared_by_hand`, and a norm that sums the
/// entries in another order than G2 (the last bit, at the boundary).
#[test]
#[ignore = "sl1"]
fn place_shared_is_placing_at_the_level() {
    let mut rng = Rng(27);
    let (mut placed, mut by_level, mut by_other) = (0, 0, 0);
    for case in 0..4000 {
        let level = 2f64.powi((rng.next() % 12) as i32 - 3);
        let extent = 2f64.powi((rng.next() % 14) as i32);
        let points: Vec<(f64, f64)> = (0..rng.next() % 7)
            .map(|_| (rng.unit() * extent, rng.unit() * extent))
            .collect();
        let path = polygon(&points);
        let mut m = [0.0; 4].map(|_| rng.unit());
        if rng.next().is_multiple_of(2) {
            // A norm within a few units in the last place of the level.
            let norm = m.iter().map(|v| v * v).sum::<f64>().sqrt();
            m = m.map(|v| v / norm * level);
        } else {
            m = m.map(|v| v * level);
        }
        let m = Transform::new(m[0], m[1], m[2], m[3]);
        let t = [rng.unit() * 0.5, rng.unit() * 0.5];
        let (at_s, at_l) = (checked(&path, SHARED_LEVEL), checked(&path, level));
        let got = place_shared(at_s.figures(), m, t, level);
        match place_figures(at_l.figures(), m, t) {
            Ok(p) => {
                placed += 1;
                assert_eq!(got, Ok(p), "case {case}");
                assert_eq!(
                    CheckedPlaced::new(at_s.figures(), p),
                    CheckedPlaced::new(at_l.figures(), p),
                    "case {case}: the witness"
                );
            }
            Err(_) => {
                let want = match place_figures(at_s.figures(), m, t) {
                    Ok(_) => {
                        by_level += 1;
                        Error::Refused(Refusal::Level)
                    }
                    Err(e) => {
                        by_other += 1;
                        e
                    }
                };
                assert_eq!(got, Err(want), "case {case}");
            }
        }
    }
    assert!(
        placed > 500 && by_level > 200 && by_other > 50,
        "placed {placed}, by the level {by_level}, by another check {by_other}"
    );
}

// ---------------------------------------------------------------------
// Nothing drawn changes.

const KINDS: [RendererKind; 2] = [RendererKind::Cpu, RendererKind::Simd];

/// [`run_pair`] on `cpu` and on `simd`, whose frames and counts with the
/// setting are then equal; returns `cpu`'s.
fn on_both(
    what: &str,
    scene: &DemoScene,
    size: SurfaceSize,
    start: (u8, Option<u64>),
    steps: &[Step],
    stride: usize,
) -> Vec<Seen> {
    let [cpu, simd] = KINDS.map(|kind| run_pair(what, kind, scene, size, start, steps, stride));
    assert_eq!(cpu, simd, "{what}: simd against cpu");
    cpu
}

/// The snippet's sequence at levels kept 1 and 2, with no cap, a cap of 0
/// (every crossing thins what is out of view) and one byte under all the
/// curve-free paths: equal to a stage without the setting at every frame;
/// and the setting did something: 7 shared flats after the first frame.
///
/// Mutations caught: a curved fill requested as shared (refused as not
/// flat enough or drawn too coarse, or a coarse flat held); a shared flat
/// placed by another fill's figures; the raster's key carrying S for the
/// frame's level (`stale` changes); a shared fill counted as refused; a
/// clipped fill requested as a flat.
#[test]
#[ignore = "sl1"]
fn frames_equal_with_and_without() {
    let scene = snippet();
    let all: u64 = sizes(&scene, &without_curves(&scene), SHARED_LEVEL)
        .iter()
        .sum();
    for kept in [1, 2] {
        for cap in [NO_CAP, all - 1, 0] {
            let seen = on_both("sequence", &scene, SIZE, (kept, Some(cap)), &sequence(), 1);
            assert_eq!(seen[0].2, 7, "shared after the first frame");
        }
    }
}

/// The setting going on, changing its cap and going off between frames,
/// before an unchanged view, a move, a fractional pan and a crossing, and
/// across a clear and a switch: equal at every frame to a stage that
/// never had it, and after each full pass the renderer holds what the
/// counts say.
///
/// Mutations caught: the setting not reaching the layer until the next
/// clear or switch; going off leaving shared flats on the renderer, or a
/// raster or placement of one; a clear that leaks the shared flats.
#[test]
#[ignore = "sl1"]
fn frames_equal_across_changes_of_the_setting() {
    let scene = snippet();
    for kept in [1, 2] {
        let seen = on_both("changes", &scene, SIZE, (kept, None), &changes(), 1);
        assert_eq!(seen[0].2, 0, "off at the start");
        assert_eq!(seen.last().unwrap().2, 7, "on at the end");
    }
}

/// The multi-app scene, whose instances clip to their windows, over pans
/// and zooms and a view it refuses: equal with and without the setting,
/// the error too.
///
/// Mutations caught: a frame that fails with the setting on leaving
/// pending shared uploads for the next one.
#[test]
#[ignore = "sl1"]
fn multiapp_frames_equal_with_and_without() {
    let scene = glyphs();
    for kept in [1, 2] {
        let seen = on_both(
            "windows",
            &scene,
            MULTI,
            (kept, Some(NO_CAP)),
            &windows(),
            1,
        );
        assert!(seen[0].2 > 0, "no shared flat");
    }
}

/// The snippet's fills refused by hand, a curve-free one and a curved one
/// (`Stage::refuse_fills`): prepared by R19 with the setting as without.
/// Then the snippet with its pentagon, star and ring made degenerate (one
/// move; closed without a line; no command), its marks found again: equal
/// over the sequence, and the two with a point are shared as any other.
///
/// Mutations caught: `refuse` read for one kind of request only; a flat
/// with no segment not held, so uploaded at each crossing.
#[test]
#[ignore = "sl1"]
fn refused_and_degenerate_fills_draw_alike() {
    let scene = snippet();
    let free = without_curves(&scene);
    let curved = scene.desc.fills.keys().find(|id| !free.contains(id));
    let refuse = vec![*free.first().unwrap(), *curved.unwrap()];
    for kind in KINDS {
        let (mut on, mut off) = (second(kind, 1), second(kind, 1));
        on.set_shared_levels(Some(NO_CAP));
        on.refuse_fills(refuse.clone());
        off.refuse_fills(refuse.clone());
        for (i, view) in [HOME, NEAR, HOME].iter().enumerate() {
            let a = draw(&mut on, &scene, &view.view(), SIZE).unwrap();
            let b = draw(&mut off, &scene, &view.view(), SIZE).unwrap();
            assert_eq!((a.second.refused, b.second.refused), (2, 2), "frame {i}");
            assert_eq!(a.built.segments, b.built.segments, "frame {i}");
            assert!(a.bytes == b.bytes, "{kind:?} frame {i}: pixels differ");
        }
    }

    let mut scene = snippet();
    let start = Point::new(1.5, -2.0);
    let paths = [
        (5, vec![PathCommand::MoveTo(start)]),
        (7, vec![PathCommand::MoveTo(start), PathCommand::Close]),
        (8, vec![]),
    ];
    for (id, commands) in paths {
        let id = FillId(id);
        assert!(free.contains(&id), "{id}: curve-free in the snippet");
        if commands.is_empty() {
            scene.control_boxes.remove(&id);
        } else {
            let b = [start.x, start.y, start.x, start.y];
            scene.control_boxes.insert(id, b);
        }
        let fill = Fill {
            path: Path { commands },
            ..(*scene.desc.fills[&id]).clone()
        };
        scene.desc.fills.insert(id, Arc::new(fill));
    }
    scene.curve_free = curve_free_fills(&scene.desc);
    assert_eq!(scene.curve_free, free, "degenerate paths have no curve");
    let start = (1, Some(NO_CAP));
    let seen = on_both("degenerate", &scene, SIZE, start, &sequence(), 1);
    // All 7 but the one without a point, which is never requested.
    assert_eq!(seen[0].2, 6, "shared after the first frame");
}

/// Tiger at 1280 × 800, where its file is present: home, 4 times home,
/// home, a fractional pan and 4 times home again. It has no curve-free
/// fill, so nothing is shared and every count is a stage's without.
///
/// Mutations caught: a curved fill requested as shared.
#[test]
#[ignore = "sl1"]
fn tiger_frames_equal_with_and_without() {
    let Some((scene, home)) = bench(&TIGER, BENCH, "tiger_frames_equal_with_and_without") else {
        return;
    };
    let start = (1, Some(NO_CAP));
    let seen = on_both("tiger", &scene, BENCH, start, &crossings(home, BENCH), 1);
    assert!(seen.iter().all(|s| s.2 == 0), "a shared flat");
}

/// Paris over `steps` views of [`crossings`] on `kind` and `size`, every
/// 16th raster's value and every pixel compared. With the setting, home
/// seen again uploads only the 14,744 paths with curves (design/027, step
/// s3) and its fractional pan none, and all 35,876 curve-free paths stay
/// shared.
fn paris(kind: RendererKind, size: SurfaceSize, steps: usize, test: &str) {
    let Some((scene, home)) = bench(&PARIS, size, test) else {
        return;
    };
    let start = (1, Some(NO_CAP));
    let steps = &crossings(home, size)[..steps];
    let seen = run_pair("paris", kind, &scene, size, start, steps, 16);
    let uploaded: Vec<usize> = seen.iter().map(|s| s.1.uploaded).collect();
    assert_eq!((uploaded[0], uploaded[2]), (50_620, 50_620 - 35_876));
    assert!(uploaded.get(3).is_none_or(|&n| n == 0), "{uploaded:?}");
    assert!(seen.iter().all(|s| s.2 == 35_876), "shared at each frame");
}

/// Paris at 1280 × 800 on `simd`, where its file is present.
///
/// Mutations caught: as `frames_equal_with_and_without`, over 50,620
/// paths; shared flats lost at a crossing.
#[test]
#[ignore = "sl1"]
fn paris_frames_equal_on_simd() {
    paris(RendererKind::Simd, BENCH, 5, "paris_frames_equal_on_simd");
}

/// Paris on `cpu`, home, 4 times home, home, on a surface of 160 × 100:
/// home shows every path on any surface, and `cpu`'s render grows with
/// the surface (about 10 s a frame at 1280 × 800 in a release build).
///
/// Mutations caught: as `paris_frames_equal_on_simd`.
#[test]
#[ignore = "sl1"]
fn paris_frames_equal_on_cpu() {
    let size = SurfaceSize::new(160, 100);
    paris(RendererKind::Cpu, size, 3, "paris_frames_equal_on_cpu");
}

/// Under the first preparation the setting changes nothing: frames as a
/// stage without it, no counts, no flat held.
///
/// Mutations caught: the setting reaching the first preparation's path.
#[test]
#[ignore = "sl1"]
fn first_preparation_is_unchanged() {
    let scene = snippet();
    let mut on = Stage::new(RendererKind::Cpu).unwrap();
    let mut off = Stage::new(RendererKind::Cpu).unwrap();
    on.set_shared_levels(Some(NO_CAP));
    for (i, view) in [HOME, NEAR, HOME].iter().enumerate() {
        let [a, b] = [&mut on, &mut off].map(|stage| {
            let mut target = Target::new(SIZE);
            let built = stage
                .draw_into(
                    &scene,
                    &view.view(),
                    Color::WHITE,
                    TileSize::T16,
                    &mut target,
                )
                .unwrap();
            (target.into_bytes(), built.prepared)
        });
        assert!(a == b, "frame {i}");
        assert_eq!((on.second(), on.flats_shared()), (None, 0), "frame {i}");
    }
    assert!(renderer_flats(&mut on, 100).is_empty());
}

// ---------------------------------------------------------------------
// What is held.

/// A view by its scale and translation.
#[derive(Clone, Copy)]
struct At(f64, [f64; 2]);

impl At {
    fn view(self) -> View {
        at(self.0, self.1)
    }
}

/// The whole snippet at scale 1, level 2.
const HOME: At = At(1.0, [0.0, 0.0]);
/// Scale 3, level 8 from [`HOME`]: every fill still within the guard
/// rectangle.
const NEAR: At = At(3.0, [-100.0, -60.0]);

/// The snippet's 12 fills, 7 curve-free, all in view at both views, by
/// hand. Levels kept 1, home, near, home, near: 12 paths uploaded, then
/// only the 5 with curves, whose 5 flats of the level left are released;
/// 12 held throughout, 7 of them shared. Levels kept 2: at near the 5 are
/// kept as well (17 held), and the returns upload and release nothing.
/// Without the setting (levels kept 1): 12 each time.
///
/// Mutations caught: curve-free fills requested at the frame's level;
/// shared flats released with their level; the setting read as on when it
/// is off; the clip triangle's fill requested at the level.
#[test]
#[ignore = "sl1"]
fn counts_by_hand() {
    let scene = snippet();
    // (uploaded, released, held), shared.
    type Row = ((usize, usize, usize), usize);
    let cases: [(u8, Option<u64>, [Row; 4]); 3] = [
        (
            1,
            Some(NO_CAP),
            [
                ((12, 0, 12), 7),
                ((5, 5, 12), 7),
                ((5, 5, 12), 7),
                ((5, 5, 12), 7),
            ],
        ),
        (
            2,
            Some(NO_CAP),
            [
                ((12, 0, 12), 7),
                ((5, 0, 17), 7),
                ((0, 0, 17), 7),
                ((0, 0, 17), 7),
            ],
        ),
        (
            1,
            None,
            [
                ((12, 0, 12), 0),
                ((12, 12, 12), 0),
                ((12, 12, 12), 0),
                ((12, 12, 12), 0),
            ],
        ),
    ];
    for (kept, cap, want) in cases {
        for kind in KINDS {
            let mut stage = second(kind, kept);
            stage.set_shared_levels(cap);
            for (i, (view, want)) in [HOME, NEAR, HOME, NEAR].iter().zip(want).enumerate() {
                let s = draw(&mut stage, &scene, &view.view(), SIZE).unwrap().second;
                assert_eq!((s.placed, s.refused), (12, 0), "frame {i}");
                let got = (s.uploaded, s.flats_released, s.flats_held);
                assert_eq!(
                    (got, stage.flats_shared()),
                    want,
                    "{kind:?}, levels kept {kept}, cap {cap:?}, frame {i}"
                );
            }
        }
    }
}

/// `flat_bytes` of each of `fills` flattened at `level`: 8n +
/// 4·subpaths.
fn sizes(scene: &DemoScene, fills: &BTreeSet<FillId>, level: f64) -> Vec<u64> {
    fills
        .iter()
        .map(|id| {
            let f = &scene.desc.fills[id];
            let flat = flatten(&f.path, f.rule, level).unwrap();
            let fig = validate_flat(&flat).unwrap();
            8 * u64::from(fig.segments) + 4 * u64::from(fig.subpaths)
        })
        .collect()
}

/// A raster's key, as the design names it: the fill, L, its phase and the
/// frame's level.
type Key = (FillId, [u64; 4], [u64; 2], u64);

/// The keys `view` asks for at `level`, clipped fills left out: every
/// instance's fill that meets the guard rectangle `g`, every group clip's
/// always.
fn keys(scene: &DemoScene, view: &View, g: &Guard, level: f64) -> BTreeSet<Key> {
    assert_eq!((view.angle, view.shear), (0.0, 0.0));
    let g = g.rect(view).unwrap().map(|v| v as f64);
    let m = view.matrix();
    let l = [m[0][0], m[0][1], m[1][0], m[1][1]].map(f64::to_bits);
    let frame = &scene.desc.frame;
    let instances = frame.instances.iter().map(|i| (i.fill, i.dx, i.dy, true));
    let clips = (frame.groups.iter())
        .filter_map(|g| g.clip)
        .map(|c| (FillId(c.raster.0), c.dx, c.dy, false));
    let mut out = BTreeSet::new();
    for (id, dx, dy, cull) in instances.chain(clips) {
        let a = scene.anchors[&id];
        let p = place(view, [a[0] + f64::from(dx), a[1] + f64::from(dy)]).unwrap();
        let b = transformed_box(&scene.desc.fills[&id].path, m).unwrap();
        let c = [0, 1].map(|i| p.offset[i] as f64 + p.phase[i]);
        let misses =
            c[0] + b[2] < g[0] || c[0] + b[0] > g[2] || c[1] + b[3] < g[1] || c[1] + b[1] > g[3];
        let oversized = b.iter().any(|v| v.abs() > OVERSIZED_PX);
        if !(oversized || cull && misses) {
            out.insert((id, l, p.phase.map(f64::to_bits), level.to_bits()));
        }
    }
    out
}

/// What a stage should hold, by design/017, design/018 and design/027's
/// texts: the flats of the current and of the kept level, the shared
/// ones, the last frame's rasters by key, and how many flats left since
/// the last frame (the setting going off).
#[derive(Default)]
struct Model {
    levels_kept: u8,
    cap: Option<u64>,
    current: Option<(f64, BTreeSet<FillId>)>,
    kept: Option<(f64, BTreeSet<FillId>)>,
    shared: BTreeSet<FillId>,
    rasters: BTreeSet<Key>,
    retired: usize,
}

/// What a frame should count: uploaded, released, placed.
type Counts = (usize, usize, usize);

impl Model {
    fn share(&mut self, cap: Option<u64>) {
        if cap.is_none() {
            self.retired += std::mem::take(&mut self.shared).len();
        }
        self.cap = cap;
    }

    /// A frame at `level` that asks for `keys`.
    fn frame(&mut self, scene: &DemoScene, level: f64, keys: BTreeSet<Key>) -> Counts {
        let free = without_curves(scene);
        let missed: Vec<Key> = keys.difference(&self.rasters).copied().collect();
        let paths: BTreeSet<FillId> = missed.iter().map(|k| k.0).collect();
        self.rasters = keys;

        let mut released = std::mem::take(&mut self.retired);
        let crossing = self.current.as_ref().is_none_or(|(l, _)| *l != level);
        if crossing {
            if self.kept.as_ref().is_some_and(|(l, _)| *l == level) {
                std::mem::swap(&mut self.current, &mut self.kept);
            } else {
                let mut left = self.current.replace((level, BTreeSet::new()));
                if self.levels_kept == 2 {
                    std::mem::swap(&mut left, &mut self.kept);
                }
                released += left.map_or(0, |(_, fills)| fills.len());
            }
        }
        let current = &mut self.current.as_mut().unwrap().1;
        let mut uploaded = 0;
        for &id in &paths {
            let set = match self.cap {
                Some(_) if free.contains(&id) => &mut self.shared,
                _ => &mut *current,
            };
            uploaded += usize::from(set.insert(id));
        }
        if let Some(cap) = self.cap
            && crossing
            && sizes(scene, &self.shared, SHARED_LEVEL).iter().sum::<u64>() > cap
        {
            let before = self.shared.len();
            self.shared.retain(|id| paths.contains(id));
            released += before - self.shared.len();
        }
        (uploaded, released, missed.len())
    }

    /// Every flat's `flat_bytes`, ascending.
    fn held(&self, scene: &DemoScene) -> Vec<u64> {
        let mut out = sizes(scene, &self.shared, SHARED_LEVEL);
        for (level, fills) in [&self.current, &self.kept].into_iter().flatten() {
            out.extend(sizes(scene, fills, *level));
        }
        out.sort_unstable();
        out
    }
}

/// The snippet against [`Model`] at every frame, at levels kept 1 and 2,
/// with no cap, a cap one byte under all curve-free paths, and 0: the
/// level (by hand), the paths uploaded, the flats released, held and
/// shared, the fills placed, and the renderer's own flats, size by size
/// (the curve-free paths all differ in size, so this says which).
///
/// The levels: ‖L‖_F = √2·scale is 1.41, 4.24, 14.1 and 339. At levels
/// kept 1 and 2 alike: 2; 8; 16, which also fits 4.24; 2 (at 2 the kept 8
/// does not fit 1.41); 8 (the kept 16 fits, but is neither the fresh
/// level nor next to 2); then 2 and 8 in turn; 512; 2.
///
/// Mutations caught: as `counts_by_hand`; the cap not passed on, or in
/// other units; the setting going off or on again not reaching the layer;
/// an oversized curve-free fill (the background at 240 times) requested
/// as a flat; a shared fill's raster missing at a frame that keeps its
/// key.
#[test]
#[ignore = "sl1"]
fn counts_follow_the_model() {
    let scene = snippet();
    let free = without_curves(&scene);
    let shared_sizes = sizes(&scene, &free, SHARED_LEVEL);
    let distinct: BTreeSet<u64> = shared_sizes.iter().copied().collect();
    assert_eq!(distinct.len(), free.len(), "sizes: {shared_sizes:?}");
    let all: u64 = shared_sizes.iter().sum();

    let (home, near) = (HOME.view(), NEAR.view());
    let deeper = at(10.0, [-300.0, -200.0]);
    let mut deep = home;
    assert!(deep.zoom_about(240.0, [70.0, 40.0]));
    let far = moved(near, [-300, 0]);
    // `None`: the setting goes off, and comes back with the same cap.
    let steps: [(Option<View>, f64); 21] = [
        (Some(home), 2.0),
        (Some(home), 2.0),
        (Some(panned(home, [0.5, 0.25])), 2.0),
        (Some(near), 8.0),
        (Some(far), 8.0),
        (Some(deeper), 16.0),
        (Some(near), 16.0),
        (Some(home), 2.0),
        (Some(near), 8.0),
        (Some(home), 2.0),
        (Some(far), 8.0),
        (None, 0.0),
        (Some(panned(far, [0.25, 0.0])), 8.0),
        (Some(home), 2.0),
        (None, 0.0),
        (Some(panned(home, [0.25, 0.25])), 2.0),
        (Some(near), 8.0),
        (Some(home), 2.0),
        (Some(deep), 512.0),
        (Some(home), 2.0),
        (Some(near), 8.0),
    ];
    for levels_kept in [1, 2] {
        for cap in [NO_CAP, all - 1, 0] {
            let mut stage = second(RendererKind::Cpu, levels_kept);
            let mut model = Model {
                levels_kept,
                ..Model::default()
            };
            stage.set_shared_levels(Some(cap));
            model.share(Some(cap));
            let (mut guard, mut issued): (Option<Guard>, usize) = (None, 0);
            let mut thinned = 0;
            for (i, (view, level)) in steps.iter().enumerate() {
                let what = format!("levels kept {levels_kept}, cap {cap}, step {i}");
                let Some(view) = view else {
                    let next = match model.cap {
                        Some(_) => None,
                        None => Some(cap),
                    };
                    stage.set_shared_levels(next);
                    model.share(next);
                    assert_eq!(stage.flats_shared(), 0, "{what}: going on or off");
                    continue;
                };
                let dims = (SIZE.width, SIZE.height);
                let g = match guard {
                    Some(g) if g.holds(view, dims) => g,
                    _ => Guard::around(view, dims),
                };
                guard = Some(g);
                let keys = keys(&scene, view, &g, *level);
                let before = model.shared.clone();
                let (uploaded, released, placed) = model.frame(&scene, *level, keys);
                thinned += before.difference(&model.shared).count();

                let s = draw(&mut stage, &scene, view, SIZE).unwrap().second;
                issued += s.uploaded;
                let held = model.held(&scene);
                assert_eq!(s.level, *level, "{what}: the level");
                assert_eq!((s.placed, s.refused), (placed, 0), "{what}: placed");
                assert_eq!(s.uploaded, uploaded, "{what}: paths_uploaded");
                assert_eq!(s.flats_released, released, "{what}: flats_released");
                assert_eq!(s.flats_held, held.len(), "{what}: flats_held");
                assert_eq!(
                    s.flat_bytes_held,
                    held.iter().sum::<u64>(),
                    "{what}: flat_bytes_held"
                );
                assert_eq!(
                    stage.flats_shared(),
                    model.shared.len(),
                    "{what}: flats_shared"
                );
                assert_eq!(
                    renderer_flats(&mut stage, issued),
                    held,
                    "{what}: the renderer's flats"
                );
            }
            assert_eq!(thinned > 0, cap != NO_CAP, "cap {cap}: {thinned} thinned");
        }
    }
}

// ---------------------------------------------------------------------
// The setting.

/// A new stage, of either preparation, has the setting off, and drawing
/// without it shares nothing.
///
/// Mutations caught: the demo's stage turning the setting on by itself.
#[test]
fn off_by_default() {
    let scene = snippet();
    for p in [Preparation::First, Preparation::Second] {
        let mut stage = Stage::with_preparation(RendererKind::Cpu, p).unwrap();
        assert_eq!((stage.shared_levels(), stage.flats_shared()), (None, 0));
        let mut target = Target::new(SIZE);
        for view in [HOME, NEAR] {
            stage
                .draw_into(
                    &scene,
                    &view.view(),
                    Color::WHITE,
                    TileSize::T16,
                    &mut target,
                )
                .unwrap();
        }
        assert_eq!((stage.shared_levels(), stage.flats_shared()), (None, 0));
    }
}

/// The setting outlives a switch to another renderer, a clear, and a
/// change of preparation, and reads back what was set: after each, home
/// uploads the 12 paths anew, near only the 5 with curves. Set to `None`,
/// that outlives them too.
///
/// Mutations caught: the switch's new layer without the setting, or with
/// the cap lost; the setting kept beside the layer and dropped by
/// `clear`; `set_preparation` resetting it.
#[test]
#[ignore = "sl1"]
fn the_setting_outlives_the_renderer() {
    let scene = snippet();
    type Act = fn(&mut Stage);
    let acts: [(&str, Act); 4] = [
        ("a switch to simd", |s| {
            s.switch(RendererKind::Simd).unwrap()
        }),
        ("a switch to cpu", |s| s.switch(RendererKind::Cpu).unwrap()),
        ("a clear", |s| s.clear().unwrap()),
        ("first and second", |s| {
            s.set_preparation(Preparation::First).unwrap();
            s.set_preparation(Preparation::Second).unwrap();
        }),
    ];
    let uploads: BTreeMap<Option<u64>, [usize; 3]> = [
        (Some(NO_CAP), [12, 5, 5]),
        (Some(12_345), [12, 5, 5]),
        (None, [12, 12, 12]),
    ]
    .into();
    for (cap, want) in uploads {
        let mut stage = second(RendererKind::Cpu, 1);
        stage.set_shared_levels(cap);
        draw(&mut stage, &scene, &HOME.view(), SIZE).unwrap();
        for (what, act) in acts {
            act(&mut stage);
            assert_eq!(stage.shared_levels(), cap, "{what}");
            assert_eq!(stage.flats_shared(), 0, "{what}: held");
            let got = [HOME, NEAR, HOME].map(|v| {
                let shot = draw(&mut stage, &scene, &v.view(), SIZE).unwrap();
                shot.second.uploaded
            });
            assert_eq!(got, want, "after {what}, cap {cap:?}");
        }
    }
}
