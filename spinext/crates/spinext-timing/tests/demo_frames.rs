// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The demo's frame builder (design/013, "From a view to a frame",
//! Testing plan's frames bullet), macOS only.
//!
//! On `cpu`, by hand: a rectangle with whole-pixel edges drawn under the
//! identity, a zoom of 2, a 90° rotation and a half-pixel translation
//! covers exactly the pixels its corners, mapped by L·p + t, say; a
//! whole-pixel pan prepares nothing and changes only offsets; a zoom
//! prepares every fill again.
//!
//! On the GPU (only with `SPINEXT_REQUIRE_METAL=1`, otherwise a skip line
//! and a pass; with it a Metal device is required): a snippet scene of
//! fills, strokes and an opacity group through the frame builder under
//! the identity, a zoom of 1.7, a rotation of 30° and a fractional
//! translation, `metal` equal to `cpu` byte for byte.

#![cfg(target_os = "macos")]

use spinext_core::{Color, Renderer, SurfaceSize, Target, TileSize};
use spinext_cpu::CpuRenderer;
use spinext_timing::demo::frame::{Built, DemoScene, RasterCache, build_frame, load_scene};
use spinext_timing::demo::scenes::Home;
use spinext_timing::demo::view::View;

const REQUIRE_VAR: &str = "SPINEXT_REQUIRE_METAL";

/// One rectangle, (8, 8) to (24, 16), opaque red, and one at half
/// opacity by `opacity`, (40, 24) to (48, 32).
const RECTS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="40">
  <rect x="8" y="8" width="16" height="8" fill="#ff0000"/>
  <rect x="40" y="24" width="8" height="8" fill="#0000ff" opacity="0.5"/>
</svg>"##;

const RECT_SIZE: SurfaceSize = SurfaceSize::new(64, 40);

fn cpu_frame(
    r: &mut CpuRenderer,
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    cache: &mut RasterCache,
) -> (Vec<u8>, Built) {
    let built = build_frame(scene, view, size, Color::TRANSPARENT, r, cache).unwrap();
    let mut target = Target::new(size);
    r.render(&built.frame, TileSize::T16, &mut target).unwrap();
    for id in &built.stale {
        r.release(*id).unwrap();
    }
    (target.into_bytes(), built)
}

fn alpha(bytes: &[u8], size: SurfaceSize, x: u32, y: u32) -> u8 {
    bytes[4 * (y * size.width + x) as usize + 3]
}

/// Checks every pixel's alpha against `want(x, y)`.
fn check(
    bytes: &[u8],
    size: SurfaceSize,
    name: &str,
    want: impl Fn(u32, u32) -> std::ops::RangeInclusive<u8>,
) {
    for y in 0..size.height {
        for x in 0..size.width {
            let a = alpha(bytes, size, x, y);
            let w = want(x, y);
            assert!(
                w.contains(&a),
                "{name}: alpha {a} at ({x}, {y}), want {w:?}"
            );
        }
    }
}

fn inside(x: u32, y: u32, r: [u32; 4]) -> bool {
    x >= r[0] && x < r[2] && y >= r[1] && y < r[3]
}

