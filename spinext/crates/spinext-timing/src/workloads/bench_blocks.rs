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
//! flush of the fills queued for the frame). design/019 section 8's six
//! rows follow ([`overlap_rows`]), from E, the flushes committed in
//! command buffers of their own that `take_flush_times()` returns after
//! the frame's wait: `early_cpu`, `gpu_flush`, `gpu_frame`,
//! `early_bubble`, `early_window` and `gpu_gap`. With no early flush E is
//! empty: `gpu_frame` is the render's GPU row and the other five are 0.
//!
//! Before timing, the block's renderer draws view A, view B and view A
//! again, each frame equal byte for byte to a reference drawn by the
//! same builder: `cpu` for Tiger; `simd` for Paris, since `cpu` takes
//! about 10 s a Paris frame and `simd` equals `cpu` by R46 and its own
//! suites. The second and third frames are the steady alternation (B
//! after A, A after B); their counts are the block's items, among them
//! the render's flush log's `early`, `early_deferred` and `chains`
//! (design/019 section 8; [`flush_items`]).

use std::time::{Duration, Instant};

use objc2::Message;
use objc2::rc::Retained;
use spinext_core::{Frame, Rect, SurfaceSize, Target, TileSize};
use spinext_metal::metal::Device;
use spinext_metal::renderer::testing::{
    FlushLog, FlushTimes, Hooks, ImageHooks, KeyLog, RenderTimes,
};
use spinext_metal::renderer::{MetalRenderer, TimelineValue};
use spinext_trace::scope;

use super::bench::{
    BENCH_SCENES_VAR, BenchKind, TILE_SIZES, bench_block, bench_tiles_block, bench_variants,
    kinds_of, read_bench, scripted_views, tile_kinds_of, unit_parts,
};
use super::host::{FrameFn, FrameOut, Host, Pace};
use super::stages::{image_form_items, measures_of, plain_measures_of};
use crate::demo::frame::{Built, DemoRenderer, DemoScene, Stage, load_scene};
use crate::demo::scenes::{self, stroke_level};
use crate::demo::view::{RendererKind, View};
use crate::trace::gpu;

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
pub(super) fn metal_of(stage: &mut Stage) -> &mut MetalRenderer {
    match stage.renderer() {
        DemoRenderer::Metal(r) => r,
        _ => unreachable!("a bench stage is metal's"),
    }
}

/// One frame of `view` on `stage` (metal): built, rendered in place and
/// waited for, its stale rasters released. Returns what the build did,
/// the pixels when `read`, and what the render did with keys.
pub(super) fn draw(
    stage: &mut Stage,
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    tile: TileSize,
    read: bool,
) -> Result<(Built, Option<Vec<u8>>, KeyLog), String> {
    draw_with(stage, scene, view, size, tile, read, &|_| {})
}

/// [`draw`] with `edit` applied to the frame between its build and its
/// render.
pub(super) fn draw_with(
    stage: &mut Stage,
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    tile: TileSize,
    read: bool,
    edit: &dyn Fn(&mut Frame),
) -> Result<(Built, Option<Vec<u8>>, KeyLog), String> {
    let mut built = stage.build(scene, view, size, scene.background)?;
    edit(&mut built.frame);
    let r = metal_of(stage);
    let token = r
        .render_in_place(&built.frame, tile, &built.frame.damage)
        .map_err(|e| format!("render: {e:?}"))?;
    token.wait();
    let pixels = read.then(|| token.pixels());
    drop(token);
    let keys = r.key_log();
    stage.release(&built.stale)?;
    Ok((built, pixels, keys))
}

/// A `bench` unit's scene as its blocks use it: the scene loaded on its
/// surface, its home view, where the file was found, and the reference
/// renderer with the `pixels` item's text.
pub(super) struct BenchUnit {
    pub(super) name: &'static str,
    pub(super) dims: (u32, u32),
    pub(super) size: SurfaceSize,
    pub(super) demo: DemoScene,
    pub(super) home: View,
    pub(super) source: &'static str,
    pub(super) reference: RendererKind,
    pub(super) reference_note: &'static str,
}

/// Reads and loads the scene of the `bench` unit `unit`
/// (`{scene}-{W}x{H}`), as the module says.
pub(super) fn load_unit(unit: &str) -> Result<BenchUnit, String> {
    let (name, dims) = unit_parts(unit).ok_or_else(|| format!("no bench unit {unit:?}"))?;
    let scene = scenes::find(name).ok_or_else(|| format!("no bench scene {name:?}"))?;
    let var = std::env::var_os(BENCH_SCENES_VAR);
    let (bytes, source) = read_bench(scene, var.as_deref())?;
    let text = String::from_utf8(bytes).map_err(|e| format!("scene {name}: {e}"))?;
    let (demo, home) = bench_scene(scene, &text, dims)?;
    drop(text);
    let (reference, reference_note) = if name == "paris" {
        (
            RendererKind::Simd,
            "equal to simd (cpu takes about 10 s a Paris frame; simd equals cpu by R46 and its \
             own suites), views A, B, A",
        )
    } else {
        (RendererKind::Cpu, "equal to cpu, views A, B, A")
    };
    Ok(BenchUnit {
        name: scene.name,
        dims,
        size: SurfaceSize::new(dims.0, dims.1),
        demo,
        home,
        source,
        reference,
        reference_note,
    })
}

