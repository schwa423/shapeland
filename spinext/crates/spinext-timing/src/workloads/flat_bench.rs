// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The second preparation on the demo's scenes (D-81): the units
//! `flatten:{scene}-{W}x{H}`, `place:{scene}-{W}x{H}` and
//! `prepare-alt:{scene}-{W}x{H}` for Tiger and Paris-30k at 1280 × 800
//! and 2048 × 2048 ([`super::FLAT_BENCH_UNITS`]). CPU only: the blocks do
//! no GPU work of their own (the host's calibration probes before and
//! after each block still run their kernel).
//!
//! **The fills.** A unit reads its scene's file as the `bench` units do
//! ([`super::bench::read_bench`]), loads it as the demo does
//! ([`super::bench_blocks::bench_scene`]) and takes the two views of a
//! zoom frame, [`BenchKind::Zoom`]'s A and B ([`scripted_views`]). For
//! each view, [`view_fills`] lists the fills the demo's frame builder
//! ([`build_frame_guarded`], what `Stage::build` calls) prepares in a zoom
//! frame, in its order: it places every instance and then every group
//! clip as that builder's full pass does, with the same functions
//! (`view::place` for the offset d and phase f, `Guard::around` for G,
//! `clip::transformed_box` for culling and the oversized test, the
//! phase's shift L⁻¹·f by `View::inverse_linear`), keeping one fill per
//! distinct (fill, phase, clip) as the raster cache keys them. At setup
//! the builder itself is run on each view with a renderer that records
//! the batch `rasterize_all` is given ([`Tap`]), and the fills' first
//! preparation must equal that batch fill for fill, bit for bit: so the
//! fills, their paths, transforms and translations are the demo's.
//!
//! **Translation.** `prepare` gets each fill as the builder gives it:
//! the anchored path shifted by L⁻¹·f, M = L (the shift made at setup,
//! outside the timed region). `place` gets the anchored path's
//! flattening, M = L and t = f. Both put a point p of the anchored path
//! at L·p + f relative to the raster's offset d.
//!
//! **Clipped fills.** A fill the builder clips against G (an oversized
//! fill) has a clipped path that differs per view, so it is not
//! flattened: in both the `place` and `prepare-alt` blocks it is prepared
//! as the builder prepares it, by `clip::clip_fill`, inside the timed
//! region, and counted per view (`fills_clipped_{A,B}`). None of the
//! four units' views clips a fill.
//!
//! - `flatten:`: each timed frame flattens every distinct anchored path
//!   of the fills of views A and B not clipped, once, at the level: the
//!   smallest power of two at least the larger ‖L‖_F of A and B.
//! - `place:`: the paths flattened at setup; each timed frame places and
//!   writes every fill of view A or of view B (`place` with the view's L
//!   and the fill's f, then `transform_flat`), alternating from frame to
//!   frame from A (warm-up frames included). A fill `place` refuses or
//!   rejects, or whose flattening failed, is prepared by
//!   `Preparer::prepare` inside the timed region and counted by kind.
//! - `prepare-alt:`: the same frames with every fill prepared by one
//!   `spinext_core::Preparer` held for the block, as the builder's
//!   retention layer lends one.
//!
//! Timed frames: [`super::FLAT_FRAMES`] for Tiger,
//! [`super::FLAT_BENCH_PARIS_FRAMES`] for Paris. Rows `prepare_wall` and
//! `prepare_cpu`, microseconds. Each block computes its outputs once
//! untimed for its items; the last timed frame's outputs are hashed
//! again, and a hash that differs is an error.
//!
//! On Tiger at 1280 × 800 only, the `place:` block's setup also renders
//! each view on `simd` twice through the builder, its batch replaced by
//! `place:`'s outputs and by `prepare-alt:`'s, and reports how many
//! pixels differ (`pixels_differing`); each frame must draw something
//! besides the background. No equality is expected.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use spinext_core::{
    Error, Fill, FlatPath, PreparedFill, Preparer, RasterId, RasterValue, Renderer, SurfaceSize,
    Target, TileSize, Transform, flatten, place, transform_flat,
};
use spinext_metal::metal::MTLCreateSystemDefaultDevice;
use spinext_simd::SimdRenderer;
use spinext_testkit::flat::level_for;
use spinext_testkit::flat_reference::frobenius;
use spinext_testkit::scene::{FillId, map_points};

use super::bench::{BENCH_SCENES_VAR, BenchKind, read_bench, scripted_views, unit_parts};
use super::bench_blocks::bench_scene;
use super::flat::{Fallbacks, flat_bytes, sha256};
use super::host::{FrameOut, Frames, Host, Pace};
use super::prepare::outputs_bytes;
use super::{
    FLAT_BENCH_PARIS_FRAMES, FLAT_FRAMES, flatten_bench_block, place_bench_block,
    prepare_alt_bench_block,
};
use crate::demo::clip::{self, OVERSIZED_PX, Region};
use crate::demo::frame::{DemoScene, RasterCache, build_frame_guarded};
use crate::demo::scenes;
use crate::demo::view::{self, Guard, View};

pub(super) mod counts;

/// The labels of views A and B in item names.
pub(super) const VIEW_LABELS: [&str; 2] = ["A", "B"];

/// The unit whose `place:` block checks the pixels (`cpu` takes about
/// 10 s a Paris frame, so Paris is not checked).
const PIXEL_UNIT: &str = "tiger-1280x800";

/// One fill a zoom frame prepares under one view.
#[derive(Clone, Debug)]
enum Entry {
    /// Prepared whole: `shifted` is the fill as the builder gives it to
    /// `prepare` (the anchored path shifted by L⁻¹·f, M = L); `phase` is
    /// f, `place`'s t; `flat` indexes the flattened anchored paths.
    Whole {
        shifted: Fill,
        phase: [f64; 2],
        flat: usize,
    },
    /// Clipped against G: the anchored fill, the shift L⁻¹·f and G's
    /// region, as the builder gives them to `clip::clip_fill`.
    Clipped {
        fill: Arc<Fill>,
        shift: [f64; 2],
        region: Region,
    },
}

