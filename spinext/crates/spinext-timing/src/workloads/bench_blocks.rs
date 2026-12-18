// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `bench` blocks (design/013, step dm4): scripted views of Tiger and
//! Paris-30k through the demo's frame builder, `metal` rendering in
//! place, back to back, offscreen.
//!
//! A unit ([`super::bench::BENCH_UNITS`]) reads its scene's file
//! ([`super::bench::read_bench`]: [`super::bench::BENCH_SCENES_VAR`]
//! first, else the demo's lookup; a missing or altered file stops the
//! unit with the demo's message), loads it as the demo does (strokes at
//! the home view's level), and for each of its kinds
//! ([`super::bench::kinds_of`]) runs two blocks, one on a renderer whose
//! render passes carry stage markers and one without, as the `damage`
//! blocks do. Each block's timed frame is one view change: the view
//! alternates between the kind's two views
//! ([`super::bench::scripted_views`]), and the frame is the demo's on
//! `metal`: [`Stage::build`] (culling, clipping, preparing the fills its
//! rasters lack, `rasterize_all`), `render_in_place` of the whole surface,
//! `wait()`, then the release of the rasters the frame no longer uses.
//!
//! Rows: `frame_wall` and `frame_cpu` (the measuring thread's wall and
//! CPU time over all of it), `prepare_wall` (the wall time of the build
//! and of the release: preparing, clipping, queueing by `rasterize_all`,
//! releasing; not the render call or the wait), and the render's GPU
//! rows as the `damage` blocks give them (with markers `gpu_cb` and the
//! stages, without `gpu_cb_plain`; the command buffer also holds the
//! flush of the fills queued for the frame).
//!
//! Before timing, the block's renderer draws view A, view B and view A
//! again, each frame equal byte for byte to a reference drawn by the
//! same builder: `cpu` for Tiger; `simd` for Paris, since `cpu` takes
//! about 10 s a Paris frame and `simd` equals `cpu` by R46 and its own
//! suites. The second and third frames are the steady alternation (B
//! after A, A after B); their counts are the block's items.

use std::time::Instant;

use objc2::Message;
use spinext_core::{SurfaceSize, Target};
use spinext_metal::renderer::MetalRenderer;
use spinext_metal::renderer::testing::Hooks;

use super::bench::{
    BENCH_SCENES_VAR, BenchKind, bench_block, kinds_of, read_bench, scripted_views, unit_parts,
};
use super::host::{FrameFn, FrameOut, Host, Pace};
use super::stages::{plain_measures, render_measures};
use crate::demo::frame::{Built, DemoRenderer, DemoScene, Stage, load_scene};
use crate::demo::scenes::{self, stroke_level};
use crate::demo::view::{RendererKind, View};

/// The bench scene of `scene` as the demo shows it on a surface of
/// `size`, from its file's `text`: loaded, its strokes outlined at the
/// home view's level (a scene without strokes is loaded once), with its
/// home view.
pub(super) fn bench_scene(
    scene: &scenes::BenchScene,
    text: &str,
    size: (u32, u32),
) -> Result<(DemoScene, View), String> {
    let first = load_scene(scene.name, text, scene.home, 0)?;
    let home = View::home(first.home, size).ok_or("the scene's home rectangle is empty")?;
    let loaded = match stroke_level(home.scale) {
        level if level != 0 && scene.strokes => load_scene(scene.name, text, scene.home, level)?,
        _ => first,
    };
    Ok((loaded, home))
}

/// The metal renderer of a `metal` stage.
fn metal_of(stage: &mut Stage) -> &mut MetalRenderer {
    match stage.renderer() {
        DemoRenderer::Metal(r) => r,
        _ => unreachable!("a bench stage is metal's"),
    }
}

/// One frame of `view` on `stage` (metal): built, rendered in place and
/// waited for, its stale rasters released. Returns what the build did,
/// the pixels when `read`, and the frame's candidates.
fn draw(
    stage: &mut Stage,
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    tile: spinext_core::TileSize,
    read: bool,
) -> Result<(Built, Option<Vec<u8>>, u64), String> {
    let built = stage.build(scene, view, size, scene.background)?;
    let r = metal_of(stage);
    let token = r
        .render_in_place(&built.frame, tile, &built.frame.damage)
        .map_err(|e| format!("render: {e:?}"))?;
    token.wait();
    let pixels = read.then(|| token.pixels());
    drop(token);
    let candidates = r.key_log().candidates;
    stage.release(&built.stale)?;
    Ok((built, pixels, candidates))
}