/// The pixels of each of `views` drawn on `refstage` at `tile`.
pub(super) fn reference_frames(
    refstage: &mut Stage,
    u: &BenchUnit,
    views: &[View; 2],
    tile: TileSize,
) -> Result<Vec<Vec<u8>>, String> {
    let mut want = Vec::new();
    for v in views {
        let mut target = Target::new(u.size);
        refstage.draw_into(&u.demo, v, u.demo.background, tile, &mut target)?;
        want.push(target.into_bytes());
    }
    Ok(want)
}

/// The `bench` unit `unit` (`{scene}-{W}x{H}`): its blocks, as the module
/// says; with [`super::Params::bench_only`], only that kind's, those of
/// [`bench_variants`]; with [`super::Params::image_form`], every frame,
/// the check's included, drawn with the image form of composite.
pub(super) fn bench_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    let u = load_unit(unit)?;
    let tile = h.tile();
    let samples = h.params.b2b_samples;
    let mut refstage = Stage::new(u.reference)?;
    for &kind in kinds_of(u.name) {
        if h.params.bench_only.is_some_and(|k| k != kind) {
            continue;
        }
        let views = scripted_views(kind, u.home, u.dims)
            .ok_or_else(|| format!("bench {unit} {}: no second view", kind.name()))?;
        let want = reference_frames(&mut refstage, &u, &views, tile)
            .map_err(|e| format!("bench {unit} {} reference: {e}", kind.name()))?;
        for &sampled in bench_variants(&h.params) {
            let block = bench_block(u.name, u.dims, kind, sampled);
            let checked = bench_check_as(
                &block,
                (&u.demo, u.size, tile),
                (kind, &views, &want),
                (sampled, h.params.image_form),
                (u.source, u.reference_note),
                false,
            )?;
            bench_time(
                h,
                &block,
                checked,
                (&u.demo, u.size, tile, samples),
                &views,
                sampled,
            )?;
        }
    }
    Ok(())
}

/// The `bench-tiles` unit `unit` (`{scene}-{W}x{H}`): for each kind of
/// [`tile_kinds_of`] and each tile size of [`TILE_SIZES`], the kind's
/// block without markers as [`bench_part`] runs it, on a renderer at that
/// tile size ([`bench_tiles_block`]). The reference is drawn once per
/// kind at T16: by R46 the pixels do not depend on the tile size. A tile
/// size whose pixel check fails (an error, a capacity) is skipped: the
/// kind's T16 block gains the item `skipped_T{n}` with the error's text,
/// and the unit goes on.
pub(super) fn bench_tiles_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    let u = load_unit(unit)?;
    let samples = h.params.b2b_samples;
    let mut refstage = Stage::new(u.reference)?;
    let note = format!(
        "{}; the reference drawn once at T16 (R46)",
        u.reference_note
    );
    for &kind in tile_kinds_of(u.name) {
        let views = scripted_views(kind, u.home, u.dims)
            .ok_or_else(|| format!("bench-tiles {unit} {}: no second view", kind.name()))?;
        let want = reference_frames(&mut refstage, &u, &views, TileSize::T16)
            .map_err(|e| format!("bench-tiles {unit} {} reference: {e}", kind.name()))?;
        let mut skipped: Vec<(String, String)> = Vec::new();
        for px in TILE_SIZES {
            let tile = tile_size(px)?;
            let block = bench_tiles_block(u.name, u.dims, kind, px);
            let checked = bench_check(
                &block,
                (&u.demo, u.size, tile),
                (kind, &views, &want),
                false,
                (u.source, &note),
                true,
            );
            let Some(checked) = or_skipped(px, checked, &mut skipped)? else {
                continue;
            };
            bench_time(
                h,
                &block,
                checked,
                (&u.demo, u.size, tile, samples),
                &views,
                false,
            )?;
        }
        if !skipped.is_empty() {
            let first = bench_tiles_block(u.name, u.dims, kind, TileSize::T16.pixels());
            let b = h
                .blocks
                .iter_mut()
                .rev()
                .find(|b| b.name == first)
                .ok_or_else(|| format!("{first}: no block"))?;
            b.items.extend(skipped);
        }
    }
    Ok(())
}

/// A `bench-tiles` block's pixel check `checked` at tile size `px`: its
/// value; or, failed at T8 or T4, `None` and the item `skipped_T{px}`
/// with the error's text pushed onto `skipped`; failed at T16, the error.
fn or_skipped<T>(
    px: u32,
    checked: Result<T, String>,
    skipped: &mut Vec<(String, String)>,
) -> Result<Option<T>, String> {
    match checked {
        Ok(c) => Ok(Some(c)),
        Err(e) if px != 16 => {
            skipped.push((format!("skipped_T{px}"), e));
            Ok(None)
        }
        Err(e) => Err(e),
    }
}

/// The tile size of `px` pixels: 4, 8 or 16.
fn tile_size(px: u32) -> Result<TileSize, String> {
    match px {
        4 => Ok(TileSize::T4),
        8 => Ok(TileSize::T8),
        16 => Ok(TileSize::T16),
        _ => Err(format!("no tile size {px}")),
    }
}

/// A checked `bench` block: its stage after the pixel check, the device,
/// and its items so far.
pub(super) type Checked = (Stage, Retained<Device>, Vec<(String, String)>);

