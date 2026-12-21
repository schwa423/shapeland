// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The crossing blocks per frame kind (design/018, section 5, step h0),
//! `cpu` and `simd` only, no GPU, macOS only.
//!
//! The scene is `demo_frames2.rs`'s snippet (viewBox 160 × 110, 8 fills:
//! the rectangle, the cubic's fill and its stroke, the ellipse, the
//! polyline's stroke, the miter stroke, the even-odd ring, the
//! quadratic) on 300 × 200 with `crossing_views`' views: A is home, scale
//! min(300/160, 200/110) = 20/11 = 1.818, ‖L‖_F = √2·1.818 = 2.571, level
//! 4; B is A times 4 about the surface's centre, ‖L‖_F = 10.285, level
//! 16. G is the surface grown by half its size on each side (x from −150
//! to 450, y from −100 to 300); under B, t = 4·(t_A − c) + c with t_A =
//! (150 − 1.818·80, 100 − 1.818·55) = (4.545, 0) and c = (150, 100), so
//! t_B = (−431.8, −300), and G covers scene x from (−150 + 431.8)/7.273 =
//! 38.75 to (450 + 431.8)/7.273 = 121.25, y from 27.5 to 82.5. The ring
//! (x from 124) misses it; the quadratic (x from 120) and every other
//! fill meet it. So A has 8 fills in view, B 7, none clipped (no box
//! passes 2^14 px), each fill its own path.
//!
//! - `snippet_figures` (not ignored: today's code): the levels and the
//!   fills in view above, from a fresh `cpu` stage and from the culling
//!   rule computed here.
//! - `crossing_kind_names`: the four kinds' names and block names, the
//!   existing ones unchanged.
//! - `second_kinds_in_block_order`: `second_kinds_of` lists the scene's
//!   bench kinds, `crossing`, then the four, in section 5's order.
//! - `crossing_timed_views`: B for the `-in` kinds, A for the `-out`
//!   kinds, `None` for any other kind.
//! - `rehearsal_levels_and_uploads`: for every kind on `cpu`, after
//!   `crossing_setup` the stage's level is the set-up's last view's; the
//!   rehearsal's timed frame is at the timed view's level, uploads as many
//!   paths as it has fills in view (levels kept 1: every timed frame
//!   crosses, and no flat of the timed level is held before it),
//!   releases the set-up level's flats and holds its own; equal to the
//!   set-up followed by the timed view drawn by hand; `simd` equal to
//!   `cpu`.
//! - `back_kinds_equal_cold_kinds_at_levels_kept_1`: section 5 says that
//!   with levels kept 1 a back block equals its cold block without the
//!   clear: the timed frame's counts of `crossing-back-in` equal
//!   `crossing-in`'s, `crossing-back-out`'s `crossing-out`'s, on fresh
//!   stages (levels kept 1, the default).
//! - `cold_kinds_start_from_a_cleared_stage`: on a stage that drew the
//!   timed view first, a cold kind's set-up view releases nothing (the
//!   clear released every flat) and uploads every path in view; its
//!   rehearsal equals a fresh stage's.
//! - `other_kinds_are_refused`: `crossing_setup` and
//!   `crossing_rehearsal` refuse `crossing` and a bench kind.
//!
//! Every case but the first needs h0's code and is ignored until then.

#![cfg(target_os = "macos")]

use std::collections::BTreeSet;

use spinext_core::{Color, SurfaceSize, Target, TileSize};
use spinext_testkit::scene::FillId;
use spinext_timing::demo::clip::{OVERSIZED_PX, transformed_box};
use spinext_timing::demo::frame::{DemoScene, Preparation, SecondBuilt, Stage, load_scene};
use spinext_timing::demo::scenes::Home;
use spinext_timing::demo::view::{Guard, RendererKind, View, place};
use spinext_timing::workloads::bench::{
    BenchKind, SecondKind, bench_second_block, crossing_views, kinds_of, second_kinds_of,
};
use spinext_timing::workloads::crossing::{crossing_rehearsal, crossing_setup, crossing_timed};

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

const DIMS: (u32, u32) = (300, 200);
const SIZE: SurfaceSize = SurfaceSize::new(300, 200);
const TILE: TileSize = TileSize::T16;

