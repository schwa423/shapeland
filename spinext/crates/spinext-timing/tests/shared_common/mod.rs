// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What `demo_second_shared.rs` and `gpu_demo_second_shared.rs` share
//! (design/027 step s1): the scenes, the scripts of frames and setting
//! changes, and [`run_pair`], which plays a script on a stage with the
//! setting and on one without and compares them at every frame.

#![allow(dead_code)]

use std::collections::BTreeSet;

use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{PathCommand, RasterId, SurfaceSize, Target, TileSize};
use spinext_metal::renderer::testing::Hooks;
use spinext_testkit::hash::fnv1a64;
use spinext_testkit::scene::FillId;
use spinext_timing::demo::frame::{
    Built, DemoRenderer, DemoScene, Preparation, SecondBuilt, Stage, load_scene, multiapp_scene,
};
use spinext_timing::demo::scenes::{BenchScene, Home, MultiAppKind, stroke_level};
use spinext_timing::demo::view::{FrameKind, RendererKind, View, frame_kind};
use spinext_timing::workloads::bench::{BENCH_SCENES_VAR, bench_file, crossing_views, read_bench};

/// A cap no scene here reaches.
pub const NO_CAP: u64 = u64::MAX;

/// A scene written for these tests, in paint order, `-` for a path
/// without a curve and `~` for one with: a background larger than the
/// guard rectangle at a deep zoom (-), a cubic (~) and its stroke's
/// outline (~); a group clipped to a triangle (the clip -) holding an
/// ellipse (~) and a rectangle (-); a translucent group clipped to a
/// circle (the clip ~) holding a star (-); an even-odd ring of two
/// rectangles (-); a quadratic (~); a mitred polyline's outline (-); a
/// small hexagon in the far corner (-), out of view when zoomed in. The
/// curve-free paths all differ in size.
const SNIPPET: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 160 110">
  <clipPath id="tri"><path d="M 8 40 L 80 30 L 60 108 Z"/></clipPath>
  <clipPath id="round"><circle cx="112" cy="78" r="24"/></clipPath>
  <path d="M 0 0 H 160 V 110 H 0 Z" fill="#e8e4d0"/>
  <path d="M 64 14 C 108 0 118 52 72 58 Z" fill="#1848b8" stroke="#0c0c0c" stroke-width="3" stroke-linejoin="round"/>
  <g clip-path="url(#tri)">
    <ellipse cx="40" cy="74" rx="24" ry="15" fill="#18a038" fill-opacity="0.7"/>
    <path d="M 20 36 L 58 33 L 66 60 L 40 70 L 24 58 Z" fill="#b02818"/>
  </g>
  <g clip-path="url(#round)" opacity="0.6">
    <path d="M 112 52 L 119 70 L 138 70 L 123 82 L 129 101 L 112 90 L 95 101 L 101 82 L 86 70 L 105 70 Z" fill="#5a0090"/>
  </g>
  <path d="M 124 12 h 26 v 40 h -26 Z M 130 20 h 14 v 24 h -14 Z" fill="#d89800" fill-rule="evenodd"/>
  <path d="M 14 100 Q 34 70 50 104 Z" fill="#006070"/>
  <path d="M 10 10 L 30 26 L 36 8 L 52 22" fill="none" stroke="#7a3c00" stroke-width="2.25" stroke-linejoin="miter"/>
  <path d="M 150 100 L 155 99 L 158 101 L 157 106 L 153 108 L 149 105 Z" fill="#c01060"/>
</svg>"##;

/// The snippet's surface.
pub const SIZE: SurfaceSize = SurfaceSize::new(320, 200);
/// The multi-app scene's surface.
pub const MULTI: SurfaceSize = SurfaceSize::new(640, 400);
/// The bench scenes' surface.
pub const BENCH: SurfaceSize = SurfaceSize::new(1280, 800);