/// A `bench` block's renderer and its pixel check on views A, B, A, and
/// its items; with `tiles`, also the tile size and the key counters
/// ([`tile_items`]).
pub(super) fn bench_check(
    block: &str,
    (demo, size, tile): (&DemoScene, SurfaceSize, TileSize),
    drawn: (BenchKind, &[View; 2], &[Vec<u8>]),
    sampled: bool,
    notes: (&str, &str),
    tiles: bool,
) -> Result<Checked, String> {
    bench_check_as(
        block,
        (demo, size, tile),
        drawn,
        (sampled, false),
        notes,
        tiles,
    )
}

/// [`bench_check`], and with `image_form` the block's renderer draws every
/// frame, from the first of the check on, with the image form of composite;
/// the items then gain [`image_form_items`]'.
pub(super) fn bench_check_as(
    block: &str,
    (demo, size, tile): (&DemoScene, SurfaceSize, TileSize),
    (kind, views, want): (BenchKind, &[View; 2], &[Vec<u8>]),
    (sampled, image_form): (bool, bool),
    (source, reference_note): (&str, &str),
    tiles: bool,
) -> Result<Checked, String> {
    let mut stage = Stage::new(RendererKind::Metal).map_err(|e| format!("{block}: {e}"))?;
    metal_of(&mut stage)
        .set_probe(sampled)
        .map_err(|e| format!("{block}: {e}"))?;
    metal_of(&mut stage).force_image_form(image_form);
    let device = metal_of(&mut stage).device().retain();
    let mut steady: Vec<(Built, KeyLog)> = Vec::new();
    let mut logs: Vec<FlushLog> = Vec::new();
    for i in 0..3 {
        let (built, pixels, keys) = draw(&mut stage, demo, &views[i % 2], size, tile, true)
            .map_err(|e| format!("{block}: {e}"))?;
        // `draw`'s release flushes nothing: the log is the render's.
        let log = metal_of(&mut stage).flush_log();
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
            steady.push((built, keys));
            logs.push(log);
        }
    }
    metal_of(&mut stage).take_render_times();
    metal_of(&mut stage).take_flush_times();
    let pair = |f: &dyn Fn(&Built, &KeyLog) -> String| -> String {
        steady
            .iter()
            .map(|(b, k)| f(b, k))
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
        ("candidates".into(), pair(&|_, k| k.candidates.to_string())),
    ];
    items.extend(flush_items(&logs));
    if steady.iter().any(|(b, _)| b.shortened > 0) {
        items.push((
            "segments_shortened".into(),
            pair(&|b, _| b.shortened.to_string()),
        ));
    }
    if tiles {
        let keys: Vec<(&KeyLog, Option<u32>)> = steady
            .iter()
            .map(|(b, k)| (k, reported_tile(k, &b.frame.damage, size)))
            .collect();
        items.extend(tile_items(&keys));
    }
    items.extend(image_form_items(block, metal_of(&mut stage), image_form)?);
    Ok((stage, device, items))
}

/// The tile size, in pixels, that the renderer's key log `keys` shows a
/// render of `damage` on a surface of `size` used: the one of 16, 8 and
/// 4 for which the tiles covering the damage's bounding box (clamped to
/// the surface) are the box of the passes' bands; `None` when there is
/// no pass, no damage, or not exactly one such size.
fn reported_tile(keys: &KeyLog, damage: &[Rect], size: SurfaceSize) -> Option<u32> {
    let (w, h) = (size.width as i32, size.height as i32);
    let mut d = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
    for r in damage {
        let c = [r.x0.max(0), r.y0.max(0), r.x1.min(w), r.y1.min(h)];
        if c[0] < c[2] && c[1] < c[3] {
            d = [
                d[0].min(c[0]),
                d[1].min(c[1]),
                d[2].max(c[2]),
                d[3].max(c[3]),
            ];
        }
    }
    let mut b = [u32::MAX, u32::MAX, 0, 0];
    for p in &keys.passes {
        b = [
            b[0].min(p.band.tx0),
            b[1].min(p.band.ty0),
            b[2].max(p.band.tx1),
            b[3].max(p.band.ty1),
        ];
    }
    if d[0] > d[2] || keys.passes.is_empty() {
        return None;
    }
    let d = d.map(|v| v as u32);
    let fits = |t: u32| [d[0] / t, d[1] / t, d[2].div_ceil(t), d[3].div_ceil(t)] == b;
    let mut found = [16, 8, 4].into_iter().filter(|&t| fits(t));
    match (found.next(), found.next()) {
        (Some(t), None) => Some(t),
        _ => None,
    }
}

