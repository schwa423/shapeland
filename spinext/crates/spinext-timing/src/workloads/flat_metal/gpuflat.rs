// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017 step g5: the unit `frame-gpuflat-metal:{scene}`
//! ([`super::super::FLAT_FRAME_GPU_UNITS`]), one block
//! ([`super::super::frame_gpuflat_block`]): the `frame-flat-metal` frames
//! of its scene ([`super`]) drawn through `FlatRenderer` on `metal`, in
//! place at T16, back to back, warm.
//!
//! **Setup, not timed.** The block's fills, templates and flattened paths
//! are `frame-flat-metal`'s ([`super::text_source`],
//! [`super::bench_source`]): each path flattened once at the level the
//! flat units use. Each flattened path is uploaded once (`upload_flat`,
//! its figures by `validate_flat`); a path whose flattening or upload
//! failed is kept as its error.
//!
//! **A timed frame**, of scale or view i (alternating from the first,
//! warm-up frames included): (1) for every fill in the batch's order, its
//! path's figures placed by `place_figures` (M and t as the flat units
//! give `place`) and the placement checked by `validate_placed` (its
//! `PlacedBounds`), as the demo's closure will run both; (2)
//! `rasterize_placed_all` of the placed fills, then `rasterize_all` of the
//! others, if any; (3) the ids written into the frame in batch order and
//! `render_in_place` of the whole surface; (4) `wait()`; (5) the frame's
//! rasters released. Nothing is uploaded to or released from the flat
//! store in a frame. A fill that is not placed (its path's flattening or
//! upload failed, `place_figures` refused or rejected it, or
//! `validate_placed` did) or that the builder clips is prepared as the
//! flat units prepare it, inside step (1): by `spinext_core::prepare` for
//! the text scenes, by the block's `Preparer` (or the clipper, for a
//! clipped fill) for the bench scenes. Rows as `frame-flat-metal`'s:
//! `prepare_wall` is step (1).
//!
//! **Before timing**, for each scale or view, the frame `metal` draws
//! through `FlatRenderer` must equal byte for byte the frame `simd` draws
//! from the `frame-flat-metal` block's fills (`place` and
//! `transform_flat` on the same flattened paths); a difference stops the
//! block. The flush log of that frame gives the flush items. After the
//! block the last timed frame's pixels must hash as its scale's or
//! view's, and after a `flush()` the renderer's `bound_overflows` must be
//! 0 (it is the item `bound_overflows`; the renderer itself panics when it
//! reads an overflow word that is not 0).

use std::time::Instant;

use objc2::Message;
use spinext_core::flat::{FlatFigures, place_figures, validate_flat, validate_placed};
use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{Error, Placed, PreparedFill, RasterId, Renderer, SurfaceSize, Transform};
use spinext_metal::renderer::testing::{FlushLog, Hooks};
use spinext_metal::renderer::{InPlace, MetalRenderer};

use super::{
    Items, Source, TILE, Template, bench_source, frames_of, labels, sha256, simd_bytes, text_source,
};
use crate::workloads::flat::Fallbacks;
use crate::workloads::flat_bench::{entry_placements, first_preparation, load};
use crate::workloads::host::{FrameOut, Frames, Host, Pace};
use crate::workloads::stages::plain_measures;
use crate::workloads::{frame_gpuflat_block, is_flat_bench};

/// How fill k of a scale's or view's batch is made in a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Make {
    /// Placed: the index of its flattened path, `place`'s M and t.
    Placed {
        path: usize,
        m: Transform,
        t: [f64; 2],
    },
    /// Clipped by the builder: prepared as the flat units prepare it.
    Clipped,
}

/// One flattened path as the block holds it: its id and figures, or the
/// error of its flattening or upload.
type Upload = Result<(FlatId, FlatFigures), Error>;

/// One frame's fills: the placed ones, the others prepared, and for each
/// fill in batch order whether it is placed.
#[derive(Debug, Default)]
struct Batch {
    placed: Vec<(FlatId, Placed)>,
    first: Vec<PreparedFill>,
    is_placed: Vec<bool>,
}

/// What [`GpuFrames::batch`] counts when asked: the fills not placed by
/// error or refusal, and Σ P and Σ I of the placed ones.
#[derive(Debug, Default)]
struct Tally {
    fallbacks: Fallbacks,
    pieces: u64,
    items: u64,
}