pub fn snippet() -> DemoScene {
    load_scene("shared", SNIPPET, Home::SceneSize, 1).unwrap()
}

pub fn glyphs() -> DemoScene {
    multiapp_scene("glyph", MultiAppKind::Glyph, MULTI).unwrap()
}

/// `scene` as the bench loads it on a surface of `size` (strokes outlined
/// at the home view's level) and its home view; `None`, with a skip line naming
/// `test`, when its file is not present. A file present but different
/// panics.
pub fn bench(scene: &BenchScene, size: SurfaceSize, test: &str) -> Option<(DemoScene, View)> {
    let var = std::env::var_os(BENCH_SCENES_VAR);
    if !bench_file(scene, var.as_deref()).0.is_file() {
        eprintln!("SKIPPED: {test}: {}'s file is not present", scene.name);
        return None;
    }
    let (bytes, _) = read_bench(scene, var.as_deref()).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    let first = load_scene(scene.name, &text, scene.home, 0).unwrap();
    let home = View::home(first.home, (size.width, size.height)).unwrap();
    let loaded = match stroke_level(home.scale) {
        level if level != 0 && scene.strokes => {
            load_scene(scene.name, &text, scene.home, level).unwrap()
        }
        _ => first,
    };
    Some((loaded, home))
}

/// The fills of `scene` without a `QuadTo` or a `CubicTo`: the
/// definition of design/027's "Terms", written here on its own.
pub fn without_curves(scene: &DemoScene) -> BTreeSet<FillId> {
    let mut out = BTreeSet::new();
    for (&id, fill) in &scene.desc.fills {
        let mut curves = 0;
        for c in &fill.path.commands {
            match c {
                PathCommand::QuadTo(..) | PathCommand::CubicTo(..) => curves += 1,
                PathCommand::MoveTo(_) | PathCommand::LineTo(_) | PathCommand::Close => {}
            }
        }
        if curves == 0 {
            out.insert(id);
        }
    }
    out
}

/// A stage under `Second` at `kept` levels kept.
pub fn second(kind: RendererKind, kept: u8) -> Stage {
    let mut stage = Stage::with_preparation(kind, Preparation::Second).expect("a stage");
    stage.set_levels_kept(kept);
    stage
}

/// What a script does next.
#[derive(Clone, Copy, Debug)]
pub enum Step {
    /// Both stages draw the view.
    Draw(View),
    /// Both stages refuse the view, with one message.
    Fail(View),
    /// The stage under test gets the setting; the other never does.
    Share(Option<u64>),
    /// Both stages are cleared.
    Clear,
    /// Both stages switch to a new renderer of their kind.
    Switch,
}

/// A frame on a stage.
pub struct Shot {
    pub bytes: Vec<u8>,
    pub built: Built,
    pub second: SecondBuilt,
}

/// `view` on `stage`, on the scene's background: on `metal` built,
/// rendered in place and read back, on `cpu` and `simd` drawn into a
/// target; its stale rasters released.
pub fn draw(
    stage: &mut Stage,
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
) -> Result<Shot, String> {
    let (bytes, built) = if stage.kind() == RendererKind::Metal {
        let built = stage.build(scene, view, size, scene.background)?;
        let DemoRenderer::Metal(m) = stage.renderer() else {
            unreachable!("a metal stage");
        };
        let token = m
            .render_in_place(&built.frame, TileSize::T16, &built.frame.damage)
            .map_err(|e| format!("render: {e:?}"))?;
        let bytes = token.pixels();
        drop(token);
        stage.release(&built.stale)?;
        (bytes, built)
    } else {
        let mut target = Target::new(size);
        let built = stage.draw_into(scene, view, scene.background, TileSize::T16, &mut target)?;
        (target.into_bytes(), built)
    };
    let second = stage.second().ok_or("no second()")?;
    Ok(Shot {
        bytes,
        built,
        second,
    })
}