/// The items a `bench-tiles` block adds to a `bench` block's, for each
/// steady frame, as `candidates` gives them: `tile`, the tile size the
/// renderer's key log shows the frame used ([`reported_tile`];
/// `unknown` when it shows none), `key_passes` (the render's passes, one or one per band),
/// `sort_passes` (the radix passes summed over its passes),
/// `key_capacity` (the passes' key capacities summed) and
/// `tiles_repeated` (whether a tile was rendered by more than one pass).
fn tile_items(keys: &[(&KeyLog, Option<u32>)]) -> Vec<(String, String)> {
    let each = |f: &dyn Fn(&KeyLog) -> String| -> String {
        keys.iter().map(|(k, _)| f(k)).collect::<Vec<_>>().join(",")
    };
    let tiles = keys
        .iter()
        .map(|(_, t)| t.map_or("unknown".to_string(), |t| t.to_string()))
        .collect::<Vec<_>>()
        .join(",");
    vec![
        ("tile".into(), tiles),
        ("key_passes".into(), each(&|k| k.passes.len().to_string())),
        (
            "sort_passes".into(),
            each(&|k| {
                k.passes
                    .iter()
                    .map(|p| u64::from(p.sort_passes))
                    .sum::<u64>()
                    .to_string()
            }),
        ),
        (
            "key_capacity".into(),
            each(&|k| {
                k.passes
                    .iter()
                    .map(|p| u64::from(p.capacity))
                    .sum::<u64>()
                    .to_string()
            }),
        ),
        (
            "tiles_repeated".into(),
            each(&|k| if k.repeated { "yes" } else { "no" }.to_string()),
        ),
    ]
}

/// The `early`, `early_deferred` and `chains` items (design/019 section
/// 8) of the flush logs `logs` read after the renders of a block's steady
/// check frames, as its other counts: one value per frame, joined by
/// commas.
pub(super) fn flush_items(logs: &[FlushLog]) -> Vec<(String, String)> {
    let each = |f: &dyn Fn(&FlushLog) -> u32| -> String {
        logs.iter()
            .map(|l| f(l).to_string())
            .collect::<Vec<_>>()
            .join(",")
    };
    vec![
        ("early".into(), each(&|l| l.early)),
        ("early_deferred".into(), each(&|l| l.early_deferred)),
        ("chains".into(), each(&|l| l.chains)),
    ]
}

/// The timed frames of a checked `bench` block, back to back.
pub(super) fn bench_time(
    h: &mut Host<'_>,
    block: &str,
    checked: Checked,
    scene: (&DemoScene, SurfaceSize, TileSize, usize),
    views: &[View; 2],
    sampled: bool,
) -> Result<(), String> {
    bench_time_as(h, block, checked, scene, views, (sampled, Pace::B2b, false))
}

/// The timed frames of a checked `bench` block at `pace`: with markers
/// when `sampled`, and with `apart`, each frame's flush made apart from
/// its render ([`timed_frame_as`]).
pub(super) fn bench_time_as(
    h: &mut Host<'_>,
    block: &str,
    (mut stage, device, items): Checked,
    (demo, size, tile, samples): (&DemoScene, SurfaceSize, TileSize, usize),
    views: &[View; 2],
    (sampled, pace, apart): (bool, Pace, bool),
) -> Result<(), String> {
    // The timed frames continue the alternation: view B next.
    let mut next = 1usize;
    h.block(
        block.to_string(),
        pace,
        samples,
        &device,
        &mut FrameFn(|| {
            let view = views[next];
            next ^= 1;
            timed_frame_as(&mut stage, demo, &view, size, tile, (sampled, apart))
        }),
        items,
    )
}

/// One timed frame of a `bench` or `bench-second` block on `stage`: `view`
/// built, rendered in place on `metal` and waited for, its stale rasters
/// released, with the rows the module names (the render's GPU rows with
/// markers when `sampled`, else `gpu_cb_plain`). An error, after the
/// build, when the stage is not `metal`'s.
pub(super) fn timed_frame(
    stage: &mut Stage,
    demo: &DemoScene,
    view: &View,
    size: SurfaceSize,
    tile: TileSize,
    sampled: bool,
) -> Result<FrameOut, String> {
    timed_frame_as(stage, demo, view, size, tile, (sampled, false))
}

/// [`timed_frame`], and with `apart` the queued fills flushed by
/// `Hooks::flush_no_wait()` between the build and `render_in_place`
/// (design/019 section 8, the `flush-apart` blocks): that flush is then
/// E's one entry. `prepare_wall` is the build and the release either way.
/// Entries left by untimed work before the frame (a check, a set-up
/// frame) are taken and dropped before it starts.
pub(super) fn timed_frame_as(
    stage: &mut Stage,
    demo: &DemoScene,
    view: &View,
    size: SurfaceSize,
    tile: TileSize,
    (sampled, apart): (bool, bool),
) -> Result<FrameOut, String> {
    timed_frame_built(stage, demo, view, size, tile, (sampled, apart)).map(|(out, _)| out)
}

/// [`timed_frame_as`], also returning what it built: the rasters of its
/// frame are held until the stage's next build and release.
pub(super) fn timed_frame_built(
    stage: &mut Stage,
    demo: &DemoScene,
    view: &View,
    size: SurfaceSize,
    tile: TileSize,
    how: (bool, bool),
) -> Result<(FrameOut, Built), String> {
    timed_frame_with(stage, demo, view, size, tile, how, &|_| {})
}

