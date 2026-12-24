// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Compositing (SPEC sections 6 and 7), tile row by tile row.
//!
//! Before the parallel part, on the calling thread: the damaged tiles of
//! each tile row (R43), each instance's raster and surface bounding box,
//! each group's chain, and for each damaged tile row the instances whose
//! box meets it, in z-order. Then each damaged tile row is one unit of
//! work: it reads that shared data and the rasters, and writes only its
//! own rows of the target, a disjoint slice of the target's bytes. Within
//! a tile row, each stretch of consecutive damaged tiles is a region that
//! runs R40 over its pixels, with buffers of the region's size; pixels
//! outside the damaged tiles are neither computed nor written.
//!
//! The parallel part is compiled twice, by a constant `PAINTED`: once for
//! frames without paints (R50), which then hold no test for one, and once
//! for frames with.

use std::collections::BTreeMap;
use std::ops::Range;

use spinext_core::{
    Frame, ImageId, ImageKind, Instance, RasterId, Rect, Target, TileSize, grow_damage,
};
use spinext_trace::{scope, span};

use crate::image::{Image, Painted};
use crate::kernels::Kernels;
use crate::ranges::for_each_range;
use crate::raster::Raster;

/// A surface rectangle [x0, x1) × [y0, y1), nonempty, inside the surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Box2 {
    x0: i64,
    y0: i64,
    x1: i64,
    y1: i64,
}

impl Box2 {
    /// The part of the box inside [x0, x1) × [y0, y1), if any.
    fn cut(self, (x0, y0, x1, y1): (i64, i64, i64, i64)) -> Option<Self> {
        let (x0, y0) = (self.x0.max(x0), self.y0.max(y0));
        let (x1, y1) = (self.x1.min(x1), self.y1.min(y1));
        (x0 < x1 && y0 < y1).then_some(Self { x0, y0, x1, y1 })
    }
}

/// What a damaged tile row holds: its tile row, its regions as spans of
/// consecutive damaged tile columns [c0, c1) in ascending order,
/// separated by at least one undamaged tile, and the instances whose box
/// meets the tile row, in z-order.
#[derive(Debug, Default, PartialEq, Eq)]
struct RowWork {
    ty: u32,
    regions: Vec<(u32, u32)>,
    bin: Vec<u32>,
}

/// R43: the damaged tile rows of the grown damage rectangles `grown`, in
/// ascending tile row, each with its regions of damaged tile columns. Grown
/// rectangles are whole tiles, cut at the surface's right and bottom
/// edges, so a tile is damaged in all its pixels or in none.
fn damaged_rows(grown: &[Rect], t: u32) -> Vec<RowWork> {
    let t = t as i32;
    let mut spans: Vec<(u32, u32, u32)> = Vec::new();
    for r in grown {
        let c0 = (r.x0 / t) as u32;
        let c1 = (r.x1 as u32).div_ceil(t as u32);
        for ty in (r.y0 / t) as u32..(r.y1 as u32).div_ceil(t as u32) {
            spans.push((ty, c0, c1));
        }
    }
    spans.sort_unstable();
    let mut rows: Vec<RowWork> = Vec::new();
    for (ty, c0, c1) in spans {
        match rows.last_mut() {
            Some(row) if row.ty == ty => {}
            _ => rows.push(RowWork {
                ty,
                ..RowWork::default()
            }),
        }
        let row = rows.last_mut().expect("pushed above");
        // Spans of one row arrive in ascending c0: each one extends the
        // last region when it overlaps or touches it, or starts a new one.
        match row.regions.last_mut() {
            Some(last) if c0 <= last.1 => last.1 = last.1.max(c1),
            _ => row.regions.push((c0, c1)),
        }
    }
    rows
}

/// A group's data for one frame: its opacity, its clip's raster and
/// offset, and its chain C (R13) as a range of [`Tables::chains`].
struct GroupInfo<'a> {
    opacity: u8,
    clip: Option<(&'a Raster, i64, i64)>,
    chain: Range<usize>,
}

/// The per-frame tables, built before the parallel part and only read
/// during it.
struct Tables<'a> {
    frame: &'a Frame,
    t: u32,
    /// The forms of the row kernels to run.
    kernels: Kernels,
    /// Each instance's raster and its surface box: where its coverage can
    /// be nonzero inside its clip rectangle, its paint's footprint if it
    /// has one, and the surface (R37).
    instances: Vec<(&'a Raster, Option<Box2>)>,
    /// Each instance's paint, or empty for a frame without paints.
    paints: Vec<Option<Painted<'a>>>,
    /// Indexed by group number; entry 0 is the root, with an empty chain.
    groups: Vec<GroupInfo<'a>>,
    /// Every group's chain, one after another.
    chains: Vec<u32>,
}