/// The fills a zoom frame prepares under one view, in the builder's
/// order.
#[derive(Clone, Debug)]
pub(super) struct ViewFills {
    /// L as a 2×2 array, as `clip::clip_fill` takes it.
    l: [[f64; 2]; 2],
    /// L as a transform, `place`'s M.
    m: Transform,
    entries: Vec<Entry>,
    /// How many entries are clipped.
    pub(super) clipped: usize,
}

impl ViewFills {
    /// How many fills the view prepares.
    pub(super) fn fill_count(&self) -> usize {
        self.entries.len()
    }
}

/// A fill placed under a view before it becomes an [`Entry`]: its id,
/// its phase f, the shift L⁻¹·f, and G's region when it is clipped.
#[derive(Clone, Copy, Debug)]
struct Placed {
    fill: FillId,
    phase: [f64; 2],
    shift: [f64; 2],
    region: Option<Region>,
}

/// The fills the guarded builder prepares for `scene` under `view` on a
/// surface of `size` when its cache holds none of them (as in a zoom
/// frame, where L changes and every key with it), in its request order:
/// every instance, culled when its fill's transformed control-point box
/// misses G, then every group clip, never culled; a fill with no points
/// is skipped (a group clip with none is an error, as the builder's);
/// an oversized fill is clipped; one entry per distinct (fill, phase,
/// clip offset d − O).
fn view_fills(scene: &DemoScene, view: &View, size: SurfaceSize) -> Result<Vec<Placed>, String> {
    let m = view.matrix();
    let guard = Guard::around(view, (size.width, size.height));
    let g = guard
        .rect(view)
        .ok_or("the guard rectangle does not apply")?;
    let o = guard
        .origin(view)
        .ok_or("the guard rectangle does not apply")?;
    type Key = (FillId, [u64; 2], Option<[i64; 2]>);
    let mut seen: HashSet<Key> = HashSet::new();
    let mut out = Vec::new();
    let mut one = |fill: FillId, dx: i32, dy: i32, cull: bool| -> Result<bool, String> {
        let a = scene
            .anchors
            .get(&fill)
            .ok_or_else(|| format!("no anchor for {fill}"))?;
        let f = scene
            .desc
            .fills
            .get(&fill)
            .ok_or_else(|| format!("no {fill}"))?;
        if f.transform != Transform::IDENTITY {
            return Err(format!(
                "{fill} has a transform; the demo's fills have none"
            ));
        }
        let p = view::place(view, [a[0] + f64::from(dx), a[1] + f64::from(dy)])
            .ok_or_else(|| format!("no placement for {fill}"))?;
        let Some(b) = clip::transformed_box(&f.path, m) else {
            return Ok(false);
        };
        if b.iter().any(|v| v.is_nan()) {
            return Err(format!("{fill} has a point that is not finite"));
        }
        let c = [
            p.offset[0] as f64 + p.phase[0],
            p.offset[1] as f64 + p.phase[1],
        ];
        let misses = c[0] + b[2] < g[0] as f64
            || c[0] + b[0] > g[2] as f64
            || c[1] + b[3] < g[1] as f64
            || c[1] + b[1] > g[3] as f64;
        if cull && misses {
            return Ok(false);
        }
        let clipped = b.iter().any(|v| v.abs() > OVERSIZED_PX);
        let key = (
            fill,
            p.phase.map(f64::to_bits),
            clipped.then(|| [p.offset[0] - o[0], p.offset[1] - o[1]]),
        );
        if seen.insert(key) {
            out.push(Placed {
                fill,
                phase: p.phase,
                shift: view.inverse_linear(p.phase),
                region: clipped.then_some(Region {
                    guard: g,
                    origin: o,
                    offset: p.offset,
                }),
            });
        }
        Ok(true)
    };
    for inst in &scene.desc.frame.instances {
        one(inst.fill, inst.dx, inst.dy, true)?;
    }
    for (n, grp) in scene.desc.frame.groups.iter().enumerate() {
        if let Some(c) = grp.clip {
            let fill = FillId(c.raster.0);
            if !one(fill, c.dx, c.dy, false)? {
                return Err(format!("group {}: its clip {fill} has no points", n + 1));
            }
        }
    }
    Ok(out)
}

/// A renderer for the builder that records each batch `rasterize_all`
/// is given. Without an inner renderer it hands out ids and holds
/// nothing; with one, it passes the batch on, or in its place the
/// `substitute` (once, and only when the lengths agree; else the batch
/// itself, and `mismatch` is set).
struct Tap<'a> {
    inner: Option<&'a mut dyn Renderer>,
    substitute: Option<Vec<PreparedFill>>,
    batches: Vec<Vec<PreparedFill>>,
    mismatch: bool,
    next: u32,
}

impl<'a> Tap<'a> {
    fn recording() -> Tap<'a> {
        Tap {
            inner: None,
            substitute: None,
            batches: Vec::new(),
            mismatch: false,
            next: 0,
        }
    }

    fn substituting(inner: &'a mut dyn Renderer, fills: Vec<PreparedFill>) -> Tap<'a> {
        Tap {
            inner: Some(inner),
            substitute: Some(fills),
            ..Tap::recording()
        }
    }
}

