// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `metal`'s stage set: the blocks of `spinext-metal/examples/stage_timing.rs`
//! with its rows and row names, so that its files compare with
//! `spinext/reports/data/s4f2-reference/balanced-medians.tsv`. A block is
//! named `{part}/{subject}/{conditions}` from that program's columns (the
//! 16.7 ms blocks with `/{variant}` after), and its rows are the
//! program's measures.

use std::collections::BTreeMap;
use std::time::Instant;

use objc2::Message;
use spinext_core::{
    FillRule, PreparedFill, RasterId, Rect, Renderer, Segment, SurfaceSize, Target, TileSize,
};
use spinext_cpu::CpuRenderer;
use spinext_metal::model::batch::FillSegments;
use spinext_metal::model::packed::{frame_key, sort_packed};
use spinext_metal::model::place::{Damage, frame_tables, place_items};
use spinext_metal::model::pool::{PoolBuffers, RasterPool};
use spinext_metal::model::rasterize::{rasterize, rule_word, segments_of};
use spinext_metal::model::solid::{is_marked, place_solid, segment_solid};
use spinext_metal::renderer::MetalRenderer;
use spinext_metal::renderer::testing::{Hooks, ImageHooks, MARKS, RenderTimes};
use spinext_testkit::multiapp::{Config, Granularity, MultiApp, WINDOW_RADIUS};
use spinext_testkit::scene::{FillId, SceneDesc};

use super::host::{FrameFn, FrameOut, Host, Pace};
use super::{STAGE_PACED_PERIOD_NS, STAGE_PACED_WARMUP};

/// The renderer, or an error naming the block.
pub(super) fn metal(block: &str) -> Result<MetalRenderer, String> {
    MetalRenderer::new().ok_or_else(|| format!("{block}: no Metal device"))
}

/// A MultiApp scene of `size`: `glyph`, `line`, `paragraph`, each with
/// `-rounded` for rounded windows.
pub(super) fn multiapp(name: &str, size: SurfaceSize) -> Result<SceneDesc, String> {
    let (g, rounded) = match name.strip_suffix("-rounded") {
        Some(g) => (g, true),
        None => (name, false),
    };
    let granularity = match g {
        "glyph" => Granularity::Glyph,
        "line" => Granularity::Line,
        "paragraph" => Granularity::Paragraph,
        other => return Err(format!("no scene {other}")),
    };
    let mut app = MultiApp::new(Config {
        size,
        granularity,
        ..Config::default()
    })
    .map_err(|e| format!("scene {name}: {e:?}"))?;
    app.set_window_radius(rounded.then_some(WINDOW_RADIUS));
    Ok(app.scene().0)
}

/// `desc` with its frame's damage replaced.
pub(super) fn with_damage(desc: &SceneDesc, damage: Vec<Rect>) -> SceneDesc {
    let mut d = desc.clone();
    d.frame.damage = damage;
    d
}

/// The scene's fills, in its fill order, prepared.
pub(super) fn prepared(desc: &SceneDesc) -> Result<(Vec<FillId>, Vec<PreparedFill>), String> {
    let mut ids = Vec::new();
    let mut list = Vec::new();
    for (&id, fill) in &desc.fills {
        ids.push(id);
        list.push(spinext_core::prepare(fill).map_err(|e| format!("prepare: {e:?}"))?);
    }
    Ok((ids, list))
}

/// The three worst-case segments over a surface of `size`, each a fill
/// closed by its reverse: a full-height vertical edge, a full-surface
/// diagonal, a full-width near-horizontal line.
fn worst(size: SurfaceSize) -> Vec<PreparedFill> {
    let (w, h) = (size.width as i32 * 32, size.height as i32 * 32);
    // At 1280 wide, x = 20,000 as `stage_timing.rs` has.
    let x = (i64::from(w) * 20_000 / 40_960) as i32;
    let both = |s: Segment| PreparedFill {
        segments: vec![s, Segment::new(s.x1, s.y1, s.x0, s.y0)],
        rule: FillRule::NonZero,
    };
    vec![
        both(Segment::new(x, 0, x, h)),
        both(Segment::new(0, 0, w, h)),
        both(Segment::new(0, h / 2 + 5, w, h / 2 + 40)),
    ]
}