/// The ids of a batch in its order: `placed` (in order) where
/// `is_placed`, else `first` (in order). An error when the counts
/// disagree.
fn merge_ids(
    is_placed: &[bool],
    placed: Vec<RasterId>,
    first: Vec<RasterId>,
) -> Result<Vec<RasterId>, String> {
    let wanted = is_placed.iter().filter(|&&p| p).count();
    if wanted != placed.len() || is_placed.len() - wanted != first.len() {
        return Err(format!(
            "{} placed and {} other ids for {wanted} placed fills of {}",
            placed.len(),
            first.len(),
            is_placed.len()
        ));
    }
    let (mut p, mut f) = (placed.into_iter(), first.into_iter());
    Ok(is_placed
        .iter()
        .map(|&x| if x { p.next() } else { f.next() }.expect("counted"))
        .collect())
}

impl Source {
    /// The flattened paths of a `frame-flat-metal` source.
    fn flats(&self) -> Option<&[Result<spinext_core::FlatPath, Error>]> {
        match self {
            Source::Text { flats, .. } | Source::Bench { flats, .. } => flats.as_deref(),
        }
    }

    /// How each fill of scale or view `i` is made.
    fn makes(&self, i: usize) -> Vec<Make> {
        match self {
            Source::Text { fills, .. } => fills[i]
                .iter()
                .enumerate()
                .map(|(k, f)| Make::Placed {
                    path: k,
                    m: f.transform,
                    t: [0.0, 0.0],
                })
                .collect(),
            Source::Bench { per_view, .. } => entry_placements(&per_view[i])
                .map(|e| e.map_or(Make::Clipped, |(path, m, t)| Make::Placed { path, m, t }))
                .collect(),
        }
    }

    /// Fill `k` of scale or view `i` prepared as the flat units prepare a
    /// fill they do not place.
    fn first_preparation(&mut self, i: usize, k: usize) -> Result<PreparedFill, String> {
        match self {
            Source::Text { fills, .. } => {
                spinext_core::prepare(&fills[i][k]).map_err(|e| format!("prepare: {e:?}"))
            }
            Source::Bench {
                per_view, preparer, ..
            } => first_preparation(&per_view[i], k, preparer),
        }
    }
}

/// A block's state between frames.
struct GpuFrames {
    r: MetalRenderer,
    source: Source,
    uploads: Vec<Upload>,
    makes: [Vec<Make>; 2],
    templates: [Template; 2],
    /// Frames run so far, warm-up included; frame n is of index n % 2.
    frames: usize,
    /// The last frame's index, batch and render, dropped in the next
    /// frame's setup.
    last: Option<(usize, Batch, InPlace)>,
    /// The ids of the rasters the last frame made and released.
    released: Vec<RasterId>,
}

impl GpuFrames {
    /// The batch of scale or view `i`, as the module's step (1) makes it;
    /// counted into `tally` when given.
    fn batch(&mut self, i: usize, mut tally: Option<&mut Tally>) -> Result<Batch, String> {
        let n = self.makes[i].len();
        let mut b = Batch {
            placed: Vec::with_capacity(n),
            first: Vec::new(),
            is_placed: Vec::with_capacity(n),
        };
        for k in 0..n {
            let second = match self.makes[i][k] {
                Make::Placed { path, m, t } => Some(match &self.uploads[path] {
                    Ok((id, fig)) => place_figures(fig, m, t)
                        .and_then(|p| validate_placed(fig, &p).map(|bounds| (*id, p, bounds))),
                    Err(e) => Err(*e),
                }),
                Make::Clipped => None,
            };
            match second {
                Some(Ok((id, p, bounds))) => {
                    if let Some(t) = tally.as_deref_mut() {
                        t.pieces = t.pieces.saturating_add(bounds.pieces);
                        t.items = t.items.saturating_add(bounds.items);
                    }
                    b.placed.push((id, p));
                    b.is_placed.push(true);
                }
                other => {
                    if let (Some(Err(e)), Some(t)) = (&other, tally.as_deref_mut()) {
                        t.fallbacks.count(e);
                    }
                    b.first.push(self.source.first_preparation(i, k)?);
                    b.is_placed.push(false);
                }
            }
        }
        Ok(b)
    }