impl Renderer for Tap<'_> {
    fn name(&self) -> &str {
        "tap"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        Ok(self.rasterize_all(std::slice::from_ref(fill))?[0])
    }

    fn rasterize_all(&mut self, fills: &[PreparedFill]) -> Result<Vec<RasterId>, Error> {
        self.batches.push(fills.to_vec());
        let sub = self.substitute.take();
        if sub.as_ref().is_some_and(|s| s.len() != fills.len()) {
            self.mismatch = true;
        }
        match &mut self.inner {
            Some(r) => match sub.filter(|s| s.len() == fills.len()) {
                Some(s) => r.rasterize_all(&s),
                None => r.rasterize_all(fills),
            },
            None => Ok(fills
                .iter()
                .map(|_| {
                    self.next += 1;
                    RasterId(self.next)
                })
                .collect()),
        }
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        match &mut self.inner {
            Some(r) => r.release(raster),
            None => Ok(()),
        }
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        match &mut self.inner {
            Some(r) => r.raster_value(raster),
            None => Err(Error::UnknownRaster {
                raster,
                instance: None,
            }),
        }
    }

    fn render(
        &mut self,
        frame: &spinext_core::Frame,
        tile: TileSize,
        t: &mut Target,
    ) -> Result<(), Error> {
        match &mut self.inner {
            Some(r) => r.render(frame, tile, t),
            None => Ok(()),
        }
    }
}

/// The batch the guarded builder gives `rasterize_all` for `scene` under
/// `view` with an empty cache.
fn stage_batch(
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
) -> Result<Vec<PreparedFill>, String> {
    let mut tap = Tap::recording();
    build_frame_guarded(
        scene,
        view,
        size,
        scene.background,
        &mut tap,
        &mut RasterCache::new(),
    )?;
    match <[_; 1]>::try_from(tap.batches) {
        Ok([b]) => Ok(b),
        Err(v) => Err(format!("the builder made {} batches, not one", v.len())),
    }
}

/// The frame the guarded builder builds for `scene` under `view` with an
/// empty cache on a renderer that holds nothing: its rasters are named
/// 1 to n in the order of the one batch `rasterize_all` is given, and n.
pub(super) fn stage_frame(
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
) -> Result<(spinext_core::Frame, usize), String> {
    let mut tap = Tap::recording();
    let built = build_frame_guarded(
        scene,
        view,
        size,
        scene.background,
        &mut tap,
        &mut RasterCache::new(),
    )?;
    match <[_; 1]>::try_from(tap.batches) {
        Ok([b]) => Ok((built.frame, b.len())),
        Err(v) => Err(format!("the builder made {} batches, not one", v.len())),
    }
}

/// A unit's scene and its fills: the zoom views A and B, each view's
/// fills, the distinct anchored fills flattened (those of entries not
/// clipped, in first use from view A then view B), and the level.
pub(super) struct BenchFills {
    pub(super) scene: DemoScene,
    pub(super) views: [View; 2],
    pub(super) size: SurfaceSize,
    pub(super) per_view: [ViewFills; 2],
    pub(super) paths: Vec<Arc<Fill>>,
    pub(super) level: f64,
    /// Where the scene file was found (`environment` or `compiled`).
    pub(super) source: &'static str,
}

/// Each view's fills, the paths to flatten and the level.
type ViewsFills = ([ViewFills; 2], Vec<Arc<Fill>>, f64);

/// The fills of each of `views` and the paths to flatten, as
/// [`BenchFills`] says.
fn fills_of(scene: &DemoScene, views: &[View; 2], size: SurfaceSize) -> Result<ViewsFills, String> {
    let mut index: std::collections::HashMap<FillId, usize> = Default::default();
    let mut paths: Vec<Arc<Fill>> = Vec::new();
    let mut per_view = Vec::new();
    let mut norm: f64 = 0.0;
    for v in views {
        let l = v.matrix();
        let m = Transform::new(l[0][0], l[0][1], l[1][0], l[1][1]);
        norm = norm.max(frobenius([m.m00, m.m01, m.m10, m.m11]));
        let mut entries = Vec::new();
        let mut clipped = 0;
        for p in view_fills(scene, v, size)? {
            let f = scene.desc.fills[&p.fill].clone();
            match p.region {
                Some(region) => {
                    clipped += 1;
                    entries.push(Entry::Clipped {
                        fill: f,
                        shift: p.shift,
                        region,
                    });
                }
                None => {
                    let flat = *index.entry(p.fill).or_insert_with(|| {
                        paths.push(f.clone());
                        paths.len() - 1
                    });
                    let s = p.shift;
                    let shifted = Fill {
                        path: map_points(&f.path, |q| {
                            spinext_core::Point::new(q.x + s[0], q.y + s[1])
                        }),
                        rule: f.rule,
                        transform: m,
                    };
                    entries.push(Entry::Whole {
                        shifted,
                        phase: p.phase,
                        flat,
                    });
                }
            }
        }
        per_view.push(ViewFills {
            l,
            m,
            entries,
            clipped,
        });
    }
    let per_view: [ViewFills; 2] = per_view.try_into().expect("two views");
    Ok((per_view, paths, level_for(norm)))
}

/// Loads `unit`'s scene and fills, and checks each view's first
/// preparation against the builder's own batch.
pub(super) fn load(unit: &str) -> Result<BenchFills, String> {
    let (name, dims) = unit_parts(unit).ok_or_else(|| format!("no bench unit {unit:?}"))?;
    let bench = scenes::find(name).ok_or_else(|| format!("no bench scene {name:?}"))?;
    let var = std::env::var_os(BENCH_SCENES_VAR);
    let (bytes, source) = read_bench(bench, var.as_deref())?;
    let text = String::from_utf8(bytes).map_err(|e| format!("scene {name}: {e}"))?;
    let (scene, home) = bench_scene(bench, &text, dims)?;
    drop(text);
    with_views(scene, home, dims, BenchKind::Zoom, source).map_err(|e| format!("{unit}: {e}"))
}

/// [`BenchFills`] of `scene` (home view `home`) on a surface of `dims`
/// for `kind`'s two views, each view's first preparation checked against
/// the builder's own batch.
pub(super) fn with_views(
    scene: DemoScene,
    home: View,
    dims: (u32, u32),
    kind: BenchKind,
    source: &'static str,
) -> Result<BenchFills, String> {
    let views = scripted_views(kind, home, dims).ok_or("no second view")?;
    let size = SurfaceSize::new(dims.0, dims.1);
    let (per_view, paths, level) = fills_of(&scene, &views, size)?;
    let mut preparer = Preparer::new();
    for (i, vf) in per_view.iter().enumerate() {
        let ours = prepare_view(vf, &mut preparer)?;
        let theirs = stage_batch(&scene, &views[i], size)?;
        if ours != theirs {
            let n = ours.len().min(theirs.len());
            let first = (0..n).find(|&k| ours[k] != theirs[k]).unwrap_or(n);
            return Err(format!(
                "view {}: the fills prepared ({}) differ from the builder's batch ({}) from fill \
                 {first}",
                VIEW_LABELS[i],
                ours.len(),
                theirs.len()
            ));
        }
    }
    Ok(BenchFills {
        scene,
        views,
        size,
        per_view,
        paths,
        level,
        source,
    })
}