/// `cpu`'s bytes for `desc`'s frame on a (0, 0, 0, 0) target.
pub(super) fn cpu_bytes(desc: &SceneDesc, tile: TileSize) -> Result<Vec<u8>, String> {
    let (ids, list) = prepared(desc)?;
    let mut cpu = CpuRenderer::new();
    let rasters: BTreeMap<FillId, RasterId> = ids
        .into_iter()
        .zip(
            cpu.rasterize_all(&list)
                .map_err(|e| format!("cpu: {e:?}"))?,
        )
        .collect();
    let frame = desc
        .to_frame(&rasters)
        .map_err(|f| format!("no raster for fill {f:?}"))?;
    let mut target = Target::new(frame.size);
    cpu.render(&frame, tile, &mut target)
        .map_err(|e| format!("cpu: {e:?}"))?;
    Ok(target.into_bytes())
}

/// Ok if `got` equals `cpu`'s bytes, else an error naming `block` and the
/// first pixel that differs.
pub(super) fn check_equal(block: &str, got: &[u8], cpu: &[u8]) -> Result<(), String> {
    if got != cpu {
        let i = got.iter().zip(cpu).position(|(a, b)| a != b).unwrap_or(0);
        return Err(format!(
            "{block}: metal differs from cpu at pixel {}",
            i / 4
        ));
    }
    Ok(())
}

/// The pixel check's item.
pub(super) fn pixels_item(what: &str) -> Vec<(String, String)> {
    vec![("pixels".to_string(), what.to_string())]
}

/// The form of composite, `plain` or `image`, that `r` draws its frames
/// with, read after a frame. A renderer that holds no image makes its image
/// pool for the first frame drawn with the image form and for no other, and
/// one that holds an image is taken to draw it.
pub(super) fn composite_form(r: &MetalRenderer) -> &'static str {
    if r.image_log().pool_words > 0 {
        "image"
    } else {
        "plain"
    }
}

/// The items of `block` that say its renderer `r` drew the frame of the
/// pixel check with the image form (`--image-form`): `composite_form`, or an
/// error if it did not. None when `asked` is false.
pub(super) fn image_form_items(
    block: &str,
    r: &MetalRenderer,
    asked: bool,
) -> Result<Vec<(String, String)>, String> {
    if !asked {
        return Ok(Vec::new());
    }
    match composite_form(r) {
        "image" => Ok(vec![("composite_form".to_string(), "image".to_string())]),
        form => Err(format!("{block}: drawn with the {form} form of composite")),
    }
}

/// The items of a checked block of the stage set: [`pixels_item`] of
/// `equal to cpu`, then [`image_form_items`].
fn checked_items(
    block: &str,
    r: &MetalRenderer,
    image_form: bool,
) -> Result<Vec<(String, String)>, String> {
    let mut items = pixels_item("equal to cpu");
    items.extend(image_form_items(block, r, image_form)?);
    Ok(items)
}

/// GPU start and end over `times`: the earliest start and the latest end;
/// `None` if empty.
pub(super) fn gpu_span(times: &[RenderTimes]) -> Option<(f64, f64)> {
    let start = times.iter().map(|t| t.gpu_start).reduce(f64::min)?;
    let end = times.iter().map(|t| t.gpu_end).reduce(f64::max)?;
    Some((start, end))
}

fn row(name: &str, v: f64) -> (String, f64) {
    (name.to_string(), v)
}

// ------------------------------------------------------------ flush

