// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo's second step through its frames (design/013, "Renderers and
//! presentation", "Clips", Testing plan's frames bullet), macOS only.
//!
//! - Frames equal to `cpu` byte for byte (R46): a snippet scene of fills,
//!   strokes and an opacity group, written here, under the identity, a
//!   zoom of 1.7, a rotation of 30°, a shear of 0.3 and a fractional
//!   translation, drawn by `simd`; each multi-app scene zoomed, on
//!   `simd`; frames at sizes other than the default 1280 × 800.
//! - A renderer switch drops the old renderer with its rasters: the next
//!   frame prepares every fill again (a full redraw) and equals `cpu`; a
//!   scene switch likewise.
//! - The same on `metal` (render in place), only with
//!   `SPINEXT_REQUIRE_METAL=1` (otherwise a skip line and a pass; with it
//!   a Metal device is required).
//!
//! Every frame here is the demo's own, [`Stage::build`] (guarded:
//! culling and clipping against G), as the window draws it.

#![cfg(target_os = "macos")]

use spinext_core::{Color, SurfaceSize, Target, TileSize};
use spinext_timing::demo::frame::{
    Built, DemoRenderer, DemoScene, Stage, load_scene, multiapp_scene,
};
use spinext_timing::demo::scenes::{Home, MultiAppKind};
use spinext_timing::demo::view::{FrameKind, RendererKind, View, frame_kind};

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";

/// Fills, a filled and stroked cubic, an opacity group holding a fill
/// with `fill-opacity` and a stroke with round caps and joins, an open
/// polyline stroke with miter joins, an even-odd ring, a
/// quadratic.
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

fn snippet() -> DemoScene {
    load_scene("snippet", SNIPPET, Home::SceneSize, 1).unwrap()
}

/// The identity, a zoom of 1.7 about a point, a rotation of 30° about
/// the centre of a 240 × 180 surface, a shear of 0.3 about that centre,
/// a fractional translation, and all of them at once.
fn views() -> Vec<(&'static str, View)> {
    let id = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
    let mut zoom = id;
    assert!(zoom.zoom_about(1.7, [51.3, 33.9]));
    let mut rot = View::new(1.3, 0.0, [30.0, 12.0]).unwrap();
    assert!(rot.rotate_about(30f64.to_radians(), [120.0, 90.0]));
    let mut shear = View::new(1.2, 0.0, [10.0, 20.0]).unwrap();
    assert!(shear.shear_about(0.3, [120.0, 90.0]));
    assert_eq!(shear.shear, 0.3);
    let frac = View::new(1.0, 0.0, [17.3125, 9.61]).unwrap();
    let mut all = View::new(1.4, 0.0, [15.7, 8.2]).unwrap();
    assert!(all.rotate_about(-20f64.to_radians(), [120.0, 90.0]));
    assert!(all.shear_about(-0.45, [120.0, 90.0]));
    vec![
        ("identity", id),
        ("zoom 1.7", zoom),
        ("rotation 30", rot),
        ("shear 0.3", shear),
        ("fractional translation", frac),
        ("all", all),
    ]
}

const SIZE: SurfaceSize = SurfaceSize::new(240, 180);

/// `view` on `stage` (`cpu` or `simd`) into a fresh target of `size`.
fn staged(
    stage: &mut Stage,
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
) -> (Vec<u8>, Built) {
    let mut target = Target::new(size);
    let built = stage
        .draw_into(scene, view, Color::WHITE, TileSize::T16, &mut target)
        .unwrap();
    (target.into_bytes(), built)
}