/// One `prepare-alt` frame of a view: every entry prepared as the
/// builder prepares it.
pub(super) fn prepare_view(
    vf: &ViewFills,
    preparer: &mut Preparer,
) -> Result<Vec<PreparedFill>, String> {
    vf.entries
        .iter()
        .map(|e| match e {
            Entry::Whole { shifted, .. } => preparer
                .prepare(shifted)
                .map_err(|e| format!("prepare: {e:?}")),
            Entry::Clipped {
                fill,
                shift,
                region,
            } => clip::clip_fill(&fill.path, fill.rule, vf.l, *shift, region)
                .map(|c| c.fill)
                .map_err(|e| format!("clipping: {e}")),
        })
        .collect()
}

/// One `place` frame of a view: every entry not clipped placed with the
/// view's M and its f, then written by `transform_flat`; a refusal or
/// error, or a failed flattening, prepares the entry by `preparer` and
/// is counted; a clipped entry is prepared by the clipper.
pub(super) fn place_view(
    vf: &ViewFills,
    flats: &[Result<FlatPath, Error>],
    preparer: &mut Preparer,
) -> Result<(Vec<PreparedFill>, Fallbacks), String> {
    let mut fb = Fallbacks::default();
    let mut out = Vec::with_capacity(vf.entries.len());
    for e in &vf.entries {
        let pf = match e {
            Entry::Whole {
                shifted,
                phase,
                flat,
            } => {
                let second = match &flats[*flat] {
                    Ok(flat) => place(flat, vf.m, *phase).map(|p| transform_flat(flat, &p)),
                    Err(e) => Err(*e),
                };
                match second {
                    Ok(pf) => pf,
                    Err(e) => {
                        fb.count(&e);
                        preparer
                            .prepare(shifted)
                            .map_err(|e| format!("prepare: {e:?}"))?
                    }
                }
            }
            Entry::Clipped {
                fill,
                shift,
                region,
            } => {
                clip::clip_fill(&fill.path, fill.rule, vf.l, *shift, region)
                    .map_err(|e| format!("clipping: {e}"))?
                    .fill
            }
        };
        out.push(pf);
    }
    Ok((out, fb))
}

/// design/017 (`flat_bounds::bench_flat_fills`): the fills of `vf` not
/// clipped, as (index of their anchored path among the flattened paths,
/// `place`'s M, t), in the builder's order.
pub(super) fn whole_fills(
    vf: &ViewFills,
) -> impl Iterator<Item = (usize, Transform, [f64; 2])> + '_ {
    vf.entries.iter().filter_map(|e| match e {
        Entry::Whole { phase, flat, .. } => Some((*flat, vf.m, *phase)),
        Entry::Clipped { .. } => None,
    })
}

/// design/017 (`frame-gpuflat-metal`): every fill of `vf` in the builder's
/// order, as (index of its anchored path among the flattened paths,
/// `place`'s M, t) when it is not clipped, `None` when it is.
pub(super) fn entry_placements(
    vf: &ViewFills,
) -> impl Iterator<Item = Option<(usize, Transform, [f64; 2])>> + '_ {
    vf.entries.iter().map(|e| match e {
        Entry::Whole { phase, flat, .. } => Some((*flat, vf.m, *phase)),
        Entry::Clipped { .. } => None,
    })
}

/// design/017 (`frame-gpuflat-metal`): fill `k` of `vf` prepared as
/// [`place_view`] prepares a fill it does not place: a fill not clipped by
/// `preparer`, a clipped one by the clipper.
pub(super) fn first_preparation(
    vf: &ViewFills,
    k: usize,
    preparer: &mut Preparer,
) -> Result<PreparedFill, String> {
    match &vf.entries[k] {
        Entry::Whole { shifted, .. } => preparer
            .prepare(shifted)
            .map_err(|e| format!("prepare: {e:?}")),
        Entry::Clipped {
            fill,
            shift,
            region,
        } => clip::clip_fill(&fill.path, fill.rule, vf.l, *shift, region)
            .map(|c| c.fill)
            .map_err(|e| format!("clipping: {e}")),
    }
}

/// Every path of `paths` flattened at `level`, in order.
pub(super) fn flatten_paths(paths: &[Arc<Fill>], level: f64) -> Vec<Result<FlatPath, Error>> {
    paths
        .iter()
        .map(|f| flatten(&f.path, f.rule, level))
        .collect()
}

/// The rows of a frame, as the `flat` blocks give them.
fn rows(wall: f64, c0: u64, c1: u64) -> FrameOut {
    FrameOut {
        rows: vec![
            ("prepare_wall".to_string(), wall),
            (
                "prepare_cpu".to_string(),
                c1.saturating_sub(c0) as f64 / 1e3,
            ),
        ],
        gpu: None,
        traced: None,
    }
}

/// The `flatten` block's state between frames.
struct FlattenBench {
    paths: Vec<Arc<Fill>>,
    level: f64,
    last: Option<Vec<Result<FlatPath, Error>>>,
}

impl Frames for FlattenBench {
    fn setup(&mut self) -> Result<(), String> {
        self.last = None;
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
        let t0 = Instant::now();
        let out = flatten_paths(&self.paths, self.level);
        // The test aid's spin (`--busy-loop`), inside the timed region.
        super::busy::spin("flatten", t0);
        let wall = t0.elapsed().as_secs_f64() * 1e6;
        let c1 = crate::profile::thread_cpu_ns().unwrap_or(0);
        self.last = Some(out);
        Ok(rows(wall, c0, c1))
    }
}