/// The `flush` blocks: Glyph's, Glyph rounded's and the worst-case
/// segments' rasterize chains, each stage its own command buffer, their
/// staged output equal to `run_batch`'s before and after timing; then the
/// compaction after every raster of Glyph was released.
pub(super) fn flush_part(h: &mut Host<'_>) -> Result<(), String> {
    let size = h.size();
    let samples = h.params.b2b_samples;
    let mut batches: Vec<(&str, Vec<PreparedFill>)> = Vec::new();
    for s in ["glyph", "glyph-rounded"] {
        batches.push((s, prepared(&multiapp(s, size)?)?.1));
    }
    batches.push(("worst3", worst(size)));
    for (name, list) in &batches {
        let block = format!("flush/{name}/b2b warm; each stage its own command buffer");
        let queued: Vec<_> = list
            .iter()
            .map(|f| (segments_of(f), rule_word(f.rule)))
            .collect();
        let fills: Vec<FillSegments<'_>> = queued
            .iter()
            .enumerate()
            .map(|(n, (segments, rule))| FillSegments {
                segments,
                rule: *rule,
                header: n as u32,
            })
            .collect();
        let mut r = metal(&block)?;
        let device = r.device().retain();
        let mut pool = PoolBuffers::default();
        let (run, items, _) = r.run_batch_items(&fills, &mut pool);
        let mut s = r.batch_stages(&fills);
        let check = |r: &MetalRenderer, s: &_, when: &str| -> Result<(), String> {
            let (pieces, sorted, got) = r.batch_stages_output(s);
            if pieces == run.pieces && sorted == run.sorted && got == pool {
                Ok(())
            } else {
                Err(format!(
                    "{block}: the staged chain's output differs from run_batch's ({when})"
                ))
            }
        };
        s.keep_pieces();
        r.time_batch_stages(&mut s);
        check(&r, &s, "before timing")?;
        let segments: usize = queued.iter().map(|(s, _)| s.len()).sum();
        let mut block_items = vec![(
            "pixels".to_string(),
            "no frame; the staged chain's output equals run_batch's before timing".to_string(),
        )];
        block_items.push((
            "note".to_string(),
            format!(
                "{} fills, {segments} segments, {} items, {} pieces, {} entries",
                fills.len(),
                items.len(),
                run.pieces.len(),
                pool.state.entry_end
            ),
        ));
        h.block(
            block.clone(),
            Pace::B2b,
            samples,
            &device,
            &mut FrameFn(|| {
                let t = r.time_batch_stages(&mut s);
                let v = [t.init, t.count, t.scan, t.emit, t.sort, t.reduce].map(|x| x * 1e6);
                Ok(FrameOut {
                    rows: vec![
                        row("init", v[0]),
                        row("count", v[1]),
                        row("scan", v[2]),
                        row("emit", v[3]),
                        row("sort", v[4]),
                        row("reduce", v[5]),
                        row("sum", v.iter().sum()),
                    ],
                    gpu: None,
                    traced: None,
                })
            }),
            block_items,
        )?;
        s.keep_pieces();
        r.time_batch_stages(&mut s);
        check(&r, &s, "after timing")?;
    }

    // Compaction after the scene's rasters were all released.
    let block = "flush/glyph/b2b warm; after all rasters released; its own command buffer";
    let (_, list) = prepared(&multiapp("glyph", size)?)?;
    let mut r = metal(block)?;
    let device = r.device().retain();
    h.block(
        block.to_string(),
        Pace::B2b,
        samples,
        &device,
        &mut FrameFn(|| {
            let ids = r
                .rasterize_all(&list)
                .map_err(|e| format!("{block}: {e:?}"))?;
            r.flush();
            for id in ids {
                r.release(id).map_err(|e| format!("{block}: {e:?}"))?;
            }
            Ok(FrameOut {
                rows: vec![row("compaction", r.time_compaction() * 1e6)],
                gpu: None,
                traced: None,
            })
        }),
        pixels_item("no frame"),
    )
}

// ----------------------------------------------------------- render

/// Stage times in microseconds from a sampled pass's markers, at 1 tick
/// per nanosecond, and the span from the first marker's start to the
/// last one's end.
fn stage_times(marks: &[[Option<u64>; 2]; MARKS]) -> Result<([f64; 4], f64), String> {
    let get = |i: usize, j: usize| marks[i][j].ok_or("a stage marker not sampled");
    let mut st = [0.0; 4];
    for (i, s) in st.iter_mut().enumerate() {
        *s = get(i + 1, 0)?.saturating_sub(get(i, 1)?) as f64 / 1e3;
    }
    Ok((
        st,
        get(MARKS - 1, 1)?.saturating_sub(get(0, 0)?) as f64 / 1e3,
    ))
}

/// The sampled render's rows: its command buffer, each stage, the
/// markers' span and the tick ratio; with its GPU start and end.
pub(super) fn render_measures(r: &mut MetalRenderer) -> Result<FrameOut, String> {
    measures_of(&r.take_render_times())
}