impl<'a> Tables<'a> {
    fn new(
        rasters: &'a BTreeMap<RasterId, Raster>,
        images: &'a BTreeMap<ImageId, Image>,
        frame: &'a Frame,
        t: u32,
        kernels: Kernels,
    ) -> Self {
        let surface = Box2 {
            x0: 0,
            y0: 0,
            x1: frame.size.width.into(),
            y1: frame.size.height.into(),
        };
        let mut instances: Vec<_> = frame
            .instances
            .iter()
            .map(|inst| {
                let raster = &rasters[&inst.raster];
                (raster, instance_box(raster, inst, surface))
            })
            .collect();
        let mut paints = Vec::new();
        if !frame.paints.is_empty() {
            paints.resize_with(instances.len(), || None);
            for p in &frame.paints {
                let k = p.instance as usize;
                let painted = Painted::new(*p, &images[&p.image]);
                let bx = &mut instances[k].1;
                *bx = bx.and_then(|b: Box2| b.cut(painted.footprint()));
                paints[k] = Some(painted);
            }
        }
        let mut chains: Vec<u32> = Vec::new();
        let mut groups = vec![GroupInfo {
            opacity: 255,
            clip: None,
            chain: 0..0,
        }];
        for (n, g) in frame.groups.iter().enumerate() {
            // R13: p(g) < g, so the parent's chain is already listed.
            let parent = groups[g.parent as usize].chain.clone();
            let start = chains.len();
            chains.extend_from_within(parent);
            chains.push(n as u32 + 1);
            groups.push(GroupInfo {
                opacity: g.opacity,
                clip: g
                    .clip
                    .map(|c| (&rasters[&c.raster], i64::from(c.dx), i64::from(c.dy))),
                chain: start..chains.len(),
            });
        }
        Self {
            frame,
            t,
            kernels,
            instances,
            paints,
            groups,
            chains,
        }
    }

    fn chain(&self, g: u32) -> &[u32] {
        &self.chains[self.groups[g as usize].chain.clone()]
    }
}

/// R37: the surface pixels where instance `inst`, with raster `raster`, can
/// have nonzero coverage: its raster's bounds moved by its offset, cut to
/// its clip rectangle and to `surface`. `None` when there are none.
fn instance_box(raster: &Raster, inst: &Instance, surface: Box2) -> Option<Box2> {
    let b = raster.bounds()?;
    let (dx, dy) = (i64::from(inst.dx), i64::from(inst.dy));
    let x0 = (b.i0 + dx).max(inst.clip.x0.into()).max(surface.x0);
    let y0 = (b.j0 + dy).max(inst.clip.y0.into()).max(surface.y0);
    let x1 =
        b.i1.saturating_add(dx)
            .min(inst.clip.x1.into())
            .min(surface.x1);
    let y1 = (b.j1 + dy).min(inst.clip.y1.into()).min(surface.y1);
    (x0 < x1 && y0 < y1).then_some(Box2 { x0, y0, x1, y1 })
}

/// Lists each instance, in z-order, in the bin of every damaged tile row
/// its box meets.
fn bin_instances(tables: &Tables, rows: &mut [RowWork]) {
    let t = i64::from(tables.t);
    for (k, (_, bx)) in tables.instances.iter().enumerate() {
        let Some(bx) = bx else { continue };
        let r0 = (bx.y0 / t) as u32;
        let r1 = (bx.y1 + t - 1) as u32 / tables.t;
        let first = rows.partition_point(|r| r.ty < r0);
        for row in rows[first..].iter_mut().take_while(|r| r.ty < r1) {
            row.bin.push(k as u32);
        }
    }
}