/// The `place` and `prepare-alt` blocks' state between frames.
struct AltBench {
    per_view: [ViewFills; 2],
    /// The flattened paths (`place`), or none (`prepare-alt`).
    flats: Option<Vec<Result<FlatPath, Error>>>,
    preparer: Preparer,
    /// Frames run so far, warm-up included; frame n is of view n % 2.
    frames: usize,
    /// The last frame's view index and outputs, dropped in the next
    /// frame's setup.
    last: Option<(usize, Vec<PreparedFill>)>,
}

impl AltBench {
    fn outputs(&mut self, i: usize) -> Result<(Vec<PreparedFill>, Fallbacks), String> {
        match &self.flats {
            Some(flats) => place_view(&self.per_view[i], flats, &mut self.preparer),
            None => Ok((
                prepare_view(&self.per_view[i], &mut self.preparer)?,
                Fallbacks::default(),
            )),
        }
    }
}

impl Frames for AltBench {
    fn setup(&mut self) -> Result<(), String> {
        self.last = None;
        Ok(())
    }

    fn frame(&mut self) -> Result<FrameOut, String> {
        let i = self.frames % 2;
        self.frames += 1;
        let span = if self.flats.is_some() {
            "place"
        } else {
            "prepare-alt"
        };
        let c0 = crate::profile::thread_cpu_ns().unwrap_or(0);
        let t0 = Instant::now();
        let (out, _) = self.outputs(i)?;
        // The test aid's spin (`--busy-loop`), inside the timed region.
        super::busy::spin(span, t0);
        let wall = t0.elapsed().as_secs_f64() * 1e6;
        let c1 = crate::profile::thread_cpu_ns().unwrap_or(0);
        self.last = Some((i, out));
        Ok(rows(wall, c0, c1))
    }
}

/// A block's items, as `Host::block` takes them.
type Items = Vec<(String, String)>;

/// Timed frames of `unit`'s blocks.
fn frames_of(unit: &str) -> usize {
    if unit.starts_with("paris") {
        FLAT_BENCH_PARIS_FRAMES
    } else {
        FLAT_FRAMES
    }
}

/// The items every block of a unit carries: a note, the fills and
/// clipped fills per view, the level, the timed frames.
pub(super) fn common_items(b: &BenchFills, frames: usize) -> Items {
    let mut items = vec![(
        "note".to_string(),
        format!(
            "zoom views A and B alternating; the fills build_frame_guarded prepares, checked \
             against its rasterize_all batch; scene file {}",
            b.source
        ),
    )];
    for (vf, label) in b.per_view.iter().zip(VIEW_LABELS) {
        items.push((format!("fills_{label}"), vf.entries.len().to_string()));
        items.push((format!("fills_clipped_{label}"), vf.clipped.to_string()));
    }
    items.push(("level".to_string(), b.level.to_string()));
    items.push(("timed_frames".to_string(), frames.to_string()));
    items
}

/// The untimed results of a `flatten` block: its state, its items and
/// the outputs' hash.
fn flatten_setup(b: &BenchFills, frames: usize) -> Result<(FlattenBench, Items, String), String> {
    let first = flatten_paths(&b.paths, b.level);
    let stored: usize = first
        .iter()
        .filter_map(|r| r.as_ref().ok())
        .map(FlatPath::segment_count)
        .sum();
    let mut fb = Fallbacks::default();
    for e in first.iter().filter_map(|r| r.as_ref().err()) {
        fb.count(e);
    }
    let hash = sha256(&flat_bytes(&first))?;
    let mut items = common_items(b, frames);
    items.push(("paths_flattened".to_string(), b.paths.len().to_string()));
    items.push(("stored_segments".to_string(), stored.to_string()));
    items.push(("flatten_errors".to_string(), fb.errors_item()));
    items.push(("outputs_sha256".to_string(), hash.clone()));
    let w = FlattenBench {
        paths: b.paths.clone(),
        level: b.level,
        last: None,
    };
    Ok((w, items, hash))
}

/// A `place` or `prepare-alt` block's state, its items, the outputs of
/// each view and their hashes.
type AltSetup = (AltBench, Items, [Vec<PreparedFill>; 2], [String; 2]);

/// The untimed results of a `place` block (`flattened`) or a
/// `prepare-alt` block: its state, its items, the outputs of each view
/// and their hashes.
fn alt_setup(b: &BenchFills, frames: usize, flattened: bool) -> Result<AltSetup, String> {
    let mut items = common_items(b, frames);
    let flats = if flattened {
        let flats = flatten_paths(&b.paths, b.level);
        let stored: usize = flats
            .iter()
            .filter_map(|r| r.as_ref().ok())
            .map(FlatPath::segment_count)
            .sum();
        items.push(("stored_segments".to_string(), stored.to_string()));
        Some(flats)
    } else {
        None
    };
    let mut w = AltBench {
        per_view: b.per_view.clone(),
        flats,
        preparer: Preparer::new(),
        frames: 0,
        last: None,
    };
    let mut outs = Vec::new();
    let mut hashes = [String::new(), String::new()];
    let mut both = Vec::new();
    let mut fallbacks = Vec::new();
    for (i, label) in VIEW_LABELS.iter().enumerate() {
        let (out, fb) = w.outputs(i)?;
        let segments: usize = out.iter().map(|f| f.segments.len()).sum();
        let bytes = outputs_bytes(&out);
        hashes[i] = sha256(&bytes)?;
        both.extend_from_slice(&bytes);
        items.push((format!("output_segments_{label}"), segments.to_string()));
        items.push((format!("outputs_sha256_{label}"), hashes[i].clone()));
        fallbacks.push((label, fb));
        outs.push(out);
    }
    items.push(("outputs_sha256".to_string(), sha256(&both)?));
    if flattened {
        for (label, fb) in &fallbacks {
            items.push((format!("refused_{label}"), fb.refused_item()));
            items.push((format!("errors_{label}"), fb.errors_item()));
        }
    }
    let outs: [Vec<PreparedFill>; 2] = outs.try_into().expect("two views");
    Ok((w, items, outs, hashes))
}