/// `view` on a `metal` stage, rendered in place; the stale rasters
/// released after.
fn metal_staged(
    stage: &mut Stage,
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
) -> (Vec<u8>, Built) {
    let built = stage.build(scene, view, size, Color::WHITE).unwrap();
    let DemoRenderer::Metal(m) = stage.renderer() else {
        panic!("a metal stage");
    };
    let token = m
        .render_in_place(&built.frame, TileSize::T16, &built.frame.damage)
        .unwrap();
    let pixels = token.pixels();
    drop(token);
    stage.release(&built.stale).unwrap();
    (pixels, built)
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
        let i = got.iter().zip(want).position(|(a, b)| a != b).unwrap() / 4;
        panic!(
            "{what}: differs from cpu at {n} pixels, first ({}, {})",
            i as u32 % size.width,
            i as u32 / size.width
        );
    }
}

/// How many pixels are not the white background.
fn drawn(bytes: &[u8]) -> usize {
    bytes
        .chunks(4)
        .filter(|p| *p != [255, 255, 255, 255])
        .count()
}

/// The snippet on `simd` equals `cpu` byte for byte under each view, and
/// after a whole-pixel pan of each (a move: nothing prepared).
#[test]
fn simd_snippet_frames_equal_cpu() {
    let scene = snippet();
    let mut cpu = Stage::new(RendererKind::Cpu).unwrap();
    let mut simd = Stage::new(RendererKind::Simd).unwrap();
    for (name, view) in views() {
        let mut panned = view;
        assert!(panned.pan_whole([-6, 5]));
        assert_eq!(frame_kind(Some(&view), &panned), FrameKind::Move);
        for (what, v) in [("", view), (" panned", panned)] {
            let (want, wb) = staged(&mut cpu, &scene, &v, SIZE);
            assert!(drawn(&want) > 3000, "{name}{what}: too little drawn");
            let (got, gb) = staged(&mut simd, &scene, &v, SIZE);
            same(&got, &want, SIZE, &format!("simd {name}{what}"));
            assert_eq!(gb.prepared, wb.prepared, "{name}{what}");
            if what.is_empty() {
                assert!(gb.prepared > 0, "{name}");
            } else {
                assert_eq!(gb.prepared, 0, "{name}{what}: a move prepares nothing");
            }
        }
    }
}

/// The multi-app scenes' views: a zoom of 1.7 about a point, the same
/// panned by whole pixels, a zoom of 0.8 with a fractional translation.
fn multiapp_views(size: SurfaceSize) -> Vec<(&'static str, View)> {
    let id = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
    let mut zoom = id;
    assert!(zoom.zoom_about(
        1.7,
        [f64::from(size.width) * 0.37, f64::from(size.height) * 0.61]
    ));
    let mut panned = zoom;
    assert!(panned.pan_whole([23, -41]));
    let mut out = id;
    assert!(out.zoom_about(
        0.8,
        [f64::from(size.width) / 2.0, f64::from(size.height) / 2.0]
    ));
    assert!(out.pan_by([0.375, -0.2]));
    vec![
        ("zoom 1.7", zoom),
        ("zoom 1.7 panned", panned),
        ("zoom 0.8 fractional", out),
    ]
}

const MULTI_KINDS: [(&str, MultiAppKind); 3] = [
    ("glyph", MultiAppKind::Glyph),
    ("line", MultiAppKind::Line),
    ("paragraph", MultiAppKind::Paragraph),
];

/// A multi-app surface other than the default.
const MULTI: SurfaceSize = SurfaceSize::new(800, 600);

/// Each multi-app scene zoomed: `simd` equal to `cpu` byte for byte.
#[test]
fn simd_multiapp_zoomed_equal_cpu() {
    for (name, kind) in MULTI_KINDS {
        let scene = multiapp_scene(name, kind, MULTI).unwrap();
        let mut cpu = Stage::new(RendererKind::Cpu).unwrap();
        let mut simd = Stage::new(RendererKind::Simd).unwrap();
        for (what, v) in multiapp_views(MULTI) {
            let (want, _) = staged(&mut cpu, &scene, &v, MULTI);
            assert!(drawn(&want) > 10_000, "{name} {what}: too little drawn");
            let (got, _) = staged(&mut simd, &scene, &v, MULTI);
            same(&got, &want, MULTI, &format!("simd {name} {what}"));
        }
    }
}