/// The `flat_bytes` of every flat `stage`'s renderer holds, ascending:
/// ids are issued 0, 1, 2, ... and never reused, and `issued` is at least
/// how many this renderer issued.
pub fn renderer_flats(stage: &mut Stage, issued: usize) -> Vec<u64> {
    let r: &dyn FlatRenderer = match stage.renderer() {
        DemoRenderer::Cpu(r) => r,
        DemoRenderer::Simd(r) => r,
        DemoRenderer::Metal(r) => &**r,
    };
    let mut held: Vec<u64> = (0..issued as u32)
        .filter_map(|i| r.flat_bytes(FlatId(i)).ok())
        .collect();
    held.sort_unstable();
    held
}

/// The rasters `built`'s frame names, each once, its instances' first.
fn named(built: &Built) -> Vec<RasterId> {
    let mut seen = BTreeSet::new();
    let clips = built.frame.groups.iter().filter_map(|g| g.clip);
    built
        .frame
        .instances
        .iter()
        .map(|i| i.raster)
        .chain(clips.map(|c| c.raster))
        .filter(|&r| seen.insert(r))
        .collect()
}

/// A frame of the stage under test, to compare one renderer with
/// another: the FNV-1a hash of its bytes, its counts, and the shared
/// flats held after it.
pub type Seen = (u64, SecondBuilt, usize);

/// Plays `steps` on two stages of `kind` at `kept` levels kept, one
/// starting with the setting `cap` and one that never has it, on `size`.
/// At every frame the two agree on
///
/// - the frame's bytes;
/// - every raster the frame names (every `stride`-th of them), value for
///   value;
/// - the frame, and [`Built`]'s other fields;
/// - [`SecondBuilt`] but for its four flat counts: the level, the fills
///   placed, their segments, the fills refused;
///
/// and each stage's renderer holds exactly the flats its counts say.
/// Returns the frames of the stage under test.
///
/// Going off retires the shared flats, and a move frame makes no layer
/// call: until the next full pass the renderer holds more than the
/// counts say, which is not checked.
pub fn run_pair(
    what: &str,
    kind: RendererKind,
    scene: &DemoScene,
    size: SurfaceSize,
    (kept, cap): (u8, Option<u64>),
    steps: &[Step],
    stride: usize,
) -> Vec<Seen> {
    let mut on = second(kind, kept);
    let mut off = second(kind, kept);
    if cap.is_some() {
        on.set_shared_levels(cap);
    }
    let mut seen = Vec::new();
    let mut last: Option<View> = None;
    let mut unreleased = false;
    let (mut on_issued, mut off_issued) = (0, 0);
    for (i, step) in steps.iter().enumerate() {
        let what = format!("{what}, {kind:?}, levels kept {kept}, cap {cap:?}, step {i}");
        match *step {
            Step::Share(cap) => {
                unreleased |= on.shared_levels().is_some() && cap.is_none();
                on.set_shared_levels(cap);
                assert_eq!(on.shared_levels(), cap, "{what}");
            }
            Step::Clear => {
                let before = on.shared_levels();
                on.clear().unwrap();
                off.clear().unwrap();
                assert_eq!(
                    on.shared_levels(),
                    before,
                    "{what}: clear keeps the setting"
                );
                assert_eq!(on.flats_shared(), 0, "{what}: cleared");
                assert!(renderer_flats(&mut on, on_issued).is_empty(), "{what}");
                last = None;
                unreleased = false;
            }
            Step::Switch => {
                let before = on.shared_levels();
                on.switch(kind).unwrap();
                off.switch(kind).unwrap();
                assert_eq!(on.shared_levels(), before, "{what}: a switch keeps it");
                assert_eq!(on.flats_shared(), 0, "{what}: switched");
                (on_issued, off_issued) = (0, 0);
                last = None;
                unreleased = false;
            }
            Step::Fail(view) => {
                let e = draw(&mut on, scene, &view, size).err();
                let f = draw(&mut off, scene, &view, size).err();
                assert!(e.is_some(), "{what}: drawn");
                assert_eq!(e, f, "{what}: the error");
                last = None;
            }
            Step::Draw(view) => {
                let a = draw(&mut on, scene, &view, size)
                    .unwrap_or_else(|e| panic!("{what}: with the setting: {e}"));
                let b = draw(&mut off, scene, &view, size)
                    .unwrap_or_else(|e| panic!("{what}: without: {e}"));
                compare(&what, (&mut on, &a), (&mut off, &b), stride);
                assert_eq!(off.flats_shared(), 0, "{what}: the stage without shares");

                on_issued += a.second.uploaded;
                off_issued += b.second.uploaded;
                let moved = frame_kind(last.as_ref(), &view) == FrameKind::Move;
                if !(moved && unreleased) {
                    check_flats(&what, &mut on, &a.second, on_issued);
                    unreleased = false;
                }
                check_flats(&what, &mut off, &b.second, off_issued);
                last = Some(view);
                seen.push((fnv1a64(&a.bytes), a.second, on.flats_shared()));
            }
        }
    }
    for stage in [&mut on, &mut off] {
        if let DemoRenderer::Metal(m) = stage.renderer() {
            m.flush();
            assert_eq!(m.bound_overflows(), 0, "{what}: bound_overflows");
        }
    }
    seen
}