/// R37 to R44 for a valid frame: writes exactly the pixels of D_T with
/// their full-frame values, using the row kernels `kernels`. With
/// `pool`, the damaged tile rows are shared among its threads; without,
/// they run in order on the calling thread.
pub(crate) fn render_frame(
    rasters: &BTreeMap<RasterId, Raster>,
    images: &BTreeMap<ImageId, Image>,
    frame: &Frame,
    tile: TileSize,
    target: &mut Target,
    pool: Option<&rayon::ThreadPool>,
    kernels: Kernels,
) {
    let tables_slice = span!("tables", items = frame.instances.len());
    let t = tile.pixels();
    let grown = grow_damage(&frame.damage, tile, frame.size);
    let mut rows = damaged_rows(&grown, t);
    if rows.is_empty() {
        return;
    }
    let tables = Tables::new(rasters, images, frame, t, kernels);
    drop(tables_slice);
    {
        scope!("bin", items = frame.instances.len());
        bin_instances(&tables, &mut rows);
    }

    // Each damaged tile row's bytes: a disjoint slice of the target.
    let row_bytes = 4 * frame.size.width as usize * t as usize;
    let mut jobs: Vec<Job> = Vec::with_capacity(rows.len());
    let mut rest = target.as_bytes_mut();
    let mut consumed = 0;
    for row in &rows {
        let start = row.ty as usize * row_bytes;
        let tail = std::mem::take(&mut rest).split_at_mut(start - consumed).1;
        let len = row_bytes.min(tail.len());
        let (chunk, tail) = tail.split_at_mut(len);
        jobs.push((chunk, row));
        rest = tail;
        consumed = start + len;
    }

    scope!("composite", items = rows.len());
    if frame.paints.is_empty() {
        render_rows::<false>(&tables, jobs, pool);
    } else {
        render_rows::<true>(&tables, jobs, pool);
    }
}

/// A damaged tile row and the target's bytes for it.
type Job<'a> = (&'a mut [u8], &'a RowWork);

/// Renders `jobs`, among `pool`'s threads if there is one. `PAINTED` is
/// whether the frame has a paint.
fn render_rows<const PAINTED: bool>(
    tables: &Tables,
    jobs: Vec<Job>,
    pool: Option<&rayon::ThreadPool>,
) {
    for_each_range(jobs, pool, |(chunk, row)| {
        render_row::<PAINTED>(tables, row, chunk);
    });
}

/// The pixels of one stretch of consecutive damaged tiles of a tile row:
/// [x0, x0 + w) × [y0, y0 + h) on the surface.
#[derive(Clone, Copy, Debug)]
struct Region {
    x0: i64,
    y0: i64,
    w: usize,
    h: usize,
}

impl Region {
    fn x1(&self) -> i64 {
        self.x0 + self.w as i64
    }

    fn y1(&self) -> i64 {
        self.y0 + self.h as i64
    }

    /// Whether the region lies inside `b`.
    fn is_inside(&self, b: Box2) -> bool {
        b.x0 <= self.x0 && self.x1() <= b.x1 && b.y0 <= self.y0 && self.y1() <= b.y1
    }

    fn meets(&self, b: Box2) -> bool {
        b.x0 < self.x1() && self.x0 < b.x1 && b.y0 < self.y1() && self.y0 < b.y1
    }
}

/// Renders the damaged tiles of one tile row into `chunk`, the target's
/// bytes for that tile row.
fn render_row<const PAINTED: bool>(tables: &Tables, row: &RowWork, chunk: &mut [u8]) {
    let t = tables.t;
    let size = tables.frame.size;
    let w_surface = size.width as usize;
    // Each region's instances, in z-order.
    let mut lists: Vec<Vec<u32>> = vec![Vec::new(); row.regions.len()];
    for &k in &row.bin {
        let bx = tables.instances[k as usize]
            .1
            .expect("binned instances have a box");
        let c0 = (bx.x0 / i64::from(t)) as u32;
        let c1 = (bx.x1 as u32).div_ceil(t);
        let a = row.regions.partition_point(|r| r.1 <= c0);
        let b = row.regions.partition_point(|r| r.0 < c1);
        for list in &mut lists[a..b] {
            list.push(k);
        }
    }
    let mut scratch = Scratch::default();
    let y0 = i64::from(row.ty * t);
    let h = t.min(size.height - row.ty * t) as usize;
    for (&(c0, c1), list) in row.regions.iter().zip(&lists) {
        let x0 = c0 * t;
        let w = ((c1 * t).min(size.width) - x0) as usize;
        let region = Region {
            x0: x0.into(),
            y0,
            w,
            h,
        };
        let out = render_region::<PAINTED>(tables, region, list, &mut scratch);
        // R44: write the region's pixels; nothing else in the row changes.
        for (r, src) in out.chunks_exact(w).enumerate() {
            let at = 4 * (r * w_surface + x0 as usize);
            chunk[at..at + 4 * w].copy_from_slice(src.as_flattened());
        }
        scratch.spare.push(out);
    }
}

/// A group's factor f_g over a region (R48), for a group isolated at some
/// pixel of it.
enum Factor {
    /// The same factor, 0 < f < 255, at every pixel.
    Uniform(u8),
    /// One factor per pixel of the region, row major; the group is passed
    /// through where it is 255.
    PerPixel(Vec<u8>),
}