/// The levels of views A and B, by hand (module doc).
const LEVEL_A: f64 = 4.0;
const LEVEL_B: f64 = 16.0;
/// The fills in view of A and B, by hand (module doc).
const IN_VIEW_A: usize = 8;
const IN_VIEW_B: usize = 7;

/// The four kinds in section 5's order.
const CROSSINGS: [SecondKind; 4] = [
    SecondKind::CrossingIn,
    SecondKind::CrossingOut,
    SecondKind::CrossingBackIn,
    SecondKind::CrossingBackOut,
];

fn snippet() -> DemoScene {
    load_scene("snippet", SNIPPET, Home::SceneSize, 1).unwrap()
}

fn views(scene: &DemoScene) -> [View; 2] {
    let home = View::home(scene.home, DIMS).unwrap();
    crossing_views(home, DIMS).unwrap()
}

fn second(kind: RendererKind) -> Stage {
    Stage::with_preparation(kind, Preparation::Second).unwrap()
}

/// `view` drawn on `stage` into a scratch target on white: the fills in
/// view and the stage's `second()`.
fn draw(stage: &mut Stage, scene: &DemoScene, view: &View) -> (usize, SecondBuilt) {
    let mut target = Target::new(SIZE);
    let built = stage
        .draw_into(scene, view, Color::WHITE, TILE, &mut target)
        .unwrap();
    (built.frame.instances.len(), stage.second().unwrap())
}