/// The two stages' frames agree, as [`run_pair`] says.
fn compare(what: &str, (on, a): (&mut Stage, &Shot), (off, b): (&mut Stage, &Shot), stride: usize) {
    let less = |s: &SecondBuilt| (s.level, s.placed, s.placed_segments, s.refused);
    assert_eq!(less(&a.second), less(&b.second), "{what}: second()");
    let counts = |b: &Built| {
        let mut stale = b.stale.clone();
        stale.sort();
        (
            [b.prepared, b.segments, b.culled, b.clipped, b.shortened],
            stale,
            b.reguarded,
        )
    };
    assert_eq!(counts(&a.built), counts(&b.built), "{what}: Built");
    assert!(a.built.frame == b.built.frame, "{what}: the frames differ");
    let (ra, rb) = (named(&a.built), named(&b.built));
    assert_eq!(ra.len(), rb.len(), "{what}: rasters named");
    for (&x, &y) in ra.iter().zip(&rb).step_by(stride) {
        let x = on.renderer().renderer().raster_value(x).unwrap();
        let y = off.renderer().renderer().raster_value(y).unwrap();
        assert!(x == y, "{what}: a raster differs");
    }
    if a.bytes != b.bytes {
        let n = a
            .bytes
            .chunks(4)
            .zip(b.bytes.chunks(4))
            .filter(|(p, q)| p != q)
            .count();
        panic!("{what}: {n} pixels differ");
    }
}

/// `stage`'s renderer holds as many flats, of as many bytes, as `s` says.
fn check_flats(what: &str, stage: &mut Stage, s: &SecondBuilt, issued: usize) {
    let held = renderer_flats(stage, issued);
    assert_eq!(
        (held.len(), held.iter().sum::<u64>()),
        (s.flats_held, s.flat_bytes_held),
        "{what}: the renderer's flats against the counts"
    );
}

/// The view of `scale` with translation `t`.
pub fn at(scale: f64, t: [f64; 2]) -> View {
    View::new(scale, 0.0, t).unwrap()
}

/// `view` panned by `d` whole pixels: a move.
pub fn moved(mut view: View, d: [i64; 2]) -> View {
    assert!(view.pan_whole(d));
    view
}

/// `view` panned by `d`, with a fraction: every phase changes, the level
/// does not.
pub fn panned(mut view: View, d: [f64; 2]) -> View {
    assert!(view.pan_by(d));
    view
}