/// The pixels of `b`'s view `i` rendered by `simd` at `tile` through the
/// guarded builder with its batch replaced by `fills`.
fn render_with(
    b: &BenchFills,
    i: usize,
    fills: Vec<PreparedFill>,
    tile: TileSize,
) -> Result<Vec<u8>, String> {
    let mut simd = SimdRenderer::new();
    let built = {
        let mut tap = Tap::substituting(&mut simd, fills);
        let built = build_frame_guarded(
            &b.scene,
            &b.views[i],
            b.size,
            b.scene.background,
            &mut tap,
            &mut RasterCache::new(),
        )?;
        if tap.mismatch || tap.batches.len() != 1 {
            return Err("the builder's batch does not match the fills given".into());
        }
        built
    };
    let mut target = Target::new(b.size);
    simd.render(&built.frame, tile, &mut target)
        .map_err(|e| format!("render: {e:?}"))?;
    Ok(target.into_bytes())
}

/// Pixels of each view at which the frame from `place`'s outputs and the
/// frame from `prepare`'s differ (`simd`, through the builder); an error
/// when either frame is the background only.
fn pixel_check(
    b: &BenchFills,
    placed: &[Vec<PreparedFill>; 2],
    prepared: &[Vec<PreparedFill>; 2],
    tile: TileSize,
) -> Result<[usize; 2], String> {
    let bg = b.scene.background;
    let bg = [bg.r, bg.g, bg.b, bg.a];
    let mut counts = [0; 2];
    for i in 0..2 {
        let p = render_with(b, i, placed[i].clone(), tile)?;
        let q = render_with(b, i, prepared[i].clone(), tile)?;
        for (frame, which) in [(&p, "place"), (&q, "prepare")] {
            if frame.chunks(4).all(|px| px == bg) {
                return Err(format!(
                    "view {}: the frame from {which} is blank",
                    VIEW_LABELS[i]
                ));
            }
        }
        counts[i] = p.chunks(4).zip(q.chunks(4)).filter(|(a, c)| a != c).count();
    }
    Ok(counts)
}

/// The unit `flatten:{unit}`: its one block, as the module says.
pub(super) fn flatten_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    let block = flatten_bench_block(unit);
    let frames = frames_of(unit);
    let b = load(unit).map_err(|e| format!("{block}: {e}"))?;
    let (mut w, items, hash) = flatten_setup(&b, frames).map_err(|e| format!("{block}: {e}"))?;
    drop(b);
    let device =
        MTLCreateSystemDefaultDevice().ok_or_else(|| format!("{block}: no Metal device"))?;
    h.block(block.clone(), Pace::B2b, frames, &device, &mut w, items)?;
    let last = w
        .last
        .take()
        .ok_or_else(|| format!("{block}: no timed frame"))?;
    let again = sha256(&flat_bytes(&last)).map_err(|e| format!("{block}: {e}"))?;
    if again != hash {
        return Err(format!(
            "{block}: the last timed frame's outputs hash to {again}, the untimed call's to {hash}"
        ));
    }
    Ok(())
}

/// The unit `place:{unit}`: its one block, as the module says; on
/// [`PIXEL_UNIT`], the pixel check first.
pub(super) fn place_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    alt_part(h, place_bench_block(unit), unit, true)
}

/// The unit `prepare-alt:{unit}`: its one block, as the module says.
pub(super) fn prepare_alt_part(h: &mut Host<'_>, unit: &str) -> Result<(), String> {
    alt_part(h, prepare_alt_bench_block(unit), unit, false)
}

