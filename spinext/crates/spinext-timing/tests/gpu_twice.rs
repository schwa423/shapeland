// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `metal` drawn twice over the same input: each of a scene's views is
//! built and drawn on one renderer from no raster, all rasters released,
//! and built and drawn again. The two frames' pixels are equal to each
//! other and to `simd`'s, and so are some raster values. A kernel whose
//! compiled form is not repeatable fails here on a scene's own mix of
//! segments; small made-up inputs do not show such a fault.
//!
//! The children run under API validation only: shader validation compiles
//! the kernels to other code, which can hide such a fault.
//!
//! `twice/multiapp` needs no file. `twice/tiger` and `twice/paris` read
//! the bench scenes as the `bench` blocks do and are skipped with a line
//! when `SPINEXT_BENCH_SCENES` is not set. Run in release.

#![cfg(target_os = "macos")]

#[path = "../../spinext-metal/tests/harness/mod.rs"]
mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, NO_DEVICE, PASSED, Validation, run_case};
use spinext_core::{RasterValue, SurfaceSize, Target, TileSize};
use spinext_timing::demo::frame::{
    Clips, DemoRenderer, DemoScene, Preparation, Stage, load_scene, multiapp_scene,
};
use spinext_timing::demo::scenes::{self, MultiAppKind, stroke_level};
use spinext_timing::demo::view::{RendererKind, View};
use spinext_timing::workloads::bench::{BENCH_SCENES_VAR, read_bench};

const TIMEOUT: Duration = Duration::from_secs(5 * 60);
const SIZE: (u32, u32) = (2048, 2048);
/// Views a scene; every fourth with raster values, about this many.
const VIEWS: usize = 24;
const VALUES: usize = 40;

/// The home view, then zooms from 1/4 to 32 times it, rotated where the
/// scene `turns` (a multi-app scene refuses rotation) and moved by parts
/// of a pixel.
fn views(home: View, turns: bool) -> Vec<View> {
    (0..VIEWS)
        .map(|i| {
            let mut v = home;
            let part = |k: usize| (i * k % VIEWS) as f64 / VIEWS as f64;
            let c = [2048.0 * part(7), 2048.0 * part(11)];
            if i > 0 {
                assert!(v.zoom_about((7.0 * part(5) - 2.0).exp2(), c));
                assert!(v.rotate_about(
                    if i % 3 == 0 || !turns {
                        0.0
                    } else {
                        6.0 * part(13)
                    },
                    c
                ));
                assert!(v.pan_by([10.0 * part(17), -10.0 * part(19)]));
            }
            v
        })
        .collect()
}

type Drawn = (Vec<u8>, Vec<RasterValue>);

fn draw(s: &mut Stage, scene: &DemoScene, view: &View, values: bool) -> Result<Drawn, String> {
    let size = SurfaceSize::new(SIZE.0, SIZE.1);
    s.clear()?;
    let built = s.build(scene, view, size, scene.background)?;
    let (frame, damage) = (&built.frame, &built.frame.damage);
    let pixels = match s.renderer() {
        DemoRenderer::Metal(r) => {
            let token = r
                .render_in_place(frame, TileSize::T16, damage)
                .map_err(|e| format!("render: {e:?}"))?;
            token.wait();
            token.pixels()
        }
        r => {
            let mut target = Target::new(size);
            r.renderer()
                .render(frame, TileSize::T16, &mut target)
                .map_err(|e| format!("render: {e:?}"))?;
            target.into_bytes()
        }
    };
    let step = frame.instances.len().div_ceil(VALUES).max(1);
    let some = frame.instances.iter().step_by(step).filter(|_| values);
    let values = some
        .map(|i| s.renderer().renderer().raster_value(i.raster))
        .collect::<Result<_, _>>()
        .map_err(|e| format!("raster value: {e:?}"))?;
    s.release(&built.stale)?;
    Ok((pixels, values))
}