    /// The module's step (2): the batch's rasters, in its order.
    fn rasterize(&mut self, b: &Batch) -> Result<Vec<RasterId>, String> {
        let placed = self
            .r
            .rasterize_placed_all(&b.placed)
            .map_err(|e| format!("{e:?}"))?;
        let first = if b.first.is_empty() {
            Vec::new()
        } else {
            self.r
                .rasterize_all(&b.first)
                .map_err(|e| format!("{e:?}"))?
        };
        merge_ids(&b.is_placed, placed, first)
    }

    /// One frame of scale or view `i`, untimed: the batch (counted into
    /// `tally`), rasterized, rendered in place, waited for, the rasters
    /// released; the pixels and the render's flush log.
    fn draw(&mut self, i: usize, tally: &mut Tally) -> Result<(Vec<u8>, FlushLog), String> {
        let b = self.batch(i, Some(tally))?;
        let ids = self.rasterize(&b)?;
        let frame = self.templates[i].bind(&ids);
        let token = self
            .r
            .render_in_place(frame, TILE, &frame.damage)
            .map_err(|e| format!("render: {e:?}"))?;
        let log = self.r.flush_log();
        let pixels = token.pixels();
        drop(token);
        for id in ids {
            self.r.release(id).map_err(|e| format!("{e:?}"))?;
        }
        self.r.take_render_times();
        Ok((pixels, log))
    }
}

impl Frames for GpuFrames {
    fn setup(&mut self) -> Result<(), String> {
        self.last = None;
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let i = self.frames % 2;
        self.frames += 1;
        let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
        let t0 = Instant::now();
        let b = self.batch(i, None)?;
        let t1 = Instant::now();
        let ids = self.rasterize(&b)?;
        let t2 = Instant::now();
        let frame = self.templates[i].bind(&ids);
        let token = self
            .r
            .render_in_place(frame, TILE, &frame.damage)
            .map_err(|e| format!("render: {e:?}"))?;
        let t3 = Instant::now();
        token.wait();
        let t4 = Instant::now();
        for &id in &ids {
            self.r.release(id).map_err(|e| format!("{e:?}"))?;
        }
        let t5 = Instant::now();
        // The test aid's spin (`--busy-loop`), inside the timed region.
        crate::workloads::busy::spin("frame", t0);
        let wall = t0.elapsed().as_secs_f64() * 1e6;
        let c1 = crate::profile::thread_cpu_ns().unwrap_or(0);
        self.last = Some((i, b, token));
        self.released = ids;
        let us = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1e6;
        let mut out = plain_measures(&mut self.r);
        let gpu = std::mem::take(&mut out.rows);
        out.rows = vec![
            ("frame_wall".to_string(), wall),
            ("frame_cpu".to_string(), c1.saturating_sub(c0) as f64 / 1e3),
            ("prepare_wall".to_string(), us(t0, t1)),
            ("rasterize_wall".to_string(), us(t1, t2)),
            ("render_wall".to_string(), us(t2, t3)),
            ("wait_wall".to_string(), us(t3, t4)),
            ("release_wall".to_string(), us(t4, t5)),
        ];
        out.rows.extend(gpu);
        Ok(out)
    }
}

