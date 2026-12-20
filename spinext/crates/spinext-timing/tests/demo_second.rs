// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo under the second preparation (design/017, "The demo under
//! the second preparation (g7)", "Test surfaces": g7's tests), `cpu` and
//! `simd` only, no GPU, macOS only.
//!
//! On the snippet scene of `demo_frames2.rs` at 320 × 200 unless named:
//!
//! - `second_frames_over_levels`: the level sequence 2, 8, 16, 16, 4, 1;
//!   `cpu`, `simd` at all threads and at 1 thread equal at every frame;
//!   each frame equal to a fresh `cpu` stage's primed at its level.
//! - `second_layer_across_levels`: `flats_held`, `flat_bytes_held` and
//!   `flats_released` against the fills kept since the level became
//!   current, computed here from the scene.
//! - `second_refused_fill_draws_as_first`: a refused fill draws as
//!   `Stage::new` draws it.
//! - `second_culls_on_the_control_box`: a thin rotated triangle culled
//!   by `transformed_box` under `First` and kept by the control box
//!   under `Second`, with no pixel.
//! - `second_oversized_threshold`: the reach from the anchor on both
//!   sides of 2^14 px, and a rotated triangle whose control box passes
//!   2^14 px while `transformed_box` does not.
//! - `second_deep_zoom_clips_on_r19`: clipped fills at 1000 times are
//!   prepared by R19, not placed; `cpu` = `simd`.
//! - `second_failed_commit_leaves_the_stage`: a commit failing on id
//!   exhaustion leaves the stage as after the frame before.
//! - `preparation_flag`: `demo`'s `--preparation` parsing (not ignored:
//!   the flag's parsing is in place before g7).
//!
//! Every case but the last needs g7's code and is ignored until then.

#![cfg(target_os = "macos")]

use std::collections::BTreeSet;
use std::f64::consts::{FRAC_PI_4, FRAC_PI_6};

use spinext_core::flat::validate_flat;
use spinext_core::flat_renderer::FlatStore;
use spinext_core::{Color, RasterId, SurfaceSize, Target, TileSize, flatten};
use spinext_simd::SimdRenderer;
use spinext_testkit::scene::FillId;
use spinext_timing::demo::clip::{OVERSIZED_PX, transformed_box};
use spinext_timing::demo::frame::{
    Built, DemoRenderer, DemoScene, Preparation, SecondBuilt, Stage, load_scene,
};
use spinext_timing::demo::parse_demo_args;
use spinext_timing::demo::scenes::Home;
use spinext_timing::demo::view::{Guard, RendererKind, View, place};

/// `demo_frames2.rs`'s snippet scene: fills, a filled and stroked cubic,
/// an opacity group, strokes, an even-odd ring, a quadratic.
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

fn snippet() -> DemoScene {
    load_scene("snippet", SNIPPET, Home::SceneSize, 1).unwrap()
}

/// A scene of one SVG element on a viewBox from the origin (so its
/// coordinates are the path's), stroke level 0.
fn one_fill(element: &str, w: u32, h: u32) -> DemoScene {
    let text =
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}">{element}</svg>"#);
    let scene = load_scene("one", &text, Home::SceneSize, 0).unwrap();
    assert_eq!(scene.desc.fills.len(), 1, "{element}");
    scene
}

/// The sequence's scales: ‖L‖_F = √2·s is 1.41, 4.24, 14.1, 4.24, 2.83,
/// 0.71.
const SCALES: [f64; 6] = [1.0, 3.0, 10.0, 3.0, 2.0, 0.5];
/// The levels the layer's rule gives them: up from none to 2, to 8, to
/// 16; 4.24 > 16/4 keeps 16; 2.83 ≤ 4 falls to 4; 0.71 ≤ 1 falls to 1.
const LEVELS: [f64; 6] = [2.0, 8.0, 16.0, 16.0, 4.0, 1.0];

fn sequence() -> Vec<View> {
    SCALES
        .iter()
        .map(|&s| View::new(s, 0.0, [0.0, 0.0]).unwrap())
        .collect()
}

fn second(kind: RendererKind) -> Stage {
    let stage = Stage::with_preparation(kind, Preparation::Second).unwrap();
    assert_eq!(stage.preparation(), Preparation::Second);
    stage
}

/// `view` on `stage` (`cpu` or `simd`) into a fresh target of `size` on
/// white: the pixels, the frame and the stage's `second()`.
fn drawn(
    stage: &mut Stage,
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
) -> (Vec<u8>, Built, Option<SecondBuilt>) {
    let mut target = Target::new(size);
    let built = stage
        .draw_into(scene, view, Color::WHITE, TileSize::T16, &mut target)
        .unwrap();
    (target.into_bytes(), built, stage.second())
}