/// A level of R40's stack that holds a buffer: the root's, or that of a
/// group isolated at some pixel of the region.
struct Level {
    buf: Vec<[u8; 4]>,
    /// The root's is `None`; a group's is its factor.
    factor: Option<Factor>,
}

/// How an open group acts in the current region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    /// f_g = 255 at every pixel: passed through, no level.
    Pass,
    /// Isolated at some pixel: the group has the top level.
    Level,
    /// f_g = 0 at every pixel, or an enclosing group is `Dead`: nothing
    /// inside the group can change the region, so its instances are
    /// skipped. Exact by R40's last sentence (where f_g = 0 the group and
    /// everything in it leave the pixel unchanged), and allowed by R41's
    /// opening (any way that gives the same bytes). A factor of 0
    /// throughout a region of several tiles is 0 in each of its tiles.
    Dead,
}

/// Buffers reused from region to region within one tile row's work.
#[derive(Default)]
struct Scratch {
    spare: Vec<Vec<[u8; 4]>>,
    spare_factors: Vec<Vec<u8>>,
    levels: Vec<Level>,
    open: Vec<(u32, Open)>,
    cov: Vec<u8>,
    receivers: Receivers,
    /// The instances of a region that no opaque paint hides.
    visible: Vec<u32>,
    /// One row of a colour image's values, and of a coverage image's.
    colors: Vec<[u8; 4]>,
    values: Vec<[u8; 1]>,
}

impl Scratch {
    /// A buffer of `n` pixels, each `fill`.
    fn buffer(&mut self, n: usize, fill: [u8; 4]) -> Vec<[u8; 4]> {
        let mut buf = self.spare.pop().unwrap_or_default();
        buf.clear();
        buf.resize(n, fill);
        buf
    }
}

/// The innermost level whose factor is uniform (isolated at every
/// pixel), or the root's.
fn uniform_base(levels: &[Level]) -> usize {
    levels
        .iter()
        .rposition(|l| !matches!(l.factor, Some(Factor::PerPixel(_))))
        .expect("the root level is uniform")
}

/// [`Run::level`] of a run whose pixels nothing needs: some open group
/// above the base has f_g = 0 there. What is composited at such a pixel
/// ends, through the closes of R40 step 4, in the buffer of the innermost
/// such group or of a group inside it, and that group's close scales it by
/// 0, so skipping it leaves the same bytes (R40, last sentence).
const SKIP: u8 = u8::MAX;

/// Level index `l` as stored in [`Run::level`], below [`SKIP`].
fn level_index(l: usize) -> u8 {
    debug_assert!(l < usize::from(SKIP), "level index {l} reaches SKIP");
    l as u8
}

/// A run [x0, x1) of columns of one row of the region, relative to the
/// region's left edge, whose pixels share a receiving level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Run {
    x0: u32,
    x1: u32,
    /// The index of the level that receives at these pixels, or [`SKIP`].
    /// A level index fits below [`SKIP`]: validation (R7) keeps every
    /// chain within [`spinext_core::limits::MAX_GROUP_DEPTH`] (32) groups,
    /// so the stack holds at most 33 levels, the root's included.
    level: u8,
}

/// Bytes compared at a time when [`Receivers::build`] extends a run: a
/// width the compiler compares in one vector step. Not tied to the raster
/// tile size.
const RUN_BLOCK: usize = 16;

/// Which level receives what is composited at each pixel of the region
/// (R40 steps 2b and 2c), for a stack whose levels above the base (the
/// innermost level with a uniform factor, or the root's) all have
/// per-pixel factors: the innermost of them whose group is isolated at
/// the pixel, or the base where none is. Kept as runs per row, so that
/// each run is composited with one call of a row kernel.
#[derive(Default)]
struct Receivers {
    /// True when `runs` describes the current stack of levels. Pushing or
    /// popping a level clears it.
    valid: bool,
    /// Row r's runs are `runs[rows[r]..rows[r + 1]]`, in ascending x0,
    /// covering the row.
    rows: Vec<usize>,
    runs: Vec<Run>,
    /// One row's receiving levels, pixel by pixel, while the runs are
    /// built.
    row: Vec<u8>,
}