/// [`render_measures`] of the render times `passes`, taken already.
pub(super) fn measures_of(passes: &[RenderTimes]) -> Result<FrameOut, String> {
    if passes.len() != 1 {
        return Err(format!("{} renders recorded, not 1", passes.len()));
    }
    let p = &passes[0];
    let (st, span) = stage_times(p.marks.as_ref().ok_or("no stage samples")?)?;
    let cb = p.gpu_seconds * 1e6;
    Ok(FrameOut {
        rows: vec![
            row("gpu_cb", cb),
            row("place", st[0]),
            row("sort", st[1]),
            row("segment", st[2]),
            row("composite", st[3]),
            row("span", span),
            row("cb_outside_span", cb - span),
            row("tick_ratio", span / cb),
        ],
        gpu: Some((p.gpu_start, p.gpu_end)),
        traced: None,
    })
}

/// The plain renderer's row: the command buffers' GPU time summed.
pub(super) fn plain_measures(r: &mut MetalRenderer) -> FrameOut {
    plain_measures_of(&r.take_render_times())
}

/// [`plain_measures`] of the render times `p`, taken already.
pub(super) fn plain_measures_of(p: &[RenderTimes]) -> FrameOut {
    FrameOut {
        rows: vec![row(
            "gpu_cb_plain",
            p.iter().map(|p| p.gpu_seconds).sum::<f64>() * 1e6,
        )],
        gpu: gpu_span(p),
        traced: None,
    }
}

pub(super) fn rasterize_scene(
    r: &mut MetalRenderer,
    ids: &[FillId],
    list: &[PreparedFill],
) -> Result<BTreeMap<FillId, RasterId>, String> {
    let rasters = r.rasterize_all(list).map_err(|e| format!("{e:?}"))?;
    Ok(ids.iter().copied().zip(rasters).collect())
}

fn release(r: &mut MetalRenderer, rasters: &mut BTreeMap<FillId, RasterId>) -> Result<(), String> {
    for (_, id) in std::mem::take(rasters) {
        r.release(id).map_err(|e| format!("{e:?}"))?;
    }
    Ok(())
}

/// A full redraw: rasters released, `rasterize_all`, a whole-surface
/// render.
fn full(
    r: &mut MetalRenderer,
    rasters: &mut BTreeMap<FillId, RasterId>,
    target: &mut Target,
    scene: (&SceneDesc, &[FillId], &[PreparedFill]),
    tile: TileSize,
) -> Result<(), String> {
    let (whole, ids, list) = scene;
    release(r, rasters)?;
    r.take_render_times();
    *rasters = rasterize_scene(r, ids, list)?;
    let frame = whole
        .to_frame(rasters)
        .map_err(|f| format!("no raster for {f:?}"))?;
    r.render(&frame, tile, target).map_err(|e| format!("{e:?}"))
}