/// [`timed_frame_built`] with `edit` applied to the frame between its build
/// and its render, inside the timed region and `prepare_wall`.
pub(super) fn timed_frame_with(
    stage: &mut Stage,
    demo: &DemoScene,
    view: &View,
    size: SurfaceSize,
    tile: TileSize,
    (sampled, apart): (bool, bool),
    edit: &dyn Fn(&mut Frame),
) -> Result<(FrameOut, Built), String> {
    if let DemoRenderer::Metal(r) = stage.renderer() {
        r.take_flush_times();
    }
    let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
    let t0 = Instant::now();
    let built = {
        scope!("build");
        let mut built = stage.build(demo, view, size, demo.background)?;
        edit(&mut built.frame);
        built
    };
    let built_wall = t0.elapsed();
    let DemoRenderer::Metal(r) = stage.renderer() else {
        return Err("a bench stage is metal's".into());
    };
    if apart {
        r.flush_no_wait();
    }
    let token = {
        scope!("render_call");
        r.render_in_place(&built.frame, tile, &built.frame.damage)
            .map_err(|e| format!("render: {e:?}"))?
    };
    let rendered = Instant::now();
    let value = token.value();
    {
        scope!("wait");
        token.wait();
        drop(token);
    }
    let t1 = Instant::now();
    {
        scope!("release", items = built.stale.len());
        stage.release(&built.stale)?;
    }
    let release_wall = t1.elapsed();
    // The test aid's spin (`--busy-loop`), inside the timed region.
    super::busy::spin("frame", t0);
    let wall = t0.elapsed().as_secs_f64() * 1e6;
    let c1 = crate::profile::thread_cpu_ns().unwrap_or(0);
    let r = metal_of(stage);
    let renders = r.take_render_times();
    let mut out: FrameOut = if sampled {
        measures_of(&renders)?
    } else {
        plain_measures_of(&renders)
    };
    let flushes = r.take_flush_times();
    if spinext_trace::recording() {
        out.traced = Some(gpu_work(r, value, &renders, &flushes));
    }
    let gpu_row = if sampled { "gpu_cb" } else { "gpu_cb_plain" };
    let gpu_cb = out
        .rows
        .iter()
        .find(|(k, _)| k == gpu_row)
        .map(|&(_, v)| v)
        .ok_or_else(|| format!("no {gpu_row} row"))?;
    let overlap = overlap_rows(
        gpu_cb,
        out.gpu.map(|(start, _)| start),
        &flushes,
        (t0, rendered),
    );
    out.rows.push(("frame_wall".to_string(), wall));
    out.rows
        .push(("frame_cpu".to_string(), c1.saturating_sub(c0) as f64 / 1e3));
    out.rows.push((
        "prepare_wall".to_string(),
        (built_wall + release_wall).as_secs_f64() * 1e6,
    ));
    out.rows.extend(overlap);
    Ok((out, built))
}

/// The GPU work of a traced frame: its render of timeline value `value`
/// from `renders`, the one entry it left, and its `flushes`.
fn gpu_work(
    r: &MetalRenderer,
    value: TimelineValue,
    renders: &[RenderTimes],
    flushes: &[FlushTimes],
) -> gpu::Work {
    let render = match renders {
        [t] => Some(gpu::Render {
            value: value.get(),
            keys: t.keys,
            passes: r.key_log().passes.len() as u32,
            gpu_start: t.gpu_start,
            gpu_end: t.gpu_end,
            marks: t.marks,
        }),
        _ => None,
    };
    let flushes = flushes.iter().map(|f| gpu::Flush {
        value: f.value.get(),
        early: f.early,
        gpu_start: f.gpu_start,
        gpu_end: f.gpu_end,
    });
    gpu::Work {
        render,
        flushes: flushes.collect(),
    }
}