impl Receivers {
    /// Builds the runs of the stack `levels` over a region of `w` × `h`
    /// pixels, `base` being [`uniform_base`] of `levels`.
    fn build(&mut self, levels: &[Level], base: usize, w: usize, h: usize) {
        self.rows.clear();
        self.runs.clear();
        self.row.clear();
        self.row.resize(w, 0);
        for r in 0..h {
            self.rows.push(self.runs.len());
            let at = r * w;
            self.row.fill(level_index(base));
            // Outermost first, so an inner isolated group overwrites an
            // outer one, while a factor of 0 at any of them is final.
            for (l, level) in levels.iter().enumerate().skip(base + 1) {
                let Some(Factor::PerPixel(f)) = &level.factor else {
                    unreachable!("levels above the base have per-pixel factors");
                };
                let l = level_index(l);
                // Written as selects without early exits, so that the
                // compiler can vectorize the loop.
                for (recv, &f) in self.row.iter_mut().zip(&f[at..at + w]) {
                    *recv = if *recv == SKIP || f == 0 {
                        SKIP
                    } else if f == 255 {
                        *recv
                    } else {
                        l
                    };
                }
            }
            let row = &self.row[..];
            let mut x0 = 0;
            while x0 < w {
                let v = row[x0];
                let mut x = x0 + 1;
                // Whole blocks of the run first: comparing a block at a
                // time is quicker than a pixel at a time over long runs.
                while x + RUN_BLOCK <= w && row[x..x + RUN_BLOCK].iter().all(|&b| b == v) {
                    x += RUN_BLOCK;
                }
                while x < w && row[x] == v {
                    x += 1;
                }
                self.runs.push(Run {
                    x0: x0 as u32,
                    x1: x as u32,
                    level: v,
                });
                x0 = x;
            }
        }
        self.rows.push(self.runs.len());
        self.valid = true;
    }

    /// The runs of row `r` that meet columns [q0, q1), each cut to them.
    fn spans(&self, r: usize, q0: u32, q1: u32) -> impl Iterator<Item = Run> + '_ {
        let runs = &self.runs[self.rows[r]..self.rows[r + 1]];
        let first = runs.partition_point(|run| run.x1 <= q0);
        runs[first..]
            .iter()
            .take_while(move |run| run.x0 < q1)
            .map(move |run| Run {
                x0: run.x0.max(q0),
                x1: run.x1.min(q1),
                level: run.level,
            })
    }
}

/// R40 over the pixels of one region, for the instances `list` (those
/// whose box meets the region, in z-order). Instances left out have
/// coverage 0 at every pixel of the region, and R41 allows skipping
/// them: opening a group pushes (0, 0, 0, 0), they would leave it so, and
/// closing a group whose buffer is (0, 0, 0, 0) changes nothing. Returns
/// the region's colours, row major.
fn render_region<const PAINTED: bool>(
    tables: &Tables,
    region: Region,
    list: &[u32],
    s: &mut Scratch,
) -> Vec<[u8; 4]> {
    let mut visible = Vec::new();
    let list = if PAINTED {
        visible = std::mem::take(&mut s.visible);
        find_visible(tables, region, list, &mut s.cov, &mut visible);
        &visible
    } else {
        list
    };
    let n = region.w * region.h;
    // R40 step 1: the stack holds the background colour.
    let root = s.buffer(n, tables.frame.background.to_bytes());
    s.receivers.valid = false;
    s.levels.push(Level {
        buf: root,
        factor: None,
    });
    for &k in list {
        let inst = &tables.frame.instances[k as usize];
        let chain = tables.chain(inst.group);
        // R40 step 2a: close groups until the open ones are a prefix of
        // C_k. The open groups are always a chain from the root, so they
        // are a prefix exactly when the innermost one is at its place.
        while let Some(&(g, kind)) = s.open.last() {
            let depth = s.open.len();
            if depth <= chain.len() && chain[depth - 1] == g {
                break;
            }
            s.open.pop();
            if kind == Open::Level {
                close_group(tables.kernels, region, s);
            }
        }
        // R40 step 2b: open the rest of C_k.
        while s.open.len() < chain.len() {
            let g = chain[s.open.len()];
            let kind = if matches!(s.open.last(), Some((_, Open::Dead))) {
                Open::Dead
            } else {
                open_group(tables, g, region, s)
            };
            s.open.push((g, kind));
        }
        if matches!(s.open.last(), Some((_, Open::Dead))) {
            continue;
        }
        // R40 step 2c.
        let (raster, bx) = tables.instances[k as usize];
        let bx = bx.expect("listed instances have a box");
        if PAINTED && let Some(paint) = &tables.paints[k as usize] {
            composite_painted(tables.kernels, raster, inst, paint, bx, region, s);
        } else {
            composite_instance(tables.kernels, raster, inst, bx, region, s);
        }
    }
    if PAINTED {
        s.visible = visible;
    }
    // R40 step 3: close every open group, innermost first.
    while let Some((_, kind)) = s.open.pop() {
        if kind == Open::Level {
            close_group(tables.kernels, region, s);
        }
    }
    let root = s.levels.pop().expect("the stack holds the background");
    debug_assert!(s.levels.is_empty());
    root.buf
}