/// A `place` block (`flattened`) or a `prepare-alt` block named `block`.
fn alt_part(h: &mut Host<'_>, block: String, unit: &str, flattened: bool) -> Result<(), String> {
    let frames = frames_of(unit);
    let b = load(unit).map_err(|e| format!("{block}: {e}"))?;
    let (mut w, mut items, outs, hashes) =
        alt_setup(&b, frames, flattened).map_err(|e| format!("{block}: {e}"))?;
    if flattened && unit == PIXEL_UNIT {
        let mut p = Preparer::new();
        let prepared = [
            prepare_view(&b.per_view[0], &mut p),
            prepare_view(&b.per_view[1], &mut p),
        ];
        let prepared = match prepared {
            [Ok(a), Ok(c)] => [a, c],
            [Err(e), _] | [_, Err(e)] => return Err(format!("{block}: {e}")),
        };
        let n = pixel_check(&b, &outs, &prepared, h.tile()).map_err(|e| format!("{block}: {e}"))?;
        items.push((
            "pixels_differing".to_string(),
            format!(
                "A {}, B {} of {} (simd; place against prepare-alt, through the builder)",
                n[0],
                n[1],
                u64::from(b.size.width) * u64::from(b.size.height)
            ),
        ));
    }
    drop((b, outs));
    let device =
        MTLCreateSystemDefaultDevice().ok_or_else(|| format!("{block}: no Metal device"))?;
    h.block(block.clone(), Pace::B2b, frames, &device, &mut w, items)?;
    let (i, last) = w
        .last
        .take()
        .ok_or_else(|| format!("{block}: no timed frame"))?;
    let again = sha256(&outputs_bytes(&last)).map_err(|e| format!("{block}: {e}"))?;
    if again != hashes[i] {
        return Err(format!(
            "{block}: the last timed frame's outputs of view {} hash to {again}, the untimed \
             call's to {}",
            VIEW_LABELS[i], hashes[i]
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    //! A test needing the bench scenes' files finds them as the units do
    //! ([`BENCH_SCENES_VAR`], else the demo's lookup); without them it
    //! prints a skip line and passes, as the crate's other scene tests
    //! do, unless `SPINEXT_REQUIRE_BENCH_SCENES=1` is set, which makes a
    //! missing file a failure.

    use super::*;
    use crate::demo::scenes::{BenchScene, Home, TIGER};

    /// A scene written for the tests: fills, a stroke, an opacity group,
    /// a clip path, and a large rectangle the deep zoom clips.
    const SCENE: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 80">
  <clipPath id="c"><rect x="10" y="40" width="30" height="30"/></clipPath>
  <rect x="5" y="5" width="40" height="30" fill="#c03020"/>
  <path d="M 50 10 C 90 0 95 40 60 45 Z" fill="#2050c0" stroke="#000" stroke-width="2"/>
  <g opacity="0.6"><circle cx="30" cy="55" r="18" fill="#20a040"/></g>
  <g clip-path="url(#c)"><circle cx="20" cy="50" r="12" fill="#a0a020"/></g>
  <rect x="-400" y="-400" width="900" height="900" fill="#e0e0e0" opacity="0.2"/>
</svg>"##;

    const DIMS: (u32, u32) = (320, 200);

    fn synthetic(kind: BenchKind) -> BenchFills {
        let scene = BenchScene {
            home: Home::SceneSize,
            ..TIGER
        };
        let (demo, home) = bench_scene(&scene, SCENE, DIMS).unwrap();
        with_views(demo, home, DIMS, kind, "test").unwrap()
    }

    fn item<'a>(items: &'a [(String, String)], k: &str) -> &'a str {
        &items.iter().find(|(n, _)| n == k).unwrap().1
    }

    /// `unit`'s fills, or `None` (a skip line) when its scene file is
    /// absent and `SPINEXT_REQUIRE_BENCH_SCENES` is not `1`.
    fn bench_or_skip(unit: &str, test: &str) -> Option<BenchFills> {
        let (name, _) = unit_parts(unit).unwrap();
        let var = std::env::var_os(BENCH_SCENES_VAR);
        if let Err(e) = read_bench(scenes::find(name).unwrap(), var.as_deref()) {
            if std::env::var_os("SPINEXT_REQUIRE_BENCH_SCENES").is_some_and(|v| v == "1") {
                panic!("{test}: {e}");
            }
            println!("SKIPPED: {test}: {e}");
            return None;
        }
        Some(load(unit).unwrap())
    }

    /// For every kind of view change, the synthetic scene's fills
    /// prepared as `prepare_view` prepares them are the builder's own
    /// batch (`with_views` checks it and would fail); a move prepares
    /// nothing, the deep kinds clip the large rectangle, the others clip
    /// nothing, and the group clip is among the fills.
    /// Mutation run: `view_fills` without its culling (`if cull &&
    /// misses` made `if false && ...`): a deep kind's view A gave 7
    /// fills against the builder's 4, `with_views` refused them and the
    /// test failed; restored.
    #[test]
    fn fills_are_the_builders_batch() {
        let scene = synthetic(BenchKind::Zoom).scene;
        assert!(
            scene.desc.frame.groups.iter().any(|g| g.clip.is_some()),
            "the scene has a group clip"
        );
        for kind in BenchKind::ALL {
            let b = synthetic(kind);
            for (i, vf) in b.per_view.iter().enumerate() {
                let batch = stage_batch(&b.scene, &b.views[i], b.size).unwrap();
                assert_eq!(vf.entries.len(), batch.len(), "{kind:?} {i}");
                assert!(!batch.is_empty(), "{kind:?} {i}");
                let deep = matches!(kind, BenchKind::DeepMove | BenchKind::DeepZoom);
                assert_eq!(vf.clipped > 0, deep, "{kind:?} {i}");
            }
        }
    }

    /// `place_view` gives, for every fill not clipped, `transform_flat`
    /// of `place` called directly on the anchored path flattened at the
    /// level with the view's L and the fill's phase as t, and for a
    /// clipped fill the builder's clipped preparation; and every placed
    /// fill covers the place of its first preparation ([`boxes_agree`]).
    /// Mutation run: `place_view` with t = (0, 0) in place of the phase:
    /// the first fill's output differed from the direct call's and the
    /// test failed; restored.
    #[test]
    fn place_is_the_same_placement() {
        for kind in [BenchKind::Zoom, BenchKind::DeepZoom] {
            let b = synthetic(kind);
            let flats = flatten_paths(&b.paths, b.level);
            let mut p = Preparer::new();
            for vf in &b.per_view {
                let (placed, fb) = place_view(vf, &flats, &mut p).unwrap();
                assert_eq!(fb, Fallbacks::default(), "{kind:?}");
                let first = prepare_view(vf, &mut p).unwrap();
                for (k, e) in vf.entries.iter().enumerate() {
                    match e {
                        Entry::Whole { phase, flat, .. } => {
                            let f = flatten(&b.paths[*flat].path, b.paths[*flat].rule, b.level)
                                .unwrap();
                            let q = place(&f, vf.m, *phase).unwrap();
                            assert_eq!(placed[k], transform_flat(&f, &q), "{kind:?} {k}");
                        }
                        Entry::Clipped { .. } => assert_eq!(placed[k], first[k]),
                    }
                }
            }
            boxes_agree(&b);
        }
    }

    /// The `place` and `prepare-alt` frames alternate views from the
    /// first frame, A first, whatever the setup between them; each
    /// frame's outputs are its view's; two setups give the same items.
    /// Mutation run: `AltBench::frame` taking `i` as `self.frames / 2 %
    /// 2`: the second frame was of view A and the test failed; restored.
    #[test]
    fn frames_alternate_views() {
        let b = synthetic(BenchKind::Zoom);
        for flattened in [true, false] {
            let (mut w, items, _, hashes) = alt_setup(&b, 7, flattened).unwrap();
            let (_, again, _, _) = alt_setup(&b, 7, flattened).unwrap();
            assert_eq!(items, again);
            assert_ne!(hashes[0], hashes[1]);
            assert_eq!(item(&items, "timed_frames"), "7");
            let mut seen = Vec::new();
            for _ in 0..5 {
                w.setup().unwrap();
                assert!(w.last.is_none());
                w.frame().unwrap();
                let (i, out) = w.last.as_ref().unwrap();
                assert_eq!(sha256(&outputs_bytes(out)).unwrap(), hashes[*i]);
                seen.push(*i);
            }
            assert_eq!(seen, [0, 1, 0, 1, 0], "{flattened}");
        }
        let (mut f, items, hash) = flatten_setup(&b, 7).unwrap();
        assert_eq!(item(&items, "flatten_errors"), "none");
        f.setup().unwrap();
        f.frame().unwrap();
        assert_eq!(sha256(&flat_bytes(f.last.as_ref().unwrap())).unwrap(), hash);
    }

    /// The level is the smallest power of two at least the larger ‖L‖_F
    /// of the two views, in either order: views of scales 2.82 and 2.85
    /// (norms about 3.99 and 4.03) give 8.
    /// Mutation run: `fills_of` keeping the last view's norm
    /// (`norm = frobenius(..)` in place of `norm.max(..)`): the order B,
    /// A gave 4 and the test failed; restored.
    #[test]
    fn level_takes_the_larger_view() {
        let b = synthetic(BenchKind::Zoom);
        let a = View::new(2.82, 0.0, [10.0, 10.0]).unwrap();
        let c = View::new(2.85, 0.0, [10.0, 10.0]).unwrap();
        for views in [[a, c], [c, a]] {
            let (_, _, level) = fills_of(&b.scene, &views, b.size).unwrap();
            assert_eq!(level, 8.0);
        }
        let (_, _, level) = fills_of(&b.scene, &[a, a], b.size).unwrap();
        assert_eq!(level, 4.0);
    }

    /// Whether every fill of `b` not clipped, placed (`place_view`) and
    /// first prepared (`prepare_view`), covers the same place: the boxes
    /// of their segments' ends agree within an eighth of a pixel (4
    /// subpixels) on every side.
    fn boxes_agree(b: &BenchFills) {
        let flats = flatten_paths(&b.paths, b.level);
        let mut p = Preparer::new();
        let bx = |pf: &PreparedFill| {
            let mut r = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
            for s in &pf.segments {
                for (x, y) in [(s.x0, s.y0), (s.x1, s.y1)] {
                    r = [r[0].min(x), r[1].min(y), r[2].max(x), r[3].max(y)];
                }
            }
            r
        };
        for vf in &b.per_view {
            let (placed, _) = place_view(vf, &flats, &mut p).unwrap();
            let first = prepare_view(vf, &mut p).unwrap();
            for (k, e) in vf.entries.iter().enumerate() {
                if let Entry::Whole { .. } = e {
                    let (a, c) = (bx(&placed[k]), bx(&first[k]));
                    for j in 0..4 {
                        assert!((a[j] - c[j]).abs() <= 4, "fill {k}: {a:?} {c:?}");
                    }
                }
            }
        }
    }

    /// The tiger-1280x800 unit, when its file is present: the level is 8
    /// (the home view is 4 px per unit, so ‖L_B‖_F = 4.04·√2 ≈ 5.71), its
    /// fills are the builder's 182 in each view, none clipped, none
    /// refused, every placed fill covers the place of its first
    /// preparation ([`boxes_agree`]), and the pixel check finds both
    /// frames drawn and differing at under 5% of the pixels.
    /// Mutation run: `place_view` with t = (0, 0) in place of the phase:
    /// the boxes disagreed and the test failed; restored.
    #[test]
    fn tiger_unit_when_present() {
        let Some(b) = bench_or_skip("tiger-1280x800", "tiger_unit_when_present") else {
            return;
        };
        assert_eq!(b.level, 8.0);
        let (_, items, outs, _) = alt_setup(&b, 1, true).unwrap();
        for l in VIEW_LABELS {
            assert_eq!(item(&items, &format!("fills_{l}")), "182");
            assert_eq!(item(&items, &format!("fills_clipped_{l}")), "0");
            assert_eq!(
                item(&items, &format!("refused_{l}")),
                "level 0, range 0, origin 0, matrix 0, rows 0, budget 0"
            );
            assert_eq!(item(&items, &format!("errors_{l}")), "none");
        }
        let mut p = Preparer::new();
        let first = [
            prepare_view(&b.per_view[0], &mut p).unwrap(),
            prepare_view(&b.per_view[1], &mut p).unwrap(),
        ];
        boxes_agree(&b);
        let n = pixel_check(&b, &outs, &first, TileSize::T16).unwrap();
        for c in n {
            assert!(c < 1280 * 800 / 20, "{n:?}");
        }
    }

    /// `--blocks flat-bench` selects the twelve units, which are not in
    /// the default set, and each unit's name parses back to it; the
    /// `flat` group is unchanged.
    /// Mutation run: `parse_run_args` without the `flat-bench` arm: the
    /// argument was rejected and the test failed; restored.
    #[test]
    fn flat_bench_group_selects_the_units() {
        use crate::run::parse_run_args;
        use crate::workloads::{FLAT_BENCH_UNITS, FLAT_UNITS};
        let args = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let a = parse_run_args(&args(&["--out", "d", "--blocks", "flat-bench"])).unwrap();
        assert_eq!(a.units, FLAT_BENCH_UNITS);
        for u in FLAT_BENCH_UNITS {
            let a = parse_run_args(&args(&["--out", "d", "--blocks", &u.name()])).unwrap();
            assert_eq!(a.units, [u]);
        }
        let a = parse_run_args(&args(&["--out", "d", "--blocks", "flat"])).unwrap();
        assert_eq!(a.units, FLAT_UNITS);
        let d = parse_run_args(&args(&["--out", "d"])).unwrap();
        assert!(!d.units.iter().any(|u| FLAT_BENCH_UNITS.contains(u)));
        const { assert!(FLAT_BENCH_PARIS_FRAMES % 2 == 1 && FLAT_BENCH_PARIS_FRAMES >= 31) };
    }
}