/// design/019 section 8's six rows of a frame, microseconds, from E
/// (`flushes`, oldest first), the render's GPU row `gpu_cb` (µs; `gpu_cb`
/// with markers, else `gpu_cb_plain`), the render's command buffer's GPU
/// start `render_start` (host seconds), the frame's start and the instant
/// `render_in_place` returned:
///
/// - `early_cpu`: Σ `cpu_seconds` over E;
/// - `gpu_flush`: Σ (`gpu_end` − `gpu_start`) over E;
/// - `gpu_frame`: `gpu_cb` + `gpu_flush`;
/// - `early_bubble`: the frame's start to the first of E's `committed`;
/// - `early_window`: that instant to the return of `render_in_place`;
/// - `gpu_gap`: max(0, `render_start` − the last of E's `gpu_end`).
///
/// With E empty every row but `gpu_frame` is 0, and `gpu_frame` is
/// `gpu_cb` exactly; `gpu_gap` is also 0 without a render start.
pub(super) fn overlap_rows(
    gpu_cb: f64,
    render_start: Option<f64>,
    flushes: &[FlushTimes],
    (start, rendered): (Instant, Instant),
) -> Vec<(String, f64)> {
    let us = |d: Duration| d.as_secs_f64() * 1e6;
    let early_cpu = flushes.iter().fold(0.0, |s, e| s + e.cpu_seconds) * 1e6;
    let gpu_flush = flushes
        .iter()
        .fold(0.0, |s, e| s + (e.gpu_end - e.gpu_start))
        * 1e6;
    let (bubble, window, gap) = match (flushes.first(), flushes.last()) {
        (Some(first), Some(last)) => (
            us(first.committed.saturating_duration_since(start)),
            us(rendered.saturating_duration_since(first.committed)),
            render_start.map_or(0.0, |s| ((s - last.gpu_end) * 1e6).max(0.0)),
        ),
        _ => (0.0, 0.0, 0.0),
    };
    vec![
        ("early_cpu".to_string(), early_cpu),
        ("gpu_flush".to_string(), gpu_flush),
        ("gpu_frame".to_string(), gpu_cb + gpu_flush),
        ("early_bubble".to_string(), bubble),
        ("early_window".to_string(), window),
        ("gpu_gap".to_string(), gap),
    ]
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

#[cfg(test)]
mod tile_tests {
    //! The `bench-tiles` parts (OQ-41). Mutations, run and restored
    //! (D-19): listed on each test.

    use spinext_metal::model::band::Band;
    use spinext_metal::renderer::testing::KeyPass;

    use super::*;
    use crate::demo::scenes::{BenchScene, Home, TIGER};

    /// A scene written for the test: fills, a stroke, an opacity group, a
    /// large rectangle.
    const SCENE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 80">
  <rect x="5" y="5" width="40" height="30" fill="#c03020"/>
  <path d="M 50 10 C 90 0 95 40 60 45 Z" fill="#2050c0" stroke="#000" stroke-width="2"/>
  <g opacity="0.6"><circle cx="30" cy="55" r="18" fill="#20a040"/></g>
  <rect x="-400" y="-400" width="900" height="900" fill="#e0e0e0" opacity="0.2"/>
</svg>"##;

    fn item<'a>(items: &'a [(String, String)], k: &str) -> Option<&'a str> {
        items.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }

    /// A failed check at T8 or T4 is skipped with `skipped_T{n}` and the
    /// error's text; at T16 it is the unit's error; a passed check is
    /// kept and adds no item.
    /// Mutation run: `or_skipped`'s guard made `px != 4`: the T8 failure
    /// became an error and the test failed; restored.
    #[test]
    fn a_failed_tile_size_is_skipped_with_its_error() {
        let mut skipped = Vec::new();
        assert_eq!(or_skipped(8, Ok(5), &mut skipped), Ok(Some(5)));
        assert!(skipped.is_empty());
        for px in [8, 4] {
            let r: Result<Option<u8>, String> =
                or_skipped(px, Err(format!("too many keys at {px}")), &mut skipped);
            assert_eq!(r, Ok(None));
        }
        assert_eq!(
            skipped,
            [
                ("skipped_T8".to_string(), "too many keys at 8".to_string()),
                ("skipped_T4".to_string(), "too many keys at 4".to_string()),
            ]
        );
        let r: Result<Option<u8>, String> = or_skipped(16, Err("no".into()), &mut skipped);
        assert_eq!(r, Err("no".to_string()));
        assert_eq!(skipped.len(), 2);
        for px in TILE_SIZES {
            assert_eq!(tile_size(px).unwrap().pixels(), px);
        }
        assert!(tile_size(32).is_err());
    }

    /// `tile_items` gives the tile size and, per frame, the passes, the
    /// radix passes and capacities summed over the passes, and whether a
    /// tile was repeated.
    /// Mutation run: `sort_passes` reading the first pass only
    /// (`k.passes[0].sort_passes`): the banded frame gave 3, not 7, and
    /// the test failed; restored.
    #[test]
    fn tile_items_sum_over_the_passes() {
        let pass = |sort_passes, capacity| KeyPass {
            band: Band {
                tx0: 0,
                ty0: 0,
                tx1: 1,
                ty1: 1,
            },
            candidates: 0,
            capacity,
            sorted_bits: 0,
            sort_passes,
        };
        let one = KeyLog {
            candidates: 10,
            passes: vec![pass(3, 16)],
            ..KeyLog::default()
        };
        let banded = KeyLog {
            candidates: 40,
            passes: vec![pass(3, 20), pass(4, 30)],
            repeated: true,
            ..KeyLog::default()
        };
        let items = tile_items(&[(&one, Some(8)), (&banded, None)]);
        assert_eq!(item(&items, "tile"), Some("8,unknown"));
        assert_eq!(item(&items, "key_passes"), Some("1,2"));
        assert_eq!(item(&items, "sort_passes"), Some("3,7"));
        assert_eq!(item(&items, "key_capacity"), Some("16,50"));
        assert_eq!(item(&items, "tiles_repeated"), Some("no,yes"));
    }

    /// On the GPU (only with `SPINEXT_REQUIRE_METAL=1`, otherwise a skip
    /// line and a pass): for move and zoom, each tile size's `metal`
    /// frames equal the `cpu` reference drawn once at T16 (R46), and the
    /// items carry the tile size and the key counters, with more
    /// candidates at smaller tiles on the zoom frames.
    /// Mutation run: `bench_check` drawing at T16 whatever its tile
    /// (`draw(..., TileSize::T16, true)`): the pixels still matched, but
    /// the candidates were equal across the sizes and the test failed;
    /// restored.
    #[test]
    fn every_tile_size_draws_the_reference() {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!(
                "SKIPPED: every_tile_size_draws_the_reference: SPINEXT_REQUIRE_METAL is not set"
            );
            return;
        }
        let scene = BenchScene {
            home: Home::SceneSize,
            ..TIGER
        };
        let dims = (320, 200);
        let size = SurfaceSize::new(dims.0, dims.1);
        let (demo, home) = bench_scene(&scene, SCENE, dims).unwrap();
        let u = BenchUnit {
            name: "test",
            dims,
            size,
            demo,
            home,
            source: "test",
            reference: RendererKind::Cpu,
            reference_note: "equal to cpu",
        };
        let mut refstage = Stage::new(RendererKind::Cpu).unwrap();
        for kind in [BenchKind::Move, BenchKind::Zoom] {
            let views = scripted_views(kind, u.home, dims).unwrap();
            let want = reference_frames(&mut refstage, &u, &views, TileSize::T16).unwrap();
            let mut candidates = Vec::new();
            for px in TILE_SIZES {
                let tile = tile_size(px).unwrap();
                let (_, _, items) = bench_check(
                    "test",
                    (&u.demo, size, tile),
                    (kind, &views, &want),
                    false,
                    ("test", "equal to cpu"),
                    true,
                )
                .unwrap();
                assert_eq!(item(&items, "tile"), Some(format!("{px},{px}").as_str()));
                assert_eq!(item(&items, "key_passes"), Some("1,1"), "{kind:?} T{px}");
                let c: u64 = item(&items, "candidates")
                    .unwrap()
                    .split(',')
                    .map(|v| v.parse::<u64>().unwrap())
                    .sum();
                candidates.push(c);
            }
            assert!(
                candidates[0] < candidates[1] && candidates[1] < candidates[2],
                "{kind:?}: {candidates:?}"
            );
        }
    }

    /// `reported_tile` finds the one tile size whose tiles over the
    /// damage's bounding box are the bands' box, and none when two or none
    /// fit or there is no pass.
    /// Mutation run: `reported_tile` returning the first size that fits
    /// (`found.next()` alone): an ambiguous band gave 16, not `None`, and
    /// the test failed; restored.
    #[test]
    fn the_tile_size_is_read_from_the_bands() {
        let size = SurfaceSize::new(1280, 800);
        let log = |bands: &[[u32; 4]]| KeyLog {
            passes: bands
                .iter()
                .map(|b| KeyPass {
                    band: Band {
                        tx0: b[0],
                        ty0: b[1],
                        tx1: b[2],
                        ty1: b[3],
                    },
                    candidates: 0,
                    capacity: 0,
                    sorted_bits: 0,
                    sort_passes: 0,
                })
                .collect(),
            ..KeyLog::default()
        };
        let whole = [Rect::of_surface(size)];
        assert_eq!(
            reported_tile(&log(&[[0, 0, 80, 50]]), &whole, size),
            Some(16)
        );
        assert_eq!(
            reported_tile(&log(&[[0, 0, 160, 100]]), &whole, size),
            Some(8)
        );
        assert_eq!(
            reported_tile(&log(&[[0, 0, 320, 100], [0, 100, 320, 200]]), &whole, size),
            Some(4)
        );
        // A damage rectangle past the surface is clamped to it.
        let past = [Rect::new(-50, -50, 2000, 2000)];
        assert_eq!(
            reported_tile(&log(&[[0, 0, 160, 100]]), &past, size),
            Some(8)
        );
        // [0, 4) × [0, 4) is one tile at every size.
        let small = [Rect::new(0, 0, 4, 4)];
        assert_eq!(reported_tile(&log(&[[0, 0, 1, 1]]), &small, size), None);
        assert_eq!(reported_tile(&log(&[[0, 0, 81, 50]]), &whole, size), None);
        assert_eq!(reported_tile(&log(&[]), &whole, size), None);
        assert_eq!(reported_tile(&log(&[[0, 0, 80, 50]]), &[], size), None);
    }

    /// On the GPU (only with `SPINEXT_REQUIRE_METAL=1`) and with Tiger's
    /// file (else a skip line, unless `SPINEXT_REQUIRE_BENCH_SCENES=1`):
    /// the unit `bench-tiles:tiger-1280x800` run by the host, 3 samples a
    /// block. Every block's `tile` item, the size the renderer's key log
    /// shows each steady frame used, is the size in the block's name; and
    /// per kind the renderer's candidates rise from T16 to T8 to T4.
    /// Mutation run: `bench_tiles_part` rendering every block at T16
    /// (`tile_size(px).map(|_| TileSize::T16)?`): the T8 block's `tile`
    /// item was `16,16` and the test failed; restored.
    #[test]
    fn tiger_tile_blocks_render_at_their_named_size() {
        let test = "tiger_tile_blocks_render_at_their_named_size";
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!("SKIPPED: {test}: SPINEXT_REQUIRE_METAL is not set");
            return;
        }
        let var = std::env::var_os(BENCH_SCENES_VAR);
        if let Err(e) = read_bench(&TIGER, var.as_deref()) {
            if std::env::var_os("SPINEXT_REQUIRE_BENCH_SCENES").is_some_and(|v| v == "1") {
                panic!("{test}: {e}");
            }
            println!("SKIPPED: {test}: {e}");
            return;
        }
        use crate::workloads::{Params, Profile, Unit, run_units_in};
        let params = Params {
            b2b_samples: 3,
            ..Params::default()
        };
        let out = run_units_in(
            &[Unit::BenchTiles("tiger-1280x800")],
            &params,
            Profile::V1,
            16_666_667,
            None,
        )
        .unwrap();
        let kinds = tile_kinds_of("tiger");
        assert_eq!(out.blocks.len(), kinds.len() * TILE_SIZES.len());
        for &kind in kinds {
            let mut candidates = Vec::new();
            for px in TILE_SIZES {
                let name = bench_tiles_block("tiger", (1280, 800), kind, px);
                let b = out.blocks.iter().find(|b| b.name == name).unwrap();
                assert_eq!(
                    item(&b.items, "tile"),
                    Some(format!("{px},{px}").as_str()),
                    "{name}"
                );
                let c: u64 = item(&b.items, "candidates")
                    .unwrap()
                    .split(',')
                    .map(|v| v.parse::<u64>().unwrap())
                    .sum();
                candidates.push(c);
            }
            assert!(
                candidates[0] < candidates[1] && candidates[1] < candidates[2],
                "{kind:?}: {candidates:?}"
            );
        }
    }
}