/// R40 step 2b, R48: opens group `g` in the region. Pushes a level of
/// (0, 0, 0, 0) when the group is isolated at some pixel and its factor
/// is not 0 everywhere.
fn open_group(tables: &Tables, g: u32, region: Region, s: &mut Scratch) -> Open {
    let group = &tables.groups[g as usize];
    let o = group.opacity;
    let factor = match group.clip {
        // R48: without a clip f_g = o_g at every pixel.
        None => match o {
            255 => return Open::Pass,
            0 => return Open::Dead,
            o => Factor::Uniform(o),
        },
        Some((raster, dx, dy)) => {
            // Outside the clip raster's bounds c_g = 0, so f_g = 0.
            let Some(b) = raster.bounds() else {
                return Open::Dead;
            };
            let clip_box = Box2 {
                x0: b.i0.saturating_add(dx),
                y0: b.j0 + dy,
                x1: b.i1.saturating_add(dx),
                y1: b.j1 + dy,
            };
            if !region.meets(clip_box) {
                return Open::Dead;
            }
            let mut f = s.spare_factors.pop().unwrap_or_default();
            f.clear();
            f.resize(region.w * region.h, 0);
            s.cov.resize(s.cov.len().max(region.w), 0);
            let cov = &mut s.cov[..region.w];
            for (r, frow) in f.chunks_exact_mut(region.w).enumerate() {
                // R48: surface pixel (x, y) shows clip raster pixel
                // (x − dx, y − dy).
                let j = region.y0 + r as i64 - dy;
                let i0 = region.x0 - dx;
                raster.coverage_into(j as i32, i0 as i32, cov);
                tables.kernels.group_factor_row(cov, o, frow);
            }
            let first = f[0];
            if f.iter().all(|&v| v == first) {
                s.spare_factors.push(f);
                match first {
                    255 => return Open::Pass,
                    0 => return Open::Dead,
                    v => Factor::Uniform(v),
                }
            } else {
                Factor::PerPixel(f)
            }
        }
    };
    let buf = s.buffer(region.w * region.h, [0; 4]);
    s.receivers.valid = false;
    s.levels.push(Level {
        buf,
        factor: Some(factor),
    });
    Open::Level
}

/// R40 step 4: pops the top level and, where its group is isolated,
/// composites its colour scaled by f_g onto the level that receives at
/// that pixel.
fn close_group(kernels: Kernels, region: Region, s: &mut Scratch) {
    let Level { buf: t, factor } = s.levels.pop().expect("an open group has a level");
    s.receivers.valid = false;
    let factor = factor.expect("a group's level has a factor");
    let base = uniform_base(&s.levels);
    if base + 1 == s.levels.len() {
        let dst = &mut s.levels[base].buf;
        match &factor {
            Factor::Uniform(f) => kernels.close_row_uniform(dst, &t, *f),
            Factor::PerPixel(f) => kernels.close_row(dst, &t, f),
        }
    } else {
        s.receivers.build(&s.levels, base, region.w, region.h);
        for r in 0..region.h {
            let at = r * region.w;
            for run in s.receivers.spans(r, 0, region.w as u32) {
                if run.level == SKIP {
                    continue;
                }
                let span = at + run.x0 as usize..at + run.x1 as usize;
                let dst = &mut s.levels[usize::from(run.level)].buf[span.clone()];
                match &factor {
                    Factor::Uniform(f) => kernels.close_row_uniform(dst, &t[span], *f),
                    Factor::PerPixel(f) => kernels.close_row(dst, &t[span.clone()], &f[span]),
                }
            }
        }
    }
    s.spare.push(t);
    if let Factor::PerPixel(f) = factor {
        s.spare_factors.push(f);
    }
}