/// The fills of `scene`'s instances that `view` neither culls nor clips
/// (as `demo_second.rs` computes them): G around the view, each instance
/// placed at its anchor plus its offset, culled when its fill's
/// transformed box misses G, clipped when a coordinate of the box passes
/// 2^14 px. Views without rotation or shear only.
fn kept(scene: &DemoScene, view: &View) -> BTreeSet<FillId> {
    assert_eq!((view.angle, view.shear), (0.0, 0.0));
    assert!(scene.desc.frame.groups.iter().all(|g| g.clip.is_none()));
    let g = Guard::around(view, DIMS).rect(view).unwrap();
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

/// A kind's set-up's last view, its timed view, and their levels and
/// fills in view, by hand from section 5's table.
fn plan(kind: SecondKind, [a, b]: [View; 2]) -> (View, View, f64, f64, usize, usize) {
    match kind {
        SecondKind::CrossingIn | SecondKind::CrossingBackIn => {
            (a, b, LEVEL_A, LEVEL_B, IN_VIEW_A, IN_VIEW_B)
        }
        SecondKind::CrossingOut | SecondKind::CrossingBackOut => {
            (b, a, LEVEL_B, LEVEL_A, IN_VIEW_B, IN_VIEW_A)
        }
        _ => unreachable!("not a crossing kind"),
    }
}

/// The hand figures of the module doc: the levels of A and B and their
/// fills in view on a fresh `cpu` stage, equal to the culling rule's
/// count; the ring culled under B; every fill a path of its own.
#[test]
fn snippet_figures() {
    let scene = snippet();
    assert_eq!(scene.desc.fills.len(), 8);
    assert_eq!(scene.desc.frame.instances.len(), 8);
    let fills: BTreeSet<FillId> = scene.desc.frame.instances.iter().map(|i| i.fill).collect();
    assert_eq!(fills.len(), 8, "each instance a fill of its own");
    let [a, b] = views(&scene);
    assert!(
        (a.scale - 20.0 / 11.0).abs() < 1e-12,
        "A's scale {}",
        a.scale
    );
    assert!(
        (b.scale - 80.0 / 11.0).abs() < 1e-12,
        "B's scale {}",
        b.scale
    );
    for (what, view, level, n) in [("A", a, LEVEL_A, IN_VIEW_A), ("B", b, LEVEL_B, IN_VIEW_B)] {
        let mut stage = second(RendererKind::Cpu);
        let (in_view, s) = draw(&mut stage, &scene, &view);
        assert_eq!(s.level, level, "{what}: level");
        assert_eq!(in_view, n, "{what}: fills in view");
        assert_eq!(kept(&scene, &view).len(), n, "{what}: the culling rule");
        assert_eq!(
            s.uploaded, n,
            "{what}: a fresh stage uploads every path in view"
        );
        assert_eq!((s.placed, s.refused), (n, 0), "{what}: placed, refused");
    }
}

/// The four kinds' names and block names; the existing ones unchanged.
#[test]
#[ignore = "h0"]
fn crossing_kind_names() {
    let names: Vec<&str> = CROSSINGS.iter().map(|k| k.name()).collect();
    assert_eq!(
        names,
        [
            "crossing-in",
            "crossing-out",
            "crossing-back-in",
            "crossing-back-out"
        ]
    );
    for k in CROSSINGS {
        assert_eq!(
            bench_second_block("paris", (1280, 800), k),
            format!(
                "bench-second/paris-1280x800/{}; metal in place; b2b warm; no markers",
                k.name()
            )
        );
    }
    assert_eq!(SecondKind::Crossing.name(), "crossing");
    assert_eq!(
        bench_second_block("tiger", (1280, 800), SecondKind::Crossing),
        "bench-second/tiger-1280x800/crossing; metal in place; b2b warm; no markers"
    );
    for k in kinds_of("paris") {
        assert_eq!(SecondKind::Bench(*k).name(), k.name());
    }
}

/// The group's kinds: the scene's bench kinds in order, `crossing`, then
/// the four in section 5's order; the block names all distinct.
#[test]
#[ignore = "h0"]
fn second_kinds_in_block_order() {
    for scene in ["tiger", "paris"] {
        let mut want: Vec<SecondKind> = kinds_of(scene)
            .iter()
            .map(|&k| SecondKind::Bench(k))
            .collect();
        want.push(SecondKind::Crossing);
        want.extend(CROSSINGS);
        assert_eq!(second_kinds_of(scene), want, "{scene}");
        let blocks: BTreeSet<String> = want
            .iter()
            .map(|&k| bench_second_block(scene, (1280, 800), k))
            .collect();
        assert_eq!(blocks.len(), want.len(), "{scene}: distinct block names");
    }
}

/// B for the `-in` kinds, A for the `-out` kinds; `None` for `crossing`
/// and every bench kind.
#[test]
#[ignore = "h0"]
fn crossing_timed_views() {
    let views = views(&snippet());
    let [a, b] = views;
    assert_eq!(crossing_timed(SecondKind::CrossingIn, &views), Some(b));
    assert_eq!(crossing_timed(SecondKind::CrossingBackIn, &views), Some(b));
    assert_eq!(crossing_timed(SecondKind::CrossingOut, &views), Some(a));
    assert_eq!(crossing_timed(SecondKind::CrossingBackOut, &views), Some(a));
    assert_eq!(crossing_timed(SecondKind::Crossing, &views), None);
    for k in BenchKind::ALL {
        assert_eq!(crossing_timed(SecondKind::Bench(k), &views), None, "{k:?}");
    }
}

/// For every kind on `cpu`: the level before and after the timed frame,
/// its uploads equal to its fills in view, the flats released and held,
/// the rehearsal equal to the set-up and the timed view drawn by hand,
/// and `simd` equal to `cpu`.
#[test]
#[ignore = "h0"]
fn rehearsal_levels_and_uploads() {
    let scene = snippet();
    let views = views(&scene);
    for kind in CROSSINGS {
        let what = kind.name();
        let (_, timed, before, after, n_before, n_timed) = plan(kind, views);

        let mut stage = second(RendererKind::Cpu);
        crossing_setup(&mut stage, &scene, kind, &views, SIZE, TILE).unwrap();
        assert_eq!(stage.level(), Some(before), "{what}: the level before");
        let setup = stage.second().expect("second() after the set-up");
        assert_eq!(setup.level, before, "{what}: the set-up's last frame");
        assert_eq!(setup.flats_held, n_before, "{what}: held before");
        let (in_view, by_hand) = draw(&mut stage, &scene, &timed);
        assert_eq!(in_view, n_timed, "{what}: fills in view");

        let mut cpu = second(RendererKind::Cpu);
        let s = crossing_rehearsal(&mut cpu, &scene, kind, &views, SIZE, TILE).unwrap();
        assert_eq!(cpu.level(), Some(after), "{what}: the stage's level after");
        assert_eq!(s.level, after, "{what}: the level after");
        assert_eq!(
            s.uploaded, in_view,
            "{what}: paths_uploaded = fills in view"
        );
        assert_eq!(s.uploaded, n_timed, "{what}: paths_uploaded");
        assert_eq!(s.placed, n_timed, "{what}: fills_placed");
        assert_eq!(s.refused, 0, "{what}: fills_refused");
        assert_eq!(
            s.flats_released, n_before,
            "{what}: the set-up level's flats"
        );
        assert_eq!(s.flats_held, n_timed, "{what}: flats_held");
        assert_eq!(s, by_hand, "{what}: the rehearsal against set-up and draw");

        let mut simd = second(RendererKind::Simd);
        let t = crossing_rehearsal(&mut simd, &scene, kind, &views, SIZE, TILE).unwrap();
        assert_eq!(t, s, "{what}: simd against cpu");
    }
}

/// Section 5: "With levels kept 1 a back block equals its cold block
/// without the clear". On fresh stages (levels kept 1) the timed frame's
/// counts of each back kind equal its cold kind's.
#[test]
#[ignore = "h0"]
fn back_kinds_equal_cold_kinds_at_levels_kept_1() {
    let scene = snippet();
    let views = views(&scene);
    for (back, cold) in [
        (SecondKind::CrossingBackIn, SecondKind::CrossingIn),
        (SecondKind::CrossingBackOut, SecondKind::CrossingOut),
    ] {
        let run = |k| {
            let mut stage = second(RendererKind::Cpu);
            crossing_rehearsal(&mut stage, &scene, k, &views, SIZE, TILE).unwrap()
        };
        assert_eq!(
            run(back),
            run(cold),
            "{} against {}",
            back.name(),
            cold.name()
        );
    }
}

/// On a stage that drew the timed view twice first (its level's flats
/// held, nothing retired), a cold kind's set-up view releases no flat,
/// since `Stage::clear` released them all, and uploads every path in
/// view; a back kind's first set-up view releases the timed level's
/// flats. The cold rehearsal on that stage equals a fresh stage's.
#[test]
#[ignore = "h0"]
fn cold_kinds_start_from_a_cleared_stage() {
    let scene = snippet();
    let views = views(&scene);
    for kind in CROSSINGS {
        let what = kind.name();
        let (_, timed, before, _, n_before, n_timed) = plan(kind, views);
        let cold = matches!(kind, SecondKind::CrossingIn | SecondKind::CrossingOut);

        let mut primed = second(RendererKind::Cpu);
        draw(&mut primed, &scene, &timed);
        let (_, p) = draw(&mut primed, &scene, &timed);
        assert_eq!(
            (p.flats_held, p.flats_released),
            (n_timed, 0),
            "{what}: primed"
        );
        crossing_setup(&mut primed, &scene, kind, &views, SIZE, TILE).unwrap();
        let s = primed.second().unwrap();
        assert_eq!(s.level, before, "{what}: the set-up's level");
        if cold {
            assert_eq!(
                s.flats_released, 0,
                "{what}: nothing held before the set-up view"
            );
            assert_eq!(s.uploaded, n_before, "{what}: the set-up view's uploads");
            assert_eq!(s.flats_held, n_before, "{what}: held after the set-up");

            let mut again = second(RendererKind::Cpu);
            draw(&mut again, &scene, &timed);
            let r = crossing_rehearsal(&mut again, &scene, kind, &views, SIZE, TILE).unwrap();
            let mut fresh = second(RendererKind::Cpu);
            let f = crossing_rehearsal(&mut fresh, &scene, kind, &views, SIZE, TILE).unwrap();
            assert_eq!(r, f, "{what}: primed against fresh");
        } else {
            // The first set-up frame is the timed view, at the primed
            // level, so it keeps the primed flats; the second crosses and
            // releases them.
            assert_eq!(s.flats_released, n_timed, "{what}: the last set-up frame");
            assert_eq!(s.flats_held, n_before, "{what}: held after the set-up");
        }
    }
}

/// `crossing_setup` and `crossing_rehearsal` refuse a kind that is not
/// one of the four.
#[test]
#[ignore = "h0"]
fn other_kinds_are_refused() {
    let scene = snippet();
    let views = views(&scene);
    for kind in [SecondKind::Crossing, SecondKind::Bench(BenchKind::Zoom)] {
        let mut stage = second(RendererKind::Cpu);
        assert!(
            crossing_setup(&mut stage, &scene, kind, &views, SIZE, TILE).is_err(),
            "{kind:?}: crossing_setup"
        );
        assert!(
            crossing_rehearsal(&mut stage, &scene, kind, &views, SIZE, TILE).is_err(),
            "{kind:?}: crossing_rehearsal"
        );
    }
}