#[cfg(test)]
mod image_form_tests {
    //! `--image-form` and `--bench-markers` (design/024 prediction 4) on the
    //! GPU: only with `SPINEXT_REQUIRE_METAL=1`, else a skip line and a pass.

    use super::*;
    use crate::demo::scenes::TIGER;
    use crate::workloads::{BlockResult, Params, Profile, Unit, run_units_in};

    fn no_metal(test: &str) -> bool {
        let skip = std::env::var_os("SPINEXT_REQUIRE_METAL").is_none();
        if skip {
            println!("SKIPPED: {test}: SPINEXT_REQUIRE_METAL is not set");
        }
        skip
    }

    fn run(unit: Unit, params: Params) -> Vec<BlockResult> {
        let params = Params {
            b2b_samples: 1,
            ..params
        };
        let out = run_units_in(&[unit], &params, Profile::V1, 16_666_667, None);
        out.unwrap().blocks
    }

    fn forms(blocks: &[BlockResult]) -> Vec<Option<&str>> {
        let form = |b: &'_ BlockResult| b.items.iter().position(|(k, _)| k == "composite_form");
        blocks
            .iter()
            .map(|b| form(b).map(|i| b.items[i].1.as_str()))
            .collect()
    }

    /// The names of the blocks, of their rows and of their items.
    fn shape(blocks: &[BlockResult]) -> Vec<(String, Vec<String>, Vec<String>)> {
        let keys = |v: &[(String, String)]| -> Vec<String> {
            let mine = v.iter().filter(|(k, _)| k != "composite_form");
            mine.map(|(k, _)| k.clone()).collect()
        };
        let rows = |b: &BlockResult| b.frames[0].rows.iter().map(|(k, _)| k.clone()).collect();
        blocks
            .iter()
            .map(|b| (b.name.clone(), rows(b), keys(&b.items)))
            .collect()
    }