/// The `render` blocks of `scene` (full redraw and retained whole
/// surface, each with the stage-sampling probe and without markers),
/// then its `composite` blocks.
pub(super) fn render_part(h: &mut Host<'_>, scene: &str) -> Result<(), String> {
    let (size, tile, samples) = (h.size(), h.tile(), h.params.b2b_samples);
    let desc = multiapp(scene, size)?;
    let whole = with_damage(&desc, vec![Rect::of_surface(size)]);
    let cpu = cpu_bytes(&whole, tile)?;
    let (ids, list) = prepared(&desc)?;
    let sc = (&whole, &ids[..], &list[..]);
    let image_form = h.params.image_form;
    let mut sampled = metal(scene)?;
    sampled.set_probe(true)?;
    let mut plain = metal(scene)?;
    plain.set_probe(false)?;
    for r in [&mut sampled, &mut plain] {
        r.force_image_form(image_form);
    }
    let (d_sampled, d_plain) = (sampled.device().retain(), plain.device().retain());
    let mut rs: [BTreeMap<FillId, RasterId>; 2] = [BTreeMap::new(), BTreeMap::new()];
    let mut target = Target::new(size);

    // Full redraw.
    let b_full = format!("render/{scene}/full redraw; b2b warm; sampled");
    let b_full_plain = format!("render/{scene}/full redraw; b2b warm; no markers");
    full(&mut sampled, &mut rs[0], &mut target, sc, tile)?;
    check_equal(&b_full, target.as_bytes(), &cpu)?;
    full(&mut plain, &mut rs[1], &mut target, sc, tile)?;
    check_equal(&b_full_plain, target.as_bytes(), &cpu)?;
    let sampled_items = checked_items(&b_full, &sampled, image_form)?;
    let plain_items = checked_items(&b_full_plain, &plain, image_form)?;
    h.block(
        b_full,
        Pace::B2b,
        samples,
        &d_sampled,
        &mut FrameFn(|| {
            full(&mut sampled, &mut rs[0], &mut target, sc, tile)?;
            render_measures(&mut sampled)
        }),
        sampled_items.clone(),
    )?;
    h.block(
        b_full_plain,
        Pace::B2b,
        samples,
        &d_plain,
        &mut FrameFn(|| {
            full(&mut plain, &mut rs[1], &mut target, sc, tile)?;
            Ok(plain_measures(&mut plain))
        }),
        plain_items.clone(),
    )?;

    // Retained, whole surface.
    let frames: Vec<_> = rs
        .iter()
        .map(|r| {
            whole
                .to_frame(r)
                .map_err(|f| format!("no raster for {f:?}"))
        })
        .collect::<Result<_, _>>()?;
    let b_ret = format!("render/{scene}/retained whole surface; b2b warm; sampled");
    let b_ret_plain = format!("render/{scene}/retained whole surface; b2b warm; no markers");
    sampled
        .render(&frames[0], tile, &mut target)
        .map_err(|e| format!("{b_ret}: {e:?}"))?;
    check_equal(&b_ret, target.as_bytes(), &cpu)?;
    plain
        .render(&frames[1], tile, &mut target)
        .map_err(|e| format!("{b_ret_plain}: {e:?}"))?;
    check_equal(&b_ret_plain, target.as_bytes(), &cpu)?;
    sampled.take_render_times();
    plain.take_render_times();
    h.block(
        b_ret.clone(),
        Pace::B2b,
        samples,
        &d_sampled,
        &mut FrameFn(|| {
            sampled
                .render(&frames[0], tile, &mut target)
                .map_err(|e| format!("{e:?}"))?;
            render_measures(&mut sampled)
        }),
        sampled_items,
    )?;
    h.block(
        b_ret_plain,
        Pace::B2b,
        samples,
        &d_plain,
        &mut FrameFn(|| {
            plain
                .render(&frames[1], tile, &mut target)
                .map_err(|e| format!("{e:?}"))?;
            Ok(plain_measures(&mut plain))
        }),
        plain_items,
    )?;
    let keys = sampled.key_log();
    let note = format!(
        "{} candidates, passes {:?}; keys marked solid {}, keys skipped {}",
        keys.candidates,
        keys.passes
            .iter()
            .map(|p| p.sort_passes)
            .collect::<Vec<_>>(),
        sampled.solid_keys(),
        sampled.keys_skipped()
    );
    if let Some(b) = h.blocks.iter_mut().rev().find(|b| b.name == b_ret) {
        b.items.push(("note".to_string(), note));
    }
    composite_part(h, scene, &desc, &mut sampled, &rs[0], &mut target)
}

// -------------------------------------------------------- composite

/// The tile classes, by the key range a tile has after the opaque skip.
const CLASSES: [&str; 4] = [
    "no key",
    "solid key only",
    "1 to 4 keys",
    "more than 4 keys",
];