/// The block's state, items and pixel hashes from a `frame-flat-metal`
/// source: every flattened path uploaded, each scale's or view's frame
/// drawn once through `FlatRenderer` and checked against `simd`'s frame
/// of the source's own fills, with the items the module lists. `scene`
/// names the item labels; `size` is the surface.
fn build(
    scene: &str,
    source: Source,
    templates: [Template; 2],
    mut items: Items,
    size: SurfaceSize,
) -> Result<(GpuFrames, Items, [String; 2]), String> {
    let mut r = MetalRenderer::new().ok_or("no Metal device")?;
    // design/019 section 7: no early flush in these groups' units, so that
    // both sides of a chains pair rasterize as one flush in the frame.
    r.set_early(false);
    r.set_probe(false)?;
    let flats = source.flats().ok_or("a source without flattened paths")?;
    let uploads: Vec<Upload> = flats
        .iter()
        .map(|f| {
            let f = f.as_ref().map_err(|e| *e)?;
            let figures = validate_flat(f)?;
            Ok((r.upload_flat(f)?, figures))
        })
        .collect();
    let uploaded = uploads.iter().filter(|u| u.is_ok()).count();
    let makes = [source.makes(0), source.makes(1)];
    let mut w = GpuFrames {
        r,
        source,
        uploads,
        makes,
        templates,
        frames: 0,
        last: None,
        released: Vec::new(),
    };
    items.insert(
        0,
        (
            "pixels".to_string(),
            "equal to simd from place and transform_flat on the same flattened paths, at both \
             scales or views"
                .to_string(),
        ),
    );
    items.push(("uploaded_paths".to_string(), uploaded.to_string()));
    let mut hashes = [String::new(), String::new()];
    let mut late = Vec::new();
    for (i, label) in labels(scene).iter().enumerate() {
        let mut tally = Tally::default();
        let (got, log) = w.draw(i, &mut tally)?;
        let fills = w.makes[i].len();
        let first = fills - w.makes[i].iter().filter(|m| **m != Make::Clipped).count();
        let not_placed = first
            + tally.fallbacks.refused.iter().sum::<usize>()
            + tally.fallbacks.errors.values().sum::<usize>();
        let placed = fills - not_placed;
        if log.fills as usize != fills {
            return Err(format!(
                "{label}: the flush rasterized {} fills, the batch has {fills}",
                log.fills
            ));
        }
        let mut push = |k: &str, v: String| items.push((format!("{k}_{label}"), v));
        push("placed_fills", placed.to_string());
        push("refused", tally.fallbacks.refused_item());
        push("errors", tally.fallbacks.errors_item());
        push("pieces_bound", tally.pieces.to_string());
        push("items_bound", tally.items.to_string());
        push("flush_fills", log.fills.to_string());
        push("flat_fills", log.flat_fills.to_string());
        push("flat_chains", log.flat_chains.to_string());
        push("chains", log.chains.to_string());
        push(
            "cpu_fallback_fills",
            placed.saturating_sub(log.flat_fills as usize).to_string(),
        );
        push("dispatches", log.dispatches.to_string());
        push("command_buffers", log.command_buffers.to_string());
        let (list, _) = w.source.outputs(i)?;
        let want = simd_bytes(&w.templates[i], &list, size)?;
        if got != want {
            let n = got
                .chunks(4)
                .zip(want.chunks(4))
                .filter(|(a, b)| a != b)
                .count();
            return Err(format!("metal differs from simd at {label} at {n} pixels"));
        }
        hashes[i] = sha256(&got)?;
        late.push((format!("pixels_sha256_{label}"), hashes[i].clone()));
    }
    items.extend(late);
    Ok((w, items, hashes))
}

/// The untimed results of `scene`'s block: its state, its items and the
/// pixels' hash of each scale or view. `size` is the text scenes'
/// surface.
fn gpuflat_setup(
    scene: &str,
    size: SurfaceSize,
) -> Result<(GpuFrames, Items, [String; 2]), String> {
    let frames = frames_of(scene);
    let (source, templates, mut items, size) = if is_flat_bench(scene) {
        bench_source(load(scene)?, frames, true)?
    } else {
        let (s, t, i) = text_source(scene, size, true)?;
        (s, t, i, size)
    };
    items.push(("timed_frames".to_string(), frames.to_string()));
    build(scene, source, templates, items, size)
}