    /// `render:glyph` at 320 x 200: with the option every block's renderer
    /// drew with the image form, and its pixels passed the unit's own check;
    /// without it no block has the item, and names, rows and items are the
    /// same but for it.
    ///
    /// Catches: the option not reaching the marked or the plain renderer; an
    /// item added to a run without it.
    #[test]
    fn a_stage_unit_draws_with_the_image_form() {
        if no_metal("a_stage_unit_draws_with_the_image_form") {
            return;
        }
        let unit = Unit::Render("glyph");
        let small = |image_form| Params {
            width: 320,
            height: 200,
            image_form,
            ..Params::default()
        };
        let plain = run(unit, small(false));
        let forced = run(unit, small(true));
        assert!(plain.len() > 4, "render and composite blocks");
        assert!(forms(&plain).iter().all(Option::is_none));
        assert!(forms(&forced).iter().all(|f| *f == Some("image")));
        assert_eq!(shape(&plain), shape(&forced));
    }

    /// `bench:tiger-1280x800`, the move kind alone (with Tiger's file, else
    /// a skip line unless `SPINEXT_REQUIRE_BENCH_SCENES=1`): one block,
    /// without markers; with `bench_markers` the marked block too, first,
    /// and it has the row `composite`; with `image_form` both have been
    /// drawn with the image form.
    ///
    /// Catches: `bench_part` leaving either option out.
    #[test]
    fn a_bench_unit_takes_both_options() {
        let test = "a_bench_unit_takes_both_options";
        if no_metal(test) {
            return;
        }
        let var = std::env::var_os(BENCH_SCENES_VAR);
        if let Err(e) = read_bench(&TIGER, var.as_deref()) {
            if std::env::var_os("SPINEXT_REQUIRE_BENCH_SCENES").is_some_and(|v| v == "1") {
                panic!("{test}: {e}");
            }
            println!("SKIPPED: {test}: {e}");
            return;
        }
        let unit = Unit::Bench("tiger-1280x800");
        let only = Params {
            bench_only: Some(BenchKind::Move),
            ..Params::default()
        };
        let name = |sampled| bench_block("tiger", (1280, 800), BenchKind::Move, sampled);
        let alone = run(unit, only);
        assert_eq!(alone.len(), 1);
        assert_eq!(alone[0].name, name(false));
        assert_eq!(forms(&alone), [None]);
        let both = run(
            unit,
            Params {
                bench_markers: true,
                image_form: true,
                ..only
            },
        );
        assert_eq!(both.len(), 2);
        assert_eq!([&both[0].name, &both[1].name], [&name(true), &name(false)]);
        assert_eq!(forms(&both), [Some("image"); 2]);
        let composite = |b: &BlockResult| b.frames[0].rows.iter().any(|(k, _)| k == "composite");
        assert_eq!((composite(&both[0]), composite(&both[1])), (true, false));
        assert_eq!(shape(&alone)[0], shape(&both)[1]);
    }
}