/// The `composite` blocks of `scene`: retained renders whose damage is
/// one class's tiles alone, one tile, and two tiles at opposite corners.
fn composite_part(
    h: &mut Host<'_>,
    scene: &str,
    desc: &SceneDesc,
    r: &mut MetalRenderer,
    rasters: &BTreeMap<FillId, RasterId>,
    target: &mut Target,
) -> Result<(), String> {
    let (tile, samples) = (h.tile(), h.params.b2b_samples);
    let size: SurfaceSize = desc.frame.size;
    let whole = with_damage(desc, vec![Rect::of_surface(size)]);
    // The staged model's pool, a raster per fill, and its key ranges.
    let mut pool = RasterPool::default();
    let mut header_of: BTreeMap<RasterId, u32> = BTreeMap::new();
    for (id, fill) in &desc.fills {
        let f = spinext_core::prepare(fill).map_err(|e| format!("prepare: {e:?}"))?;
        let (raster, _) = rasterize(&segments_of(&f), rule_word(f.rule));
        header_of.insert(rasters[id], pool.add(raster));
    }
    let frame = whole
        .to_frame(rasters)
        .map_err(|f| format!("no raster for {f:?}"))?;
    let tables = frame_tables(&frame, |id| header_of[&id]);
    let view = pool.view();
    let damage = Damage::of(&frame.damage, tile, size);
    let items = place_items(&tables, view.headers, &damage, tile, size);
    let key = frame_key(&tables, &items, &damage);
    let placed = place_solid(&items, &tables, &view, &damage, tile, size, key);
    let sorted = sort_packed(&placed.keys, key);
    let ranges = segment_solid(&sorted, &placed.records, &damage, key, tile);
    let t = tile.pixels();
    let mut tiles: [Vec<Rect>; 4] = Default::default();
    for ty in damage.ty0..damage.ty0 + damage.height() {
        for tx in damage.tx0..damage.tx0 + damage.width() {
            let range = ranges[damage.index(tx, ty)];
            let n = range.end - range.start;
            let solid_only = n == 1
                && is_marked(
                    &placed.records,
                    key.unpack(sorted[range.start as usize]).record,
                    tile,
                );
            let class = match n {
                0 => 0,
                _ if solid_only => 1,
                1..=4 => 2,
                _ => 3,
            };
            let (x, y) = ((tx * t) as i32, (ty * t) as i32);
            tiles[class].push(Rect::new(x, y, x + t as i32, y + t as i32));
        }
    }
    // Two baselines: one tile, and two tiles at opposite corners, whose box
    // is the whole surface.
    let tile_rect = |tx: u32, ty: u32| {
        let (x, y) = ((tx * t) as i32, (ty * t) as i32);
        Rect::new(x, y, x + t as i32, y + t as i32)
    };
    let (w, hh) = (
        damage.tx0 + damage.width() - 1,
        damage.ty0 + damage.height() - 1,
    );
    let mut damages: Vec<(String, Vec<Rect>)> = vec![
        ("one tile".to_owned(), vec![tile_rect(w / 2, hh / 2)]),
        (
            "two corner tiles, box the whole surface".to_owned(),
            vec![tile_rect(0, 0), tile_rect(w, hh)],
        ),
    ];
    damages.extend(
        CLASSES
            .iter()
            .zip(tiles)
            .filter(|(_, r)| !r.is_empty())
            .map(|(c, r)| (format!("{c} ({} tiles)", r.len()), r)),
    );
    let device = r.device().retain();
    for (class, rects) in damages {
        let block = format!(
            "composite/{scene}: {class}/retained; damage the class's tiles alone; b2b warm; sampled"
        );
        let d = with_damage(desc, rects);
        let frame = d
            .to_frame(rasters)
            .map_err(|f| format!("no raster for {f:?}"))?;
        let cpu = cpu_bytes(&d, tile)?;
        *target = Target::new(size);
        r.render(&frame, tile, target)
            .map_err(|e| format!("{block}: {e:?}"))?;
        check_equal(&block, target.as_bytes(), &cpu)?;
        let items = checked_items(&block, r, h.params.image_form)?;
        r.take_render_times();
        h.block(
            block,
            Pace::B2b,
            samples,
            &device,
            &mut FrameFn(|| {
                r.render(&frame, tile, target)
                    .map_err(|e| format!("{e:?}"))?;
                let mut m = render_measures(r)?;
                m.rows.retain(|(n, _)| {
                    matches!(
                        n.as_str(),
                        "composite" | "gpu_cb" | "place" | "sort" | "segment"
                    )
                });
                Ok(m)
            }),
            items,
        )?;
    }
    Ok(())
}

// ------------------------------------------------------------ paced

/// Wall and thread CPU time of `f`, as rows `{name}_wall` and
/// `{name}_cpu`, microseconds; with `--busy-loop`, the test aid's spin
/// for `name` ([`super::busy`]) runs after `f`, inside the span.
fn span<R>(name: &str, rows: &mut Vec<(String, f64)>, f: impl FnOnce() -> R) -> R {
    let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
    let t0 = Instant::now();
    let r = f();
    super::busy::spin(name, t0);
    let wall = t0.elapsed().as_secs_f64() * 1e6;
    let c1 = crate::profile::thread_cpu_ns().unwrap_or(0);
    rows.push((format!("{name}_wall"), wall));
    rows.push((format!("{name}_cpu"), c1.saturating_sub(c0) as f64 / 1e3));
    r
}