/// The snippet's sequence: ‖L‖_F = √2·scale, so at levels kept 1 the
/// levels are 2, 2, 8 (zoom in), fractional and whole pans and a pan that
/// makes the guard rectangle again at 8, a rotation and a shear, 16, a
/// return to 2, to 8, down to 1, a deep zoom whose large fills are
/// clipped, and 2 again, drawn twice.
pub fn sequence() -> Vec<Step> {
    let near = at(3.0, [-100.0, -60.0]);
    let aside = panned(near, [0.25, -0.5]);
    let over = moved(aside, [40, -30]);
    let far = moved(over, [-300, 0]);
    let mut turned = near;
    assert!(turned.rotate_about(0.4, [160.0, 100.0]));
    let mut sheared = turned;
    assert!(sheared.shear_about(0.3, [120.0, 90.0]));
    let deeper = at(10.0, [-900.0, -500.0]);
    let mut deep = at(1.0, [0.0, 0.0]);
    assert!(deep.zoom_about(240.0, [70.0, 40.0]));
    let home = at(1.0, [0.0, 0.0]);
    [
        home,
        at(1.2, [3.0, 5.5]),
        near,
        aside,
        over,
        far,
        turned,
        sheared,
        deeper,
        panned(deeper, [-0.375, 0.125]),
        home,
        near,
        at(0.5, [20.0, 10.0]),
        deep,
        moved(deep, [9, -7]),
        home,
        home,
    ]
    .map(Step::Draw)
    .to_vec()
}

/// The setting changed between frames, starting without it: on, then an
/// unchanged view, a move, a fractional pan at the same level (its fills
/// now held twice) and crossings; to a cap of 0 before a crossing; off,
/// then a move, a fractional pan and a crossing; on again, across a clear
/// and a switch.
pub fn changes() -> Vec<Step> {
    let home = at(1.0, [0.0, 0.0]);
    let near = at(3.0, [-100.0, -60.0]);
    let aside = panned(home, [0.5, 0.25]);
    let near_aside = panned(near, [-0.25, 0.75]);
    use Step::{Clear, Draw, Share, Switch};
    vec![
        Draw(home),
        Share(Some(NO_CAP)),
        Draw(home),
        Draw(moved(home, [4, -3])),
        Draw(aside),
        Draw(near),
        Draw(home),
        Share(Some(0)),
        Draw(aside),
        Draw(near),
        Draw(home),
        Share(None),
        Draw(moved(home, [-5, 2])),
        Draw(aside),
        Draw(near),
        Share(Some(NO_CAP)),
        Draw(near_aside),
        Share(None),
        Share(Some(NO_CAP)),
        Draw(near),
        Draw(home),
        Clear,
        Draw(home),
        Draw(near),
        Switch,
        Draw(near),
        Draw(home),
        Draw(near),
    ]
}

/// The multi-app scene's sequence: pans and zooms, a rotation, which a
/// multi-app scene refuses, between two crossings.
pub fn windows() -> Vec<Step> {
    let home = at(1.0, [0.0, 0.0]);
    let mut near = home;
    assert!(near.zoom_about(2.7, [213.3, 187.9]));
    let mut turned = near;
    assert!(turned.rotate_about(0.01, [320.0, 200.0]));
    use Step::{Draw, Fail};
    vec![
        Draw(home),
        Draw(near),
        Draw(moved(near, [-37, 21])),
        Fail(turned),
        Draw(panned(near, [0.25, 0.5])),
        Draw(home),
        Draw(near),
    ]
}

/// A bench scene's sequence on a surface of `size`: home (A), the
/// crossing's second view (B, 4 times home), A again, a fractional pan of
/// it, B again.
pub fn crossings(home: View, size: SurfaceSize) -> Vec<Step> {
    let [a, b] = crossing_views(home, (size.width, size.height)).unwrap();
    [a, b, a, panned(a, [0.5, -0.25]), b]
        .map(Step::Draw)
        .to_vec()
}