/// R37 to R39, R40 step 2c: composites `inst`'s src at every pixel
/// of the region inside its box `bx` onto the level that receives there.
fn composite_instance(
    kernels: Kernels,
    raster: &Raster,
    inst: &Instance,
    bx: Box2,
    region: Region,
    s: &mut Scratch,
) {
    let xs = bx.x0.max(region.x0);
    let xe = bx.x1.min(region.x1());
    let ys = bx.y0.max(region.y0);
    let ye = bx.y1.min(region.y1());
    if xs >= xe || ys >= ye {
        return;
    }
    let (dx, dy) = (i64::from(inst.dx), i64::from(inst.dy));
    let color = inst.color.to_bytes();
    let len = (xe - xs) as usize;
    let base = uniform_base(&s.levels);
    let uniform = base + 1 == s.levels.len();
    if !uniform && !s.receivers.valid {
        s.receivers.build(&s.levels, base, region.w, region.h);
    }
    for y in ys..ye {
        s.cov.resize(s.cov.len().max(len), 0);
        let cov = &mut s.cov[..len];
        // R37: surface pixel (x, y) shows raster pixel (x − dx, y − dy).
        raster.coverage_into((y - dy) as i32, (xs - dx) as i32, cov);
        let row = (y - region.y0) as usize * region.w + (xs - region.x0) as usize;
        if uniform {
            kernels.blend_row(
                &mut s.levels[base].buf[row..row + len],
                cov,
                inst.opacity,
                color,
            );
        } else {
            let r = (y - region.y0) as usize;
            let q0 = (xs - region.x0) as u32;
            let at = r * region.w;
            for run in s.receivers.spans(r, q0, q0 + len as u32) {
                if run.level == SKIP {
                    continue;
                }
                kernels.blend_row(
                    &mut s.levels[usize::from(run.level)].buf
                        [at + run.x0 as usize..at + run.x1 as usize],
                    &cov[(run.x0 - q0) as usize..(run.x1 - q0) as usize],
                    inst.opacity,
                    color,
                );
            }
        }
    }
}

/// [`composite_instance`] for an instance with a paint (R38, R50). `bx`
/// lies inside the paint's footprint.
fn composite_painted(
    kernels: Kernels,
    raster: &Raster,
    inst: &Instance,
    paint: &Painted,
    bx: Box2,
    region: Region,
    s: &mut Scratch,
) {
    let Some(bx) = bx.cut((region.x0, region.y0, region.x1(), region.y1())) else {
        return;
    };
    let (dx, dy) = (i64::from(inst.dx), i64::from(inst.dy));
    let color = inst.color.to_bytes();
    let len = (bx.x1 - bx.x0) as usize;
    let q0 = (bx.x0 - region.x0) as u32;
    let base = uniform_base(&s.levels);
    let uniform = base + 1 == s.levels.len();
    if !uniform && !s.receivers.valid {
        s.receivers.build(&s.levels, base, region.w, region.h);
    }
    let whole = Run {
        x0: q0,
        x1: q0 + len as u32,
        level: level_index(base),
    };
    s.cov.resize(s.cov.len().max(len), 0);
    s.colors.resize(s.colors.len().max(len), [0; 4]);
    for y in bx.y0..bx.y1 {
        let cov = &mut s.cov[..len];
        // R37: surface pixel (x, y) shows raster pixel (x − dx, y − dy).
        raster.coverage_into((y - dy) as i32, (bx.x0 - dx) as i32, cov);
        // Where src_a is 255, R39 gives src, which at s = 255 is the
        // paint's value: it is written straight into the level.
        let copy = paint.opaque() && inst.opacity == 255 && cov.iter().all(|&c| c == 255);
        let colors = &mut s.colors[..len];
        match paint.kind() {
            ImageKind::Coverage => paint.scale_coverage(bx.x0, y, cov, &mut s.values),
            ImageKind::Color if copy => {}
            ImageKind::Color => paint.colors(bx.x0, y, colors),
        }
        let r = (y - region.y0) as usize;
        let at = r * region.w;
        let (one, several) = if uniform {
            (Some(whole), None)
        } else {
            (None, Some(s.receivers.spans(r, whole.x0, whole.x1)))
        };
        for run in one.into_iter().chain(several.into_iter().flatten()) {
            if run.level == SKIP {
                continue;
            }
            let dst = &mut s.levels[usize::from(run.level)].buf
                [at + run.x0 as usize..at + run.x1 as usize];
            let part = (run.x0 - q0) as usize..(run.x1 - q0) as usize;
            match paint.kind() {
                ImageKind::Coverage => kernels.blend_row(dst, &cov[part], inst.opacity, color),
                ImageKind::Color if copy => paint.colors(bx.x0 + part.start as i64, y, dst),
                ImageKind::Color => {
                    kernels.blend_colors_row(dst, &colors[part.clone()], &cov[part], inst.opacity);
                }
            }
        }
    }
}