/// Panics naming how many pixels differ and the first, unless equal.
fn same(got: &[u8], want: &[u8], size: SurfaceSize, what: &str) {
    assert_eq!(got.len(), want.len(), "{what}");
    if got != want {
        let n = got
            .chunks(4)
            .zip(want.chunks(4))
            .filter(|(a, b)| a != b)
            .count();
        let i = got
            .chunks(4)
            .zip(want.chunks(4))
            .position(|(a, b)| a != b)
            .unwrap();
        let w = size.width as usize;
        panic!(
            "{what}: {n} pixels differ, the first at ({}, {})",
            i % w,
            i / w
        );
    }
}

fn all_white(bytes: &[u8]) -> bool {
    bytes.chunks(4).all(|p| p == [255; 4])
}

/// A `cpu` stage, then a `simd` one at its default threads and one at 1
/// thread, each under `Second`.
fn three_stages() -> [(&'static str, Stage); 3] {
    let mut one = second(RendererKind::Simd);
    *one.renderer() = DemoRenderer::Simd(SimdRenderer::with_threads(1));
    [
        ("cpu", second(RendererKind::Cpu)),
        ("simd", second(RendererKind::Simd)),
        ("simd 1 thread", one),
    ]
}

/// The level sequence on `cpu` and `simd` (1 and all threads), equal
/// byte for byte at every frame; each frame's level and the stage's; and
/// each frame equal to a fresh `cpu` stage's that first draws a view of
/// norm 0.85·level (√2·0.6, so its first level is exactly that level)
/// and then the frame's view, whose norm lies in (level/4, level], so
/// the level is kept: the frame depends on its level, not on the path
/// that led to it.
#[test]
fn second_frames_over_levels() {
    let scene = snippet();
    let mut stages = three_stages();
    for (i, view) in sequence().iter().enumerate() {
        let level = LEVELS[i];
        let what = format!("frame {i} (scale {})", SCALES[i]);
        let mut first: Option<Vec<u8>> = None;
        for (name, stage) in &mut stages {
            let (bytes, _, s) = drawn(stage, &scene, view, SIZE);
            let s = s.unwrap_or_else(|| panic!("{what} {name}: no second()"));
            assert_eq!(s.level, level, "{what} {name}");
            assert_eq!(stage.level(), Some(level), "{what} {name}");
            match &first {
                None => {
                    assert!(!all_white(&bytes), "{what}: blank");
                    first = Some(bytes);
                }
                Some(want) => same(&bytes, want, SIZE, &format!("{what}: {name} against cpu")),
            }
        }
        let mut fresh = second(RendererKind::Cpu);
        let prime = View::new(0.6 * level, 0.0, [0.0, 0.0]).unwrap();
        drawn(&mut fresh, &scene, &prime, SIZE);
        assert_eq!(fresh.level(), Some(level), "{what}: primed");
        let (bytes, _, s) = drawn(&mut fresh, &scene, view, SIZE);
        assert_eq!(s.unwrap().level, level, "{what}: primed, then the frame");
        same(
            &bytes,
            first.as_ref().unwrap(),
            SIZE,
            &format!("{what}: the primed stage against the sequence"),
        );
    }
}

/// The fills of `scene`'s instances that `view` neither culls nor
/// clips, as the second preparation decides on a surface of `size`
/// without rotation or shear (where the control box equals
/// `transformed_box`, design/017 "Culling and clipping"): G made around
/// the view, each instance placed at its anchor plus its offset, culled
/// when its box misses G, clipped when a coordinate of its box passes
/// 2^14 px.
fn kept(scene: &DemoScene, view: &View, size: SurfaceSize) -> BTreeSet<FillId> {
    assert_eq!(view.angle, 0.0);
    assert_eq!(view.shear, 0.0);
    assert!(scene.desc.frame.groups.iter().all(|g| g.clip.is_none()));
    let dims = (size.width, size.height);
    let g = Guard::around(view, dims).rect(view).unwrap();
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

/// On the level sequence: `flats_held` is the number of distinct fills
/// not clipped and not culled in any frame since the current level
/// became current (refused ones included: a path stays while its level
/// is current), `flat_bytes_held` their Σ (8n + 4·subpaths) from
/// `validate_flat` of `flatten` at that level, and `flats_released` at
/// a level change the previous level's count, else 0.
#[test]
fn second_layer_across_levels() {
    let scene = snippet();
    let mut stage = second(RendererKind::Cpu);
    let mut held: BTreeSet<FillId> = BTreeSet::new();
    let mut previous: Option<(f64, usize)> = None;
    for (i, view) in sequence().iter().enumerate() {
        let level = LEVELS[i];
        let what = format!("frame {i} (scale {}, level {level})", SCALES[i]);
        let released = match previous {
            Some((l, n)) if l != level => {
                held.clear();
                n
            }
            _ => 0,
        };
        held.extend(kept(&scene, view, SIZE));
        assert!(!held.is_empty(), "{what}: nothing kept");
        let (_, _, s) = drawn(&mut stage, &scene, view, SIZE);
        let s = s.unwrap_or_else(|| panic!("{what}: no second()"));
        assert_eq!(s.level, level, "{what}");
        assert_eq!(s.flats_held, held.len(), "{what}: flats_held");
        let bytes: u64 = held.iter().map(|&f| flat_bytes(&scene, f, level)).sum();
        assert_eq!(s.flat_bytes_held, bytes, "{what}: flat_bytes_held");
        assert_eq!(s.flats_released, released, "{what}: flats_released");
        previous = Some((level, held.len()));
    }
}

/// A one-fill scene with its fill listed by `refuse_fills` draws under
/// `Second` the pixels `Stage::new` (`First`) draws: it is prepared by
/// R19 as `First` prepares it; `refused` 1, `placed` 0.
#[test]
fn second_refused_fill_draws_as_first() {
    let scene = one_fill(
        r##"<path d="M 5 5 C 30 0 38 20 20 26 Z" fill="#2050c0"/>"##,
        40,
        30,
    );
    let id = *scene.desc.fills.keys().next().unwrap();
    let view = View::new(4.0, 0.3, [120.3, 20.7]).unwrap();
    let mut first = Stage::new(RendererKind::Cpu).unwrap();
    assert_eq!(first.preparation(), Preparation::First);
    let (want, a, none) = drawn(&mut first, &scene, &view, SIZE);
    assert_eq!(none, None, "second() under First");
    assert_eq!(a.prepared, 1);
    assert!(!all_white(&want), "blank");
    let mut stage = second(RendererKind::Cpu);
    stage.refuse_fills(vec![id]);
    let (got, b, s) = drawn(&mut stage, &scene, &view, SIZE);
    let s = s.expect("second()");
    assert_eq!((s.refused, s.placed), (1, 0));
    assert_eq!(b.prepared, 1);
    same(&got, &want, SIZE, "refused under Second against First");
}

/// On 64 × 48 (G = [−32, −24, 96, 72]) the thin triangle (−50.5, −50),
/// (49.5, 50), (50.5, 50), anchored at (0, 0), under a rotation of π/4
/// placing the anchor at (−60, 24): its points' box under L spans x
/// −0.35 to 0.35, so −60.35 to −59.65 on the surface, left of −32, and
/// `First` culls it; its control box's corners (50.5, −50) and (−50.5,
/// 50) widen it to x −131.06 to 11.06, y −47.06 to 95.06, which meets G:
/// `Second` keeps it, placed, with no pixel on the surface. Both frames
/// are all background.
#[test]
fn second_culls_on_the_control_box() {
    let size = SurfaceSize::new(64, 48);
    let scene = one_fill(r#"<path d="M -50.5 -50 L 49.5 50 L 50.5 50 Z"/>"#, 64, 48);
    let id = *scene.desc.fills.keys().next().unwrap();
    assert_eq!(scene.anchors[&id], [0.0, 0.0]);
    let view = View::new(1.0, FRAC_PI_4, [-60.0, 24.0]).unwrap();
    let mut first = Stage::new(RendererKind::Cpu).unwrap();
    let (want, a, _) = drawn(&mut first, &scene, &view, size);
    assert_eq!((a.culled, a.prepared), (1, 0), "First");
    assert!(a.frame.instances.is_empty(), "First");
    let mut stage = second(RendererKind::Cpu);
    let (got, b, s) = drawn(&mut stage, &scene, &view, size);
    let s = s.expect("second()");
    assert_eq!(b.culled, 0, "Second culled");
    assert_eq!(s.placed, 1, "Second placed");
    assert_eq!(b.frame.instances.len(), 1, "Second");
    assert!(all_white(&want) && all_white(&got));
    same(&got, &want, size, "Second against First");
}

/// `frame.rs` calls a fill oversized when a coordinate of its box,
/// measured from its anchor (the box's centre), has |v| > 2^14 px. A
/// rectangle W wide at scale 1 reaches W/2: 32766 reaches 16383, 32768
/// reaches 16384 (not greater), 32770 reaches 16385; without rotation
/// the control box equals `transformed_box`, so clipped is 0, 0, 1 under
/// both preparations. The triangle (−18000, −3000), (18000, 3000),
/// (17999, 3000) under a rotation of π/6: its control box's corner
/// (18000, −3000) reaches x = 15588.5 + 1500 = 17088.5 > 2^14, so
/// `Second` asks `transformed_box`, whose farthest point reaches
/// 14088.5 and 11598.1, within 2^14: clipped 0 under both.
#[test]
fn second_oversized_threshold() {
    let size = SurfaceSize::new(64, 48);
    let mut cases: Vec<(String, DemoScene, View, usize)> = Vec::new();
    for (w, clipped) in [(32766u32, 0), (32768, 0), (32770, 1)] {
        let scene = one_fill(
            &format!(r#"<rect x="0" y="0" width="{w}" height="10"/>"#),
            64,
            48,
        );
        let view = View::new(1.0, 0.0, [32.0 - f64::from(w) / 2.0, 19.0]).unwrap();
        cases.push((format!("rectangle {w} wide"), scene, view, clipped));
    }
    let scene = one_fill(
        r#"<path d="M -18000 -3000 L 18000 3000 L 17999 3000 Z"/>"#,
        64,
        48,
    );
    let id = *scene.desc.fills.keys().next().unwrap();
    assert_eq!(scene.anchors[&id], [0.0, 0.0]);
    let view = View::new(1.0, FRAC_PI_6, [32.0, 24.0]).unwrap();
    cases.push(("rotated triangle".into(), scene, view, 0));
    for p in [Preparation::First, Preparation::Second] {
        for (what, scene, view, clipped) in &cases {
            let mut stage = Stage::with_preparation(RendererKind::Cpu, p).unwrap();
            let (_, b, s) = drawn(&mut stage, scene, view, size);
            assert_eq!(b.culled, 0, "{what} {p:?}: culled");
            assert_eq!(b.clipped, *clipped, "{what} {p:?}: clipped");
            if p == Preparation::Second {
                let s = s.expect("second()");
                assert_eq!(
                    s.placed + s.refused,
                    1 - clipped,
                    "{what}: placed or refused"
                );
            }
        }
    }
}

/// The snippet at 1000 times with scene point (25, 20), inside its
/// first rectangle, at the surface's centre: that rectangle reaches past
/// 2^14 px from its anchor and is clipped. Clipped fills (at least 1)
/// count in `Built::clipped` and `prepared` (R19), not in `placed`, and
/// every fill drawn is prepared or placed; `cpu` = `simd`.
#[test]
fn second_deep_zoom_clips_on_r19() {
    let scene = snippet();
    let view = View::new(1000.0, 0.0, [160.0 - 25000.0, 100.0 - 20000.0]).unwrap();
    let mut cpu = second(RendererKind::Cpu);
    let mut simd = second(RendererKind::Simd);
    let (want, a, s) = drawn(&mut cpu, &scene, &view, SIZE);
    let s = s.expect("second()");
    assert!(a.clipped >= 1, "clipped {}", a.clipped);
    assert_eq!(
        a.prepared,
        a.clipped + s.refused,
        "prepared: the clipped and refused"
    );
    assert_eq!(
        s.placed + a.prepared,
        a.frame.instances.len(),
        "every fill drawn is placed or prepared"
    );
    assert!(!all_white(&want), "blank");
    let (got, b, t) = drawn(&mut simd, &scene, &view, SIZE);
    assert_eq!((b.clipped, b.prepared), (a.clipped, a.prepared));
    assert_eq!(t, Some(s));
    same(&got, &want, SIZE, "simd against cpu");
}

/// A `cpu` stage whose store issues its last id after the uploads of the
/// sequence's first two frames: the third frame (a new level, so new
/// uploads) fails; the cache's size, `second()` and `level()` are as
/// after frame two; drawing frame two's view again succeeds with no
/// upload and its earlier pixels.
#[test]
fn second_failed_commit_leaves_the_stage() {
    let scene = snippet();
    let views = sequence();
    let mut probe = second(RendererKind::Cpu);
    let mut u = 0;
    for view in &views[..2] {
        let (_, _, s) = drawn(&mut probe, &scene, view, SIZE);
        u += s.expect("second()").uploaded;
    }
    assert!(u > 0);
    let mut stage = second(RendererKind::Cpu);
    let DemoRenderer::Cpu(r) = stage.renderer() else {
        panic!("a cpu stage");
    };
    *r.flat_store_mut() = FlatStore::starting_at(u32::MAX - u32::try_from(u).unwrap());
    drawn(&mut stage, &scene, &views[0], SIZE);
    let (two, _, after) = drawn(&mut stage, &scene, &views[1], SIZE);
    let len = stage.cache().len();
    let level = stage.level();
    assert_eq!(level, Some(LEVELS[1]));
    let mut target = Target::new(SIZE);
    let e = stage.draw_into(&scene, &views[2], Color::WHITE, TileSize::T16, &mut target);
    assert!(e.is_err(), "the third frame should fail on id exhaustion");
    assert_eq!(stage.cache().len(), len, "cache");
    assert_eq!(stage.second(), after, "second()");
    assert_eq!(stage.level(), level, "level()");
    let (again, _, s) = drawn(&mut stage, &scene, &views[1], SIZE);
    assert_eq!(
        s.expect("second()").uploaded,
        0,
        "uploads drawing frame two again"
    );
    same(&again, &two, SIZE, "frame two again");
}

/// The raster ids `cpu` holds, probed by `raster_counts` (`Some` only
/// for a held id) over every id up to `bound`: `cpu` issues ids 0, 1,
/// 2, ... and never reuses one.
fn cpu_held(stage: &mut Stage, bound: u32) -> BTreeSet<RasterId> {
    let DemoRenderer::Cpu(r) = stage.renderer() else {
        panic!("a cpu stage");
    };
    (0..bound)
        .map(RasterId)
        .filter(|&id| r.raster_counts(id).is_some())
        .collect()
}

/// The raster ids a frame draws: its instances' and group clips'.
fn drawn_ids(built: &Built) -> BTreeSet<RasterId> {
    let f = &built.frame;
    f.instances
        .iter()
        .map(|i| i.raster)
        .chain(f.groups.iter().filter_map(|g| g.clip.map(|c| c.raster)))
        .collect()
}

/// Over the level sequence on `cpu`, after each frame drawn by
/// `draw_into` (which releases `Built::stale`), the renderer holds
/// exactly the rasters that frame draws, as many as the cache holds:
/// nothing of an earlier level or view survives. The same holds under
/// `First` on the same sequence, and both hold as many rasters at each
/// frame (without rotation or shear the two cull and clip alike).
#[test]
fn second_releases_the_rasters_it_no_longer_draws() {
    let scene = snippet();
    let mut first = Stage::new(RendererKind::Cpu).unwrap();
    let mut stage = second(RendererKind::Cpu);
    let mut seen = 0u32;
    for (i, view) in sequence().iter().enumerate() {
        let what = format!("frame {i} (scale {})", SCALES[i]);
        let mut held = Vec::new();
        for (name, st) in [("First", &mut first), ("Second", &mut stage)] {
            let (_, built, _) = drawn(st, &scene, view, SIZE);
            let ids = drawn_ids(&built);
            seen = seen.max(ids.iter().map(|r| r.0 + 1).max().unwrap_or(0));
            let on_cpu = cpu_held(st, seen + 256);
            assert_eq!(on_cpu, ids, "{what} {name}: rasters held on cpu");
            assert_eq!(st.cache().len(), ids.len(), "{what} {name}: the cache");
            held.push(on_cpu.len());
        }
        assert_eq!(held[0], held[1], "{what}: held under First and Second");
    }
}

/// `demo --preparation first|second`, at most once, a value required.
#[test]
fn preparation_flag() {
    let args = |a: &[&str]| parse_demo_args(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    assert_eq!(
        args(&["--preparation", "first"]).unwrap().preparation,
        Preparation::First
    );
    assert_eq!(
        args(&["--preparation", "second", "--scene", "glyph"])
            .unwrap()
            .preparation,
        Preparation::Second
    );
    for bad in [
        &["--preparation"][..],
        &["--preparation", "third"],
        &["--preparation", "Second"],
        &["--preparation", "first", "--preparation", "first"],
    ] {
        assert!(args(bad).is_err(), "{bad:?}");
    }
    assert_eq!(Preparation::default(), Preparation::First);
}

/// Without the flag the demo draws by the second preparation (g7's last
/// change); the enum's own default, which `Stage::new` and every existing
/// test use, stays `First`.
#[test]
fn preparation_defaults_to_second_without_the_flag() {
    let none: Vec<String> = Vec::new();
    assert_eq!(
        parse_demo_args(&none).unwrap().preparation,
        Preparation::Second
    );
    assert_eq!(Preparation::default(), Preparation::First);
}