fn twice(scene: &DemoScene, preparation: Preparation) {
    let stage = |kind| Stage::with_preparation(kind, preparation).expect("a stage");
    let (mut metal, mut simd) = (stage(RendererKind::Metal), stage(RendererKind::Simd));
    let home = View::home(scene.home, SIZE).expect("a home view");
    for (i, v) in views(home, scene.clips == Clips::Surface)
        .iter()
        .enumerate()
    {
        let one = |s: &mut Stage| {
            objc2::rc::autoreleasepool(|_| draw(s, scene, v, i % 4 == 0)).expect("a frame")
        };
        let (a, b, want) = (one(&mut metal), one(&mut metal), one(&mut simd));
        let unlike = |x: &Drawn, y: &Drawn| {
            let pixels = x.0.as_chunks::<4>().0.iter().zip(y.0.as_chunks::<4>().0);
            let rasters = x.1.iter().zip(&y.1);
            (
                pixels.filter(|(p, q)| p != q).count(),
                rasters.filter(|(p, q)| p != q).count(),
            )
        };
        let what = format!("{}, {preparation:?}, view {i}", scene.name);
        assert_eq!(
            unlike(&a, &b),
            (0, 0),
            "{what}: drawn twice (pixels, rasters)"
        );
        assert_eq!(
            unlike(&a, &want),
            (0, 0),
            "{what}: metal and simd (pixels, rasters)"
        );
    }
    println!(
        "{}, {preparation:?}: {VIEWS} views twice, equal to simd",
        scene.name
    );
}

fn bench_scene(name: &str) -> DemoScene {
    let scene = scenes::find(name).expect("a bench scene");
    let (bytes, _) = read_bench(scene, env::var_os(BENCH_SCENES_VAR).as_deref())
        .unwrap_or_else(|e| panic!("{e}"));
    let text = String::from_utf8(bytes).expect("an SVG file");
    let load = |level| load_scene(name, &text, scene.home, level).unwrap_or_else(|e| panic!("{e}"));
    let first = load(0);
    let home = View::home(first.home, SIZE).expect("a home view");
    match stroke_level(home.scale) {
        level if level != 0 && scene.strokes => load(level),
        _ => first,
    }
}

/// The child: runs the case its environment names, or nothing.
#[test]
fn child() {
    let Ok(case) = env::var(CASE_VAR) else {
        return;
    };
    if spinext_metal::metal::MTLCreateSystemDefaultDevice().is_none() {
        println!("{NO_DEVICE}");
        return;
    }
    let made: Vec<DemoScene> = match case.strip_prefix("twice/").expect("a case") {
        "multiapp" => [MultiAppKind::Glyph, MultiAppKind::Paragraph]
            .map(|k| {
                multiapp_scene(&format!("{k:?}"), k, SurfaceSize::new(SIZE.0, SIZE.1))
                    .expect("a scene")
            })
            .into(),
        name => vec![bench_scene(name)],
    };
    for scene in &made {
        for p in [Preparation::First, Preparation::Second] {
            twice(scene, p);
        }
    }
    println!("{PASSED}: {case}");
}

fn case(name: &str) {
    run_case(&format!("twice/{name}"), TIMEOUT, Validation::ApiOnly)
        .unwrap_or_else(|e| panic!("{e:?}"));
}

fn with_files(name: &str) {
    if env::var_os(BENCH_SCENES_VAR).is_none() {
        assert!(
            env::var_os("SPINEXT_REQUIRE_BENCH_SCENES").is_none_or(|v| v != "1"),
            "{BENCH_SCENES_VAR} is not set"
        );
        println!("SKIPPED: {name}: {BENCH_SCENES_VAR} is not set");
        return;
    }
    case(name);
}

#[test]
fn multiapp() {
    case("multiapp");
}

#[test]
fn tiger() {
    with_files("tiger");
}

#[test]
fn paris() {
    with_files("paris");
}