/// R41's stop below an opaque paint: writes to `visible` the instances of
/// `list` but those that an instance above them hides at every pixel of
/// the region, being composited onto the same stack level, with an opaque
/// paint of a colour image, and with coverage and opacity 255 throughout the
/// region. No texel is read. `cov` is scratch space.
fn find_visible(
    tables: &Tables,
    region: Region,
    list: &[u32],
    cov: &mut Vec<u8>,
    visible: &mut Vec<u32>,
) {
    visible.clear();
    cov.resize(cov.len().max(region.w), 0);
    let mut below = list;
    while let Some((&k, rest)) = below.split_last() {
        visible.push(k);
        below = rest;
        if !hides(tables, k, region, &mut cov[..region.w]) {
            continue;
        }
        // The innermost group g of k's chain that may be isolated; the
        // groups inside it are passed through (R48), so k is composited
        // onto what g's instances are composited onto, directly or when a
        // group below k closes. By R15 the instances below k in g come
        // next. With no such group that is the root, which holds all.
        let chain = tables.chain(tables.frame.instances[k as usize].group);
        let isolated = chain.iter().rposition(|&g| {
            let g = &tables.groups[g as usize];
            g.opacity < 255 || g.clip.is_some()
        });
        below = match isolated {
            None => &[],
            Some(depth) => {
                let in_g = |&k: &u32| {
                    let group = tables.frame.instances[k as usize].group;
                    tables.chain(group).get(depth) == Some(&chain[depth])
                };
                let n = below.iter().rev().take_while(|k| in_g(k)).count();
                &below[..below.len() - n]
            }
        };
    }
    visible.reverse();
}

/// Whether instance `k`'s src has alpha 255 at every pixel of the region
/// because its paint is opaque (R41). `cov` is scratch space for one row.
fn hides(tables: &Tables, k: u32, region: Region, cov: &mut [u8]) -> bool {
    let inst = &tables.frame.instances[k as usize];
    let opaque = matches!(&tables.paints[k as usize], Some(p) if p.opaque());
    let (raster, bx) = tables.instances[k as usize];
    opaque
        && inst.opacity == 255
        && bx.is_some_and(|b| region.is_inside(b))
        && (region.y0..region.y1()).all(|y| {
            let (i0, j) = (region.x0 - i64::from(inst.dx), y - i64::from(inst.dy));
            raster.coverage_into(j as i32, i0 as i32, cov);
            cov.iter().all(|&c| c == 255)
        })
}

#[cfg(test)]
mod clip_tests;

#[cfg(test)]
mod image_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use spinext_core::SurfaceSize;

    /// Every damaged tile, from [`damaged_rows`], as (column, row).
    fn tiles_of(rows: &[RowWork]) -> Vec<(u32, u32)> {
        rows.iter()
            .flat_map(|r| {
                r.regions
                    .iter()
                    .flat_map(move |&(c0, c1)| (c0..c1).map(move |c| (c, r.ty)))
            })
            .collect()
    }

    /// The damaged tile rows list exactly the tiles of D_T, each once, in
    /// order, for overlapping rectangles, rectangles cut at the surface's
    /// edges and example 9.6.
    ///
    /// Mutation checked: listing one tile column past each rectangle's
    /// last fails this test.
    #[test]
    fn damaged_rows_list_exactly_the_tiles_of_d_t() {
        let size = SurfaceSize::new(37, 29);
        let damage = [
            Rect::new(5, 3, 13, 4),
            Rect::new(9, 2, 30, 9),
            Rect::new(30, 20, 60, 40),
            Rect::new(-4, 27, 2, 28),
            Rect::new(7, 7, 7, 9),
        ];
        for tile in TileSize::ALL {
            let t = tile.pixels();
            let rows = damaged_rows(&grow_damage(&damage, tile, size), t);
            let got = tiles_of(&rows);
            let mut expected = Vec::new();
            for ty in 0..size.height.div_ceil(t) {
                for tx in 0..size.width.div_ceil(t) {
                    let (x, y) = ((tx * t) as i32, (ty * t) as i32);
                    if spinext_core::in_written_set(&damage, tile, size, x, y) {
                        expected.push((tx, ty));
                    }
                }
            }
            assert_eq!(got, expected, "T{t}");
            // A tile is in D_T in every pixel or in none.
            for &(tx, ty) in &got {
                for y in ty * t..(ty * t + t).min(size.height) {
                    for x in tx * t..(tx * t + t).min(size.width) {
                        assert!(spinext_core::in_written_set(
                            &damage, tile, size, x as i32, y as i32
                        ));
                    }
                }
            }
        }
    }
}