/// The rectangles under views worked by hand: each covers the pixels
/// its mapped corners bound, the opaque one fully (255), the other at
/// half opacity (127 or 128), the rest empty.
#[test]
fn rectangles_by_hand() {
    let scene = load_scene("rects", RECTS, Home::SceneSize, 0).unwrap();
    assert_eq!(scene.home, [0.0, 0.0, 64.0, 40.0]);
    let mut r = CpuRenderer::new();
    let mut cache = RasterCache::new();
    let half = 127..=128;
    // Identity: as written.
    let id = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
    let (b, _) = cpu_frame(&mut r, &scene, &id, RECT_SIZE, &mut cache);
    check(&b, RECT_SIZE, "identity", |x, y| {
        if inside(x, y, [8, 8, 24, 16]) {
            255..=255
        } else if inside(x, y, [40, 24, 48, 32]) {
            half.clone()
        } else {
            0..=0
        }
    });
    // Zoom 2 about the origin, t = (−10, −14): (8, 8)-(24, 16) maps to
    // (6, 2)-(38, 18); (40, 24)-(48, 32) to (70, 34)-(86, 50), off the
    // surface.
    let z = View::new(2.0, 0.0, [-10.0, -14.0]).unwrap();
    let (b, _) = cpu_frame(&mut r, &scene, &z, RECT_SIZE, &mut cache);
    check(&b, RECT_SIZE, "zoom 2", |x, y| {
        if inside(x, y, [6, 2, 38, 18]) {
            255..=255
        } else {
            0..=0
        }
    });
    // θ = π/2 (clockwise on the screen), t = (40, 0): (x, y) maps to
    // (40 − y, x), so (8..24, 8..16) covers x 24..32, y 8..24, and
    // (40..48, 24..32) covers x 8..16, y 40..48, off the surface.
    let rot = View::new(1.0, std::f64::consts::FRAC_PI_2, [40.0, 0.0]).unwrap();
    let (b, _) = cpu_frame(&mut r, &scene, &rot, RECT_SIZE, &mut cache);
    check(&b, RECT_SIZE, "rotation 90", |x, y| {
        if inside(x, y, [24, 8, 32, 24]) {
            255..=255
        } else {
            0..=0
        }
    });
    // Half a pixel right: columns 8 and 24 half covered, 9..24 full.
    let h = View::new(1.0, 0.0, [0.5, 0.0]).unwrap();
    let (b, _) = cpu_frame(&mut r, &scene, &h, RECT_SIZE, &mut cache);
    check(&b, RECT_SIZE, "half pixel", |x, y| {
        if (8..16).contains(&y) && (x == 8 || x == 24) {
            half.clone()
        } else if inside(x, y, [9, 8, 24, 16]) {
            255..=255
        } else if (24..32).contains(&y) && (x == 40 || x == 48) {
            // Half coverage at half opacity: 64 of 255.
            63..=65
        } else if inside(x, y, [41, 24, 48, 32]) {
            half.clone()
        } else {
            0..=0
        }
    });
}

/// A whole-pixel pan prepares nothing, keeps every raster, and changes
/// only the instances' offsets, by the pan; a fractional pan and a zoom
/// prepare every fill again and release the old rasters.
#[test]
fn a_whole_pixel_pan_changes_only_offsets() {
    let scene = load_scene("snippet", SNIPPET, Home::SceneSize, 1).unwrap();
    let n = scene.desc.fills.len();
    let mut r = CpuRenderer::new();
    for (name, view) in views(&scene) {
        let mut cache = RasterCache::new();
        let (_, first) = cpu_frame(&mut r, &scene, &view, SIZE, &mut cache);
        assert_eq!(first.prepared, n, "{name}");
        let mut moved = view;
        assert!(moved.pan_whole([5, -9]));
        let (_, second) = cpu_frame(&mut r, &scene, &moved, SIZE, &mut cache);
        assert_eq!((second.prepared, second.stale.len()), (0, 0), "{name}");
        let (a, b) = (&first.frame, &second.frame);
        assert_eq!(a.instances.len(), b.instances.len());
        for (p, q) in a.instances.iter().zip(&b.instances) {
            assert_eq!(p.raster, q.raster, "{name}");
            assert_eq!((q.dx - p.dx, q.dy - p.dy), (5, -9), "{name}");
            assert_eq!((p.color, p.opacity, p.group), (q.color, q.opacity, q.group));
        }
        assert_eq!(a.groups, b.groups);
        let t = view.translation();
        let frac = View::new(view.scale, view.angle, [t[0] + 0.25, t[1]]).unwrap();
        let (_, third) = cpu_frame(&mut r, &scene, &frac, SIZE, &mut cache);
        assert_eq!((third.prepared, third.stale.len()), (n, n), "{name}");
        let mut zoomed = frac;
        zoomed.zoom_about(1.25, [10.0, 10.0]);
        let (_, fourth) = cpu_frame(&mut r, &scene, &zoomed, SIZE, &mut cache);
        assert_eq!((fourth.prepared, fourth.stale.len()), (n, n), "{name}");
        for id in cache.take_all() {
            r.release(id).unwrap();
        }
    }
}