/// The unit `frame-gpuflat-metal:{scene}`: its block, as the module says,
/// back to back, probes before and after the block only.
pub(in crate::workloads) fn gpuflat_part(h: &mut Host<'_>, scene: &str) -> Result<(), String> {
    let block = frame_gpuflat_block(scene);
    let fail = |e: String| format!("{block}: {e}");
    let (mut w, items, hashes) = gpuflat_setup(scene, h.size()).map_err(fail)?;
    let device = w.r.device().retain();
    let frames = frames_of(scene);
    h.block(block.clone(), Pace::B2b, frames, &device, &mut w, items)?;
    let (i, _, token) = w.last.take().ok_or_else(|| fail("no timed frame".into()))?;
    let again = sha256(&token.pixels()).map_err(fail)?;
    drop(token);
    if again != hashes[i] {
        return Err(fail(format!(
            "the last timed frame's pixels at {} hash to {again}, the setup frame's to {}",
            labels(scene)[i],
            hashes[i]
        )));
    }
    w.r.flush();
    let overflows = w.r.bound_overflows();
    if let Some(b) = h.blocks.last_mut() {
        b.items
            .push(("bound_overflows".to_string(), overflows.to_string()));
    }
    if overflows != 0 {
        return Err(fail(format!(
            "bound_overflows is {overflows} after the block"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    //! Mutations, run and restored (D-19): listed on each test.

    use super::*;
    use crate::demo::scenes::{BenchScene, Home, TIGER};
    use crate::workloads::bench::BenchKind;
    use crate::workloads::bench_blocks::bench_scene;
    use crate::workloads::flat_bench::with_views;
    use crate::workloads::{
        FLAT_FRAME_GPU_SCENES, FLAT_FRAME_GPU_UNITS, FLAT_FRAME_METAL_UNITS, FLAT_FRAMES,
        FRAME_METAL_PARIS_2048_FRAMES, FRAME_METAL_PARIS_FRAMES, Unit, frame_metal_block,
    };

    const SIZE: SurfaceSize = SurfaceSize::new(1280, 800);

    fn item<'a>(items: &'a [(String, String)], k: &str) -> &'a str {
        &items
            .iter()
            .find(|(n, _)| n == k)
            .unwrap_or_else(|| panic!("no item {k}"))
            .1
    }

    fn gpu(test: &str) -> bool {
        if std::env::var_os("SPINEXT_REQUIRE_METAL").is_none() {
            println!("SKIPPED: {test}: SPINEXT_REQUIRE_METAL is not set");
            return false;
        }
        true
    }

    /// `--blocks flat-frame-gpu` selects the 21 units, three per scene of
    /// the seven, each also by name, none in the default set; the first
    /// ten are `flat-frame-metal`'s units; the block names are distinct
    /// and name `metal in place T16`, and the new kind's names
    /// `FlatRenderer`.
    /// Mutation run: `parse_run_args` without the `flat-frame-gpu` arm:
    /// the argument was rejected and the test failed; restored.
    #[test]
    fn flat_frame_gpu_group_selects_the_units() {
        use crate::run::parse_run_args;
        let args = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let a = parse_run_args(&args(&["--out", "d", "--blocks", "flat-frame-gpu"])).unwrap();
        assert_eq!(a.units, FLAT_FRAME_GPU_UNITS);
        let metal: std::collections::HashSet<String> =
            FLAT_FRAME_METAL_UNITS.iter().map(|u| u.name()).collect();
        let ours = FLAT_FRAME_GPU_UNITS
            .iter()
            .filter(|u| metal.contains(&u.name()))
            .count();
        assert_eq!(ours, FLAT_FRAME_METAL_UNITS.len());
        let mut names = std::collections::HashSet::new();
        for scene in FLAT_FRAME_GPU_SCENES {
            let n = FLAT_FRAME_GPU_UNITS
                .iter()
                .filter(|u| u.name().ends_with(&format!(":{scene}")))
                .count();
            assert_eq!(n, 3, "{scene}");
        }
        for u in FLAT_FRAME_GPU_UNITS {
            let a = parse_run_args(&args(&["--out", "d", "--blocks", &u.name()])).unwrap();
            assert_eq!(a.units, [u]);
            let name = match u {
                Unit::FrameFlatMetal(s) => frame_metal_block(s, true),
                Unit::FramePrepareMetal(s) => frame_metal_block(s, false),
                Unit::FrameGpuFlatMetal(s) => {
                    let n = frame_gpuflat_block(s);
                    assert!(n.starts_with(&format!("frame-gpuflat-metal/{s}/")), "{n}");
                    assert!(n.contains("FlatRenderer"), "{n}");
                    n
                }
                _ => panic!("{u:?}"),
            };
            assert!(name.contains("/metal in place T16; "), "{name}");
            assert!(names.insert(name));
        }
        let d = parse_run_args(&args(&["--out", "d"])).unwrap();
        assert!(
            !d.units
                .iter()
                .any(|u| matches!(u, Unit::FrameGpuFlatMetal(_)))
        );
    }

    /// Paris at 2048 × 2048 takes its own count; the other scenes keep
    /// theirs.
    /// Mutation run: `frames_of` without its `paris-2048x2048` arm: the
    /// scene took 341 frames and the test failed; restored.
    #[test]
    fn frame_counts_per_scene() {
        assert_eq!(frames_of("paris-2048x2048"), FRAME_METAL_PARIS_2048_FRAMES);
        assert_eq!(frames_of("paris-1280x800"), FRAME_METAL_PARIS_FRAMES);
        assert_eq!(frames_of("tiger-2048x2048"), FLAT_FRAMES);
        assert_eq!(frames_of("glyph"), FLAT_FRAMES);
        assert_eq!(FRAME_METAL_PARIS_2048_FRAMES % 2, 1);
    }

    /// The ids of a batch come back in its order, placed and prepared
    /// interleaved; counts that disagree are an error.
    /// Mutation run: `merge_ids` taking `first` where `is_placed` (and
    /// `placed` elsewhere): `first` ran out, the merge panicked and the
    /// test failed; restored.
    #[test]
    fn ids_merge_in_batch_order() {
        let ids = |v: &[u32]| v.iter().map(|&k| RasterId(k)).collect::<Vec<_>>();
        let got = merge_ids(
            &[true, false, true, true, false],
            ids(&[1, 2, 3]),
            ids(&[10, 11]),
        )
        .unwrap();
        assert_eq!(got, ids(&[1, 10, 2, 3, 11]));
        assert_eq!(merge_ids(&[], vec![], vec![]).unwrap(), []);
        assert!(merge_ids(&[true, false], ids(&[1, 2]), ids(&[])).is_err());
        assert!(merge_ids(&[true], ids(&[1]), ids(&[2])).is_err());
    }

    /// Runs `n` frames of `w`, each after its setup, and checks that each
    /// frame's pixels hash as its index's setup frame's and that the
    /// renderer holds none of the frame's rasters; returns the indices
    /// and the first frame's row names.
    fn run_frames(w: &mut GpuFrames, hashes: &[String; 2], n: usize) -> (Vec<usize>, Vec<String>) {
        let mut seen = Vec::new();
        let mut rows = Vec::new();
        for k in 0..n {
            w.setup().unwrap();
            let out = w.frame().unwrap();
            if k == 0 {
                rows = out.rows.iter().map(|(r, _)| r.clone()).collect();
            }
            let (i, _, token) = w.last.as_ref().unwrap();
            assert_eq!(sha256(&token.pixels()).unwrap(), hashes[*i]);
            seen.push(*i);
            assert!(!w.released.is_empty());
            for &id in &w.released {
                assert!(matches!(
                    w.r.raster_value(id),
                    Err(Error::UnknownRaster { .. })
                ));
            }
        }
        (seen, rows)
    }

    const ROWS: [&str; 8] = [
        "frame_wall",
        "frame_cpu",
        "prepare_wall",
        "rasterize_wall",
        "render_wall",
        "wait_wall",
        "release_wall",
        "gpu_cb_plain",
    ];

    /// On the GPU (only with `SPINEXT_REQUIRE_METAL=1`): Glyph through
    /// `FlatRenderer`: the setup's frames equal `simd`'s (or the setup
    /// fails) and hash as `frame-flat-metal`'s; two setups give the same
    /// items; every fill is placed and every placed fill is a flat fill
    /// of the flush (none on the CPU), with Σ P and Σ I positive; the
    /// frames alternate from scale 1.0, each hashes as its scale's setup
    /// frame and leaves no raster held; the rows are the module's; no
    /// path is uploaded or released in a frame; no bound overflows.
    /// Mutation run: `Source::makes` giving every text fill scale 1.0's
    /// transform (`fills[0]` for `fills[i]`): at scale 1.1 `metal`
    /// differed from `simd`, the setup failed and the test failed;
    /// restored.
    #[test]
    fn text_frames_match_simd_and_the_flat_block() {
        if !gpu("text_frames_match_simd_and_the_flat_block") {
            return;
        }
        let (mut w, ia, ha) = gpuflat_setup("glyph", SIZE).unwrap();
        let (_, ib, hb) = gpuflat_setup("glyph", SIZE).unwrap();
        assert_eq!((&ia, &ha), (&ib, &hb));
        let (_, _, hf) = super::super::frame_metal_setup("glyph", SIZE, true).unwrap();
        assert_eq!(ha, hf);
        assert_ne!(ha[0], ha[1]);
        let fills = item(&ia, "fills").to_string();
        assert_eq!(item(&ia, "uploaded_paths"), fills);
        for label in ["1.0", "1.1"] {
            let k = |n: &str| format!("{n}_{label}");
            assert_eq!(item(&ia, &k("placed_fills")), fills);
            assert_eq!(item(&ia, &k("flat_fills")), fills);
            assert_eq!(item(&ia, &k("flush_fills")), fills);
            assert_eq!(item(&ia, &k("cpu_fallback_fills")), "0");
            assert_eq!(item(&ia, &k("errors")), "none");
            assert_eq!(
                item(&ia, &k("refused")),
                "level 0, range 0, origin 0, matrix 0, rows 0, budget 0"
            );
            assert!(item(&ia, &k("pieces_bound")).parse::<u64>().unwrap() > 0);
            assert!(item(&ia, &k("items_bound")).parse::<u64>().unwrap() > 0);
            assert!(item(&ia, &k("flat_chains")).parse::<u32>().unwrap() > 0);
        }
        let held: Vec<u64> = w
            .uploads
            .iter()
            .map(|u| w.r.flat_bytes(u.as_ref().unwrap().0).unwrap())
            .collect();
        let (seen, rows) = run_frames(&mut w, &ha, 4);
        assert_eq!(seen, [0, 1, 0, 1]);
        assert_eq!(rows, ROWS);
        let after: Vec<u64> = w
            .uploads
            .iter()
            .map(|u| w.r.flat_bytes(u.as_ref().unwrap().0).unwrap())
            .collect();
        assert_eq!(held, after);
        w.r.flush();
        assert_eq!(w.r.bound_overflows(), 0);
    }

    /// On the GPU (only with `SPINEXT_REQUIRE_METAL=1`): a bench-shaped
    /// scene written for the test (a stroke, an opacity group, a clip
    /// path), zoom views A and B, with its first path's flattening made
    /// to fail: that path's fills take the first preparation in both the
    /// reference and the block, counted as errors; the rest are placed
    /// and flat; the setup's frames equal `simd`'s; the frames alternate
    /// from view A and each hashes as its view's setup frame.
    /// Mutation run: `GpuFrames::batch` pushing a fill that is not placed
    /// onto `first` without its `is_placed` entry: the ids did not match
    /// the batch, the setup failed and the test failed; restored.
    #[test]
    fn bench_frames_with_a_failed_path_match_simd() {
        if !gpu("bench_frames_with_a_failed_path_match_simd") {
            return;
        }
        const SCENE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 80">
  <clipPath id="c"><rect x="10" y="40" width="30" height="30"/></clipPath>
  <rect x="5" y="5" width="40" height="30" fill="#c03020"/>
  <path d="M 50 10 C 90 0 95 40 60 45 Z" fill="#2050c0" stroke="#000" stroke-width="2"/>
  <g opacity="0.6"><circle cx="30" cy="55" r="18" fill="#20a040"/></g>
  <g clip-path="url(#c)"><circle cx="20" cy="50" r="12" fill="#a0a020"/></g>
</svg>"##;
        let dims = (320, 200);
        let scene = BenchScene {
            home: Home::SceneSize,
            ..TIGER
        };
        let (demo, home) = bench_scene(&scene, SCENE, dims).unwrap();
        let b = with_views(demo, home, dims, BenchKind::Zoom, "test").unwrap();
        let (mut source, templates, items, size) = bench_source(b, 9, true).unwrap();
        let Source::Bench {
            flats: Some(flats),
            per_view,
            ..
        } = &mut source
        else {
            panic!("a bench source with flattened paths")
        };
        flats[0] = Err(Error::InvalidFlatPath);
        let uses: Vec<usize> = per_view
            .iter()
            .map(|vf| {
                entry_placements(vf)
                    .filter(|e| matches!(e, Some((0, _, _))))
                    .count()
            })
            .collect();
        assert!(uses.iter().all(|&n| n > 0));
        let fills = [per_view[0].fill_count(), per_view[1].fill_count()];
        let (mut w, items, hashes) =
            build("tiger-320x200", source, templates, items, size).unwrap();
        assert_eq!(
            item(&items, "uploaded_paths"),
            (w.uploads.len() - 1).to_string()
        );
        for (i, label) in ["A", "B"].iter().enumerate() {
            let k = |n: &str| format!("{n}_{label}");
            assert_eq!(
                item(&items, &k("errors")),
                format!("InvalidFlatPath {}", uses[i])
            );
            let placed = (fills[i] - uses[i]).to_string();
            assert_eq!(item(&items, &k("placed_fills")), placed);
            assert_eq!(item(&items, &k("flat_fills")), placed);
            assert_eq!(item(&items, &k("flush_fills")), fills[i].to_string());
        }
        assert_ne!(hashes[0], hashes[1]);
        let (seen, rows) = run_frames(&mut w, &hashes, 3);
        assert_eq!(seen, [0, 1, 0]);
        assert_eq!(rows, ROWS);
        w.r.flush();
        assert_eq!(w.r.bound_overflows(), 0);
    }
}