/// The `bench` unit `unit` (`{scene}-{W}x{H}`): its blocks, as the module
/// says; with [`super::Params::bench_only`], only that kind's block
/// without markers.
pub(super) fn bench_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    let (name, dims) = unit_parts(unit).ok_or_else(|| format!("no bench unit {unit:?}"))?;
    let scene = scenes::find(name).ok_or_else(|| format!("no bench scene {name:?}"))?;
    let var = std::env::var_os(BENCH_SCENES_VAR);
    let (bytes, source) = read_bench(scene, var.as_deref())?;
    let text = String::from_utf8(bytes).map_err(|e| format!("scene {name}: {e}"))?;
    let (demo, home) = bench_scene(scene, &text, dims)?;
    drop(text);
    let size = SurfaceSize::new(dims.0, dims.1);
    let tile = h.tile();
    let samples = h.params.b2b_samples;
    let (reference, reference_note) = if name == "paris" {
        (
            RendererKind::Simd,
            "equal to simd (cpu takes about 10 s a Paris frame; simd equals cpu by R46 and its \
             own suites), views A, B, A",
        )
    } else {
        (RendererKind::Cpu, "equal to cpu, views A, B, A")
    };
    let mut refstage = Stage::new(reference)?;
    for &kind in kinds_of(name) {
        if h.params.bench_only.is_some_and(|k| k != kind) {
            continue;
        }
        let views = scripted_views(kind, home, dims)
            .ok_or_else(|| format!("bench {unit} {}: no second view", kind.name()))?;
        let mut want: Vec<Vec<u8>> = Vec::new();
        for v in &views {
            let mut target = Target::new(size);
            refstage
                .draw_into(&demo, v, demo.background, tile, &mut target)
                .map_err(|e| format!("bench {unit} {} reference: {e}", kind.name()))?;
            want.push(target.into_bytes());
        }
        let variants: &[bool] = if h.params.bench_only.is_some() {
            &[false]
        } else {
            &[true, false]
        };
        for &sampled in variants {
            let block = bench_block(name, dims, kind, sampled);
            bench_block_run(
                h,
                &block,
                (&demo, size, tile, samples),
                (kind, &views, &want),
                sampled,
                (source, reference_note),
            )?;
        }
    }
    Ok(())
}

/// One `bench` block: its renderer, the pixel check on views A, B, A,
/// the items, then the timed frames.
fn bench_block_run(
    h: &mut Host<'_>,
    block: &str,
    (demo, size, tile, samples): (&DemoScene, SurfaceSize, spinext_core::TileSize, usize),
    (kind, views, want): (BenchKind, &[View; 2], &[Vec<u8>]),
    sampled: bool,
    (source, reference_note): (&str, &str),
) -> Result<(), String> {
    let mut stage = Stage::new(RendererKind::Metal).map_err(|e| format!("{block}: {e}"))?;
    metal_of(&mut stage)
        .set_probe(sampled)
        .map_err(|e| format!("{block}: {e}"))?;
    let device = metal_of(&mut stage).device().retain();
    let mut steady: Vec<(Built, u64)> = Vec::new();
    for i in 0..3 {
        let (built, pixels, candidates) = draw(&mut stage, demo, &views[i % 2], size, tile, true)
            .map_err(|e| format!("{block}: {e}"))?;
        let got = pixels.expect("read");
        if got != want[i % 2] {
            let n = got
                .chunks(4)
                .zip(want[i % 2].chunks(4))
                .filter(|(a, b)| a != b)
                .count();
            return Err(format!(
                "{block}: view {} differs from the reference at {n} pixels",
                ["A", "B"][i % 2]
            ));
        }
        if i > 0 {
            steady.push((built, candidates));
        }
    }
    metal_of(&mut stage).take_render_times();
    let pair = |f: &dyn Fn(&Built, u64) -> String| -> String {
        steady
            .iter()
            .map(|(b, c)| f(b, *c))
            .collect::<Vec<_>>()
            .join(",")
    };
    let mut items: Vec<(String, String)> = vec![
        ("pixels".into(), reference_note.to_string()),
        (
            "note".into(),
            format!(
                "{} frames alternate views A and B; items are B after A, A after B; scene file \
                 {source}; prepare_wall is the build and the release",
                kind.name()
            ),
        ),
        (
            "fills_in_view".into(),
            pair(&|b, _| b.frame.instances.len().to_string()),
        ),
        (
            "fills_prepared".into(),
            pair(&|b, _| b.prepared.to_string()),
        ),
        ("fills_clipped".into(), pair(&|b, _| b.clipped.to_string())),
        ("fills_culled".into(), pair(&|b, _| b.culled.to_string())),
        (
            "segments_prepared".into(),
            pair(&|b, _| b.segments.to_string()),
        ),
        ("candidates".into(), pair(&|_, c| c.to_string())),
    ];
    if steady.iter().any(|(b, _)| b.shortened > 0) {
        items.push((
            "segments_shortened".into(),
            pair(&|b, _| b.shortened.to_string()),
        ));
    }
    drop(steady);
    // The timed frames continue the alternation: view B next.
    let mut next = 1usize;
    h.block(
        block.to_string(),
        Pace::B2b,
        samples,
        &device,
        &mut FrameFn(|| {
            let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
            let t0 = Instant::now();
            let view = views[next];
            next ^= 1;
            let built = stage.build(demo, &view, size, demo.background)?;
            let built_wall = t0.elapsed();
            let r = metal_of(&mut stage);
            let token = r
                .render_in_place(&built.frame, tile, &built.frame.damage)
                .map_err(|e| format!("render: {e:?}"))?;
            token.wait();
            drop(token);
            let t1 = Instant::now();
            stage.release(&built.stale)?;
            let release_wall = t1.elapsed();
            // The test aid's spin (`--busy-loop`), inside the timed region.
            super::busy::spin("frame", t0);
            let wall = t0.elapsed().as_secs_f64() * 1e6;
            let c1 = crate::profile::thread_cpu_ns().unwrap_or(0);
            let r = metal_of(&mut stage);
            let mut out: FrameOut = if sampled {
                render_measures(r)?
            } else {
                plain_measures(r)
            };
            out.rows.push(("frame_wall".to_string(), wall));
            out.rows
                .push(("frame_cpu".to_string(), c1.saturating_sub(c0) as f64 / 1e3));
            out.rows.push((
                "prepare_wall".to_string(),
                (built_wall + release_wall).as_secs_f64() * 1e6,
            ));
            Ok(out)
        }),
        items,
    )
}