/// A snippet of fills, a fill with a stroke, a stroke with a round cap
/// in an opacity group, an arc's stroke, an even-odd ring.
const SNIPPET: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 120 90">
  <rect x="6" y="7" width="41" height="29" fill="#c03020"/>
  <path d="M 52 12 C 92 2 97 42 62 47 Z" fill="#2050c0" stroke="#101010" stroke-width="2.5" stroke-linejoin="round"/>
  <g opacity="0.6">
    <circle cx="31" cy="57" r="17" fill="#20a040" fill-opacity="0.8"/>
    <path d="M 9 72 L 92 61" stroke="#804000" stroke-width="3" stroke-linecap="round"/>
  </g>
  <path d="M 62 72 A 15 8 30 1 1 87 74" fill="none" stroke="#6000a0" stroke-width="1.5" stroke-linecap="square"/>
  <path d="M 100 20 h 15 v 50 h -15 Z M 104 30 h 7 v 30 h -7 Z" fill="#e0a000" fill-rule="evenodd"/>
</svg>"##;

const SIZE: SurfaceSize = SurfaceSize::new(256, 192);

/// The identity, a zoom of 1.7 about a point, a rotation of 30° about the
/// surface's centre, a fractional translation.
fn views(_scene: &DemoScene) -> Vec<(&'static str, View)> {
    let id = View::new(1.0, 0.0, [0.0, 0.0]).unwrap();
    let mut zoom = id;
    assert!(zoom.zoom_about(1.7, [37.3, 21.9]));
    let mut rot = View::new(1.6, 0.0, [20.0, 10.0]).unwrap();
    assert!(rot.rotate_about(30f64.to_radians(), [128.0, 96.0]));
    let frac = View::new(1.0, 0.0, [12.3125, 7.79]).unwrap();
    vec![
        ("identity", id),
        ("zoom 1.7", zoom),
        ("rotation 30", rot),
        ("fractional translation", frac),
    ]
}

/// The snippet through the frame builder, `metal` equal to `cpu` byte for
/// byte under each view, and again after a whole-pixel pan (a move frame
/// on both). GPU: only with `SPINEXT_REQUIRE_METAL=1`.
#[test]
fn gpu_snippet_frames_equal_cpu() {
    if std::env::var(REQUIRE_VAR).map_or(true, |v| v != "1") {
        eprintln!("SKIPPED: gpu_snippet_frames_equal_cpu: set {REQUIRE_VAR}=1 to run it");
        return;
    }
    let scene = load_scene("snippet", SNIPPET, Home::SceneSize, 1).unwrap();
    let mut cpu = CpuRenderer::new();
    let mut metal = spinext_metal::renderer::MetalRenderer::new()
        .expect("a Metal device, which SPINEXT_REQUIRE_METAL=1 requires");
    let (mut cpu_cache, mut metal_cache) = (RasterCache::new(), RasterCache::new());
    for (name, view) in views(&scene) {
        let mut panned = view;
        assert!(panned.pan_whole([-3, 4]));
        for (what, v) in [("", view), (" panned", panned)] {
            let build = |r: &mut dyn Renderer, cache: &mut RasterCache| {
                build_frame(&scene, &v, SIZE, Color::WHITE, r, cache).unwrap()
            };
            let want_built = build(&mut cpu, &mut cpu_cache);
            let mut target = Target::new(SIZE);
            cpu.render(&want_built.frame, TileSize::T16, &mut target)
                .unwrap();
            for id in &want_built.stale {
                cpu.release(*id).unwrap();
            }
            let want = target.into_bytes();
            assert!(
                want.chunks(4)
                    .filter(|p| *p != [255, 255, 255, 255])
                    .count()
                    > 1000,
                "{name}{what}: too little drawn"
            );
            let got = build(&mut metal, &mut metal_cache);
            assert_eq!(got.prepared, want_built.prepared, "{name}{what}");
            let token = metal
                .render_in_place(&got.frame, TileSize::T16, &got.frame.damage)
                .unwrap();
            let pixels = token.pixels();
            drop(token);
            for id in &got.stale {
                metal.release(*id).unwrap();
            }
            if pixels != want {
                let n = pixels
                    .chunks(4)
                    .zip(want.chunks(4))
                    .filter(|(a, b)| a != b)
                    .count();
                let i = pixels.iter().zip(&want).position(|(a, b)| a != b).unwrap() / 4;
                panic!(
                    "{name}{what}: metal differs from cpu at {n} pixels, first ({}, {})",
                    i as u32 % SIZE.width,
                    i as u32 / SIZE.width
                );
            }
        }
    }
}