/// The stage set's 16.7 ms blocks on Glyph's retained whole-surface
/// frame: `render()` (with copy back); `render_in_place()` and its wait,
/// then the whole target's copy (`InPlace::pixels`); and, with no GPU
/// work, a copy of the frame's bytes into a `Target` in rows per tile,
/// as `render()` copies the damaged tiles. 30 paced frames first.
pub(super) fn stage_paced_part(h: &mut Host<'_>) -> Result<(), String> {
    let (size, tile, samples) = (h.size(), h.tile(), h.params.b2b_samples);
    let desc = multiapp("glyph", size)?;
    let whole = with_damage(&desc, vec![Rect::of_surface(size)]);
    let cpu = cpu_bytes(&whole, tile)?;
    let (ids, list) = prepared(&desc)?;
    let head = "paced/glyph retained whole surface/16.7ms; 30 paced frames first";
    let image_form = h.params.image_form;
    let mut r = metal(head)?;
    r.set_probe(false)?;
    r.force_image_form(image_form);
    let device = r.device().retain();
    let rasters = rasterize_scene(&mut r, &ids, &list)?;
    let frame = whole
        .to_frame(&rasters)
        .map_err(|f| format!("no raster for {f:?}"))?;
    let mut target = Target::new(size);
    let pace = Pace::Paced {
        period_ns: STAGE_PACED_PERIOD_NS,
        warmup: STAGE_PACED_WARMUP,
    };

    let block = format!("{head}/render");
    r.render(&frame, tile, &mut target)
        .map_err(|e| format!("{block}: {e:?}"))?;
    check_equal(&block, target.as_bytes(), &cpu)?;
    let items = checked_items(&block, &r, image_form)?;
    r.take_render_times();
    h.block(
        block,
        pace,
        samples,
        &device,
        &mut FrameFn(|| {
            let mut rows = Vec::new();
            span("render", &mut rows, || r.render(&frame, tile, &mut target))
                .map_err(|e| format!("{e:?}"))?;
            let t = r.take_render_times();
            Ok(FrameOut {
                rows,
                gpu: gpu_span(&t),
                traced: None,
            })
        }),
        items.clone(),
    )?;

    let block = format!("{head}/in_place");
    {
        let token = r
            .render_in_place(&frame, tile, &frame.damage)
            .map_err(|e| format!("{block}: {e:?}"))?;
        token.wait();
        check_equal(&block, &token.pixels(), &cpu)?;
    }
    r.take_render_times();
    h.block(
        block,
        pace,
        samples,
        &device,
        &mut FrameFn(|| {
            let mut rows = Vec::new();
            let token = span("in_place_wait", &mut rows, || {
                let t = r.render_in_place(&frame, tile, &frame.damage);
                if let Ok(t) = &t {
                    t.wait();
                }
                t
            })
            .map_err(|e| format!("{e:?}"))?;
            let px = span("pixels", &mut rows, || token.pixels());
            std::hint::black_box(&px);
            drop(token);
            let t = r.take_render_times();
            Ok(FrameOut {
                rows,
                gpu: gpu_span(&t),
                traced: None,
            })
        }),
        items,
    )?;

    let (w, hgt, t) = (
        size.width as usize,
        size.height as usize,
        tile.pixels() as usize,
    );
    let mut dst = Target::new(size);
    h.block(
        format!("{head}/copy"),
        pace,
        samples,
        &device,
        &mut FrameFn(|| {
            let mut rows = Vec::new();
            span("tile_copy", &mut rows, || {
                let bytes = dst.as_bytes_mut();
                for ty in 0..hgt.div_ceil(t) {
                    for tx in 0..w.div_ceil(t) {
                        for y in ty * t..((ty + 1) * t).min(hgt) {
                            let a = 4 * (y * w + tx * t);
                            let b = 4 * (y * w + ((tx + 1) * t).min(w));
                            bytes[a..b].copy_from_slice(&cpu[a..b]);
                        }
                    }
                }
                std::hint::black_box(&dst);
            });
            Ok(FrameOut {
                rows,
                gpu: None,
                traced: None,
            })
        }),
        pixels_item("no GPU frame"),
    )
}