/// Sizes other than the default, odd ones included: the snippet zoomed
/// and rotated on `simd` equals `cpu`.
#[test]
fn simd_frames_at_other_sizes_equal_cpu() {
    let scene = snippet();
    for size in [
        SurfaceSize::new(517, 263),
        SurfaceSize::new(256, 256),
        SurfaceSize::new(301, 449),
    ] {
        let mut v = View::new(2.3, 0.0, [11.0, -4.0]).unwrap();
        assert!(v.rotate_about(
            -12f64.to_radians(),
            [f64::from(size.width) / 2.0, f64::from(size.height) / 2.0]
        ));
        let mut cpu = Stage::new(RendererKind::Cpu).unwrap();
        let mut simd = Stage::new(RendererKind::Simd).unwrap();
        let (want, _) = staged(&mut cpu, &scene, &v, size);
        assert_eq!(want.len(), 4 * (size.width * size.height) as usize);
        assert!(drawn(&want) > 3000, "{size:?}");
        let (got, _) = staged(&mut simd, &scene, &v, size);
        same(&got, &want, size, &format!("simd at {size:?}"));
    }
}

/// A renderer switch drops the old renderer's rasters: the cache is
/// empty after it, and the next frame (a full redraw) prepares every fill
/// again and draws `cpu`'s bytes; the same after a switch to the same
/// kind. A scene switch (`clear`) empties it too, and the new scene's
/// first frame prepares all its fills, as a fresh stage does.
#[test]
fn a_renderer_switch_is_a_full_redraw() {
    let scene = snippet();
    let n = scene.desc.fills.len();
    let (name, v) = views().swap_remove(1);
    assert_eq!(name, "zoom 1.7");
    let mut reference = Stage::new(RendererKind::Cpu).unwrap();
    let (want, first) = staged(&mut reference, &scene, &v, SIZE);
    assert_eq!(first.prepared, n);
    assert_eq!(frame_kind(None, &v), FrameKind::FullRedraw);

    let mut stage = Stage::new(RendererKind::Cpu).unwrap();
    let (_, b) = staged(&mut stage, &scene, &v, SIZE);
    assert_eq!(b.prepared, n);
    let (_, b) = staged(&mut stage, &scene, &v, SIZE);
    assert_eq!(b.prepared, 0, "the same view again prepares nothing");
    assert_eq!(stage.cache().len(), n);
    for kind in [
        RendererKind::Simd,
        RendererKind::Simd,
        RendererKind::Cpu,
        RendererKind::Simd,
    ] {
        stage.switch(kind).unwrap();
        assert_eq!(stage.kind(), kind);
        assert!(stage.cache().is_empty(), "{kind:?}: rasters kept");
        assert!(stage.cache().guard().is_none(), "{kind:?}");
        let (got, b) = staged(&mut stage, &scene, &v, SIZE);
        assert_eq!(b.prepared, n, "{kind:?}: not every fill prepared again");
        assert!(
            b.stale.is_empty(),
            "{kind:?}: an old raster released on the new renderer"
        );
        same(&got, &want, SIZE, &format!("after a switch to {kind:?}"));
    }
    // A scene switch: the other scene's fills, all prepared.
    let other = multiapp_scene("line", MultiAppKind::Line, SIZE).unwrap();
    stage.clear().unwrap();
    assert!(stage.cache().is_empty());
    let id = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
    let (got, b) = staged(&mut stage, &other, &id, SIZE);
    let mut distinct: std::collections::BTreeSet<u32> = other
        .desc
        .frame
        .instances
        .iter()
        .map(|i| i.fill.0)
        .collect();
    distinct.extend(
        other
            .desc
            .frame
            .groups
            .iter()
            .filter_map(|g| g.clip.map(|c| c.raster.0)),
    );
    // Every fill at least once (a fill drawn at two phases has a raster
    // for each), and as many as a fresh stage prepares.
    assert!(
        b.prepared >= distinct.len(),
        "{} {}",
        b.prepared,
        distinct.len()
    );
    let mut fresh = Stage::new(RendererKind::Cpu).unwrap();
    let (want, fb) = staged(&mut fresh, &other, &id, SIZE);
    assert_eq!(b.prepared, fb.prepared);
    same(&got, &want, SIZE, "after a scene switch");
}