#[cfg(test)]
mod tests {
    //! Mutation, run and restored (D-19): `scripted_views`' move made a
    //! zoom (`b.pan_whole([MOVE_PX, 0])` replaced by `b.zoom_about(1.01,
    //! c)`): caught by `the_frames_are_of_their_kinds` (a move frame
    //! prepared every fill).

    use spinext_core::Renderer;
    use spinext_cpu::CpuRenderer;

    use super::*;
    use crate::demo::frame::{RasterCache, build_frame_guarded};
    use crate::demo::scenes::{BenchScene, Home, TIGER};

    /// A scene written for the test: fills, a stroke, an opacity group.
    const SCENE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 80">
  <rect x="5" y="5" width="40" height="30" fill="#c03020"/>
  <path d="M 50 10 C 90 0 95 40 60 45 Z" fill="#2050c0" stroke="#000" stroke-width="2"/>
  <g opacity="0.6"><circle cx="30" cy="55" r="18" fill="#20a040"/></g>
  <rect x="-400" y="-400" width="900" height="900" fill="#e0e0e0" opacity="0.2"/>
</svg>"##;

    /// The scripted views through the guarded frame builder on `cpu`, as
    /// the blocks alternate them: after the first frame, a move frame
    /// prepares no fill and keeps every raster; every other kind prepares
    /// every fill in view (one per instance here) and releases as many.
    /// The deep kinds clip the large rectangle.
    #[test]
    fn the_frames_are_of_their_kinds() {
        let scene = BenchScene {
            home: Home::SceneSize,
            ..TIGER
        };
        let dims = (320, 200);
        let size = SurfaceSize::new(dims.0, dims.1);
        let (demo, home) = bench_scene(&scene, SCENE, dims).unwrap();
        assert_eq!(demo.desc.frame.instances.len(), 5);
        let mut r = CpuRenderer::new();
        for kind in BenchKind::ALL {
            let views = scripted_views(kind, home, dims).unwrap();
            let mut cache = RasterCache::new();
            for i in 0..5 {
                let built = build_frame_guarded(
                    &demo,
                    &views[i % 2],
                    size,
                    demo.background,
                    &mut r,
                    &mut cache,
                )
                .unwrap();
                let mut t = Target::new(size);
                r.render(&built.frame, spinext_core::TileSize::T16, &mut t)
                    .unwrap();
                for id in &built.stale {
                    r.release(*id).unwrap();
                }
                let n = built.frame.instances.len();
                assert!(n > 0, "{kind:?}");
                if i == 0 {
                    assert_eq!(built.prepared, n, "{kind:?}: the first frame");
                } else if kind.is_move() {
                    assert_eq!(
                        (built.prepared, built.segments, built.stale.len()),
                        (0, 0, 0),
                        "{kind:?} frame {i}"
                    );
                } else {
                    assert_eq!(built.prepared, n, "{kind:?} frame {i}");
                    assert_eq!(built.stale.len(), n, "{kind:?} frame {i}");
                    assert!(built.segments > 0, "{kind:?} frame {i}");
                }
                if matches!(kind, BenchKind::DeepMove | BenchKind::DeepZoom) {
                    assert!(built.clipped > 0, "{kind:?} frame {i}");
                }
            }
        }
    }
}