/// On `metal`: the snippet under each view and after a whole-pixel pan;
/// each multi-app scene zoomed; the snippet at another size; and a
/// switch from `cpu` to `metal` and back, each a full redraw. All equal
/// to `cpu` byte for byte. GPU: only with `SPINEXT_REQUIRE_METAL=1`.
#[test]
fn gpu_frames_equal_cpu() {
    if std::env::var(REQUIRE_VAR).map_or(true, |v| v != "1") {
        eprintln!("SKIPPED: gpu_frames_equal_cpu: set {REQUIRE_VAR}=1 to run it");
        return;
    }
    let scene = snippet();
    let mut cpu = Stage::new(RendererKind::Cpu).unwrap();
    let mut metal = Stage::new(RendererKind::Metal)
        .expect("a Metal device, which SPINEXT_REQUIRE_METAL=1 requires");
    for (name, view) in views() {
        let mut panned = view;
        assert!(panned.pan_whole([4, -7]));
        for (what, v) in [("", view), (" panned", panned)] {
            let (want, wb) = staged(&mut cpu, &scene, &v, SIZE);
            let (got, gb) = metal_staged(&mut metal, &scene, &v, SIZE);
            same(&got, &want, SIZE, &format!("metal {name}{what}"));
            assert_eq!(gb.prepared, wb.prepared, "{name}{what}");
        }
    }
    for (name, kind) in MULTI_KINDS {
        let scene = multiapp_scene(name, kind, MULTI).unwrap();
        let mut cpu = Stage::new(RendererKind::Cpu).unwrap();
        metal.clear().unwrap();
        for (what, v) in multiapp_views(MULTI) {
            let (want, _) = staged(&mut cpu, &scene, &v, MULTI);
            let (got, _) = metal_staged(&mut metal, &scene, &v, MULTI);
            same(&got, &want, MULTI, &format!("metal {name} {what}"));
        }
    }
    metal.clear().unwrap();
    let size = SurfaceSize::new(517, 263);
    let mut v = View::new(2.3, 0.0, [11.0, -4.0]).unwrap();
    assert!(v.rotate_about(-12f64.to_radians(), [258.5, 131.5]));
    let mut cpu = Stage::new(RendererKind::Cpu).unwrap();
    let (want, _) = staged(&mut cpu, &scene, &v, size);
    let (got, _) = metal_staged(&mut metal, &scene, &v, size);
    same(&got, &want, size, "metal at 517 x 263");

    // Switches: cpu → metal → cpu → metal, each a full redraw.
    let n = scene.desc.fills.len();
    let (_, v) = views().swap_remove(3);
    let (want, _) = staged(&mut cpu, &scene, &v, SIZE);
    let mut stage = Stage::new(RendererKind::Cpu).unwrap();
    staged(&mut stage, &scene, &v, SIZE);
    for kind in [RendererKind::Metal, RendererKind::Cpu, RendererKind::Metal] {
        stage.switch(kind).unwrap();
        assert!(stage.cache().is_empty(), "{kind:?}: rasters kept");
        let (got, b) = if kind == RendererKind::Metal {
            metal_staged(&mut stage, &scene, &v, SIZE)
        } else {
            staged(&mut stage, &scene, &v, SIZE)
        };
        assert_eq!(b.prepared, n, "{kind:?}");
        same(&got, &want, SIZE, &format!("after a switch to {kind:?}"));
    }
}
