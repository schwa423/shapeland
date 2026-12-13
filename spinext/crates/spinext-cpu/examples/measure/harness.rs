// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The core of the measurement harness: runs the counters of
//! `spinext/COUNTERS.md` and the test kit's workload statistics over one
//! recording at one text granularity, checks as it goes, and lays the
//! results out as rows of `frames.tsv` and `summary.tsv`.
//!
//! [`measure`] does the work for a list of tile sizes. For every frame it
//! rasterizes the fills that are new in that frame on one `cpu` renderer
//! and keeps each raster until the last frame that uses its fill, as
//! `play()` with `Reuse::Retain` does. It then counts the frame with the
//! step's damage, with whole-surface damage, and once per alignment class
//! of instances (tile-aligned in both axes, in one, in neither) and once
//! per motion class ([`motion_classes`]: at rest, moved as a window, moved
//! inside one, new) with the step's damage.
//!
//! It fails, with a message naming the frame, when one of these does not
//! hold:
//!
//! - the frame `play()` renders with the step's damage equals the frame it
//!   renders with whole-surface damage, inside D_T;
//! - the invariants of `tests/counters.rs`: the relations between a
//!   frame's counters, `tiles` against D_T counted pixel by pixel,
//!   `keys(T, sx, sy)` of each new raster against a lone unclipped
//!   instance of it, one source tile per key for instances aligned in both
//!   axes, and counts unchanged by rendering (checked on frame 0);
//! - the per-instance counts of the three alignment classes and of the
//!   four motion classes sum to the frame's, the motion class sizes agree
//!   with the workload's tallies of the same notions, and the new fills
//!   found here are the workload's.
//!
//! Comparing renders across granularities needs several calls: the
//! hashes of the whole-surface renders, and on request the renders
//! themselves, are returned for [`check_same_renders`] and
//! [`glyph_line_diffs`].
//!
//! [`measure_with`] with `clips` set adds, after every column of
//! [`columns`], the columns of [`clip_columns`]: the counters of
//! COUNTERS.md's "Group clips" with the step's damage and with
//! whole-surface damage, and the rasterization counts of the new fills
//! that a group clip of the frame names. The motion and alignment classes
//! are counted as without it: a clip belongs to no class.

use std::collections::{BTreeMap, BTreeSet};

use spinext_core::{
    Frame, RasterId, Rect, Renderer, SurfaceSize, Target, TileSize, grow_damage, in_written_set,
    prepare,
};
use spinext_cpu::CpuRenderer;
use spinext_cpu::counters::FrameCounts;
use spinext_testkit::hash::fnv1a64;
use spinext_testkit::multiapp::Recording;
use spinext_testkit::play::{DamageMode, Reuse, play};
use spinext_testkit::scene::{FillId, clip_fill};
use spinext_testkit::workload::{self, FrameStats};

/// How a column's frame values combine into its summary value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Agg {
    /// The sum over the frames.
    Sum,
    /// The largest value over the frames.
    Max,
}

/// A column of `FrameCounts` values: its name, its summary aggregation,
/// and the field it shows.
type CountColumn = (&'static str, Agg, fn(&FrameCounts) -> u64);

/// The `FrameCounts` fields as columns, in order; prefixed `d_` (step's
/// damage) and `w_` (whole surface).
const COUNT_COLUMNS: [CountColumn; 17] = [
    ("keys_all", Agg::Sum, |c| c.keys_all),
    ("keys_damage", Agg::Sum, |c| c.keys_damage),
    ("instances_all", Agg::Sum, |c| c.instances_all),
    ("instances_damage", Agg::Sum, |c| c.instances_damage),
    ("sorted_all", Agg::Sum, |c| c.sorted_all),
    ("sorted_damage", Agg::Sum, |c| c.sorted_damage),
    ("tiles", Agg::Sum, |c| c.tiles),
    ("tiles_touched", Agg::Sum, |c| c.tiles_touched),
    ("edge_keys", Agg::Sum, |c| c.edge_keys),
    ("span_keys", Agg::Sum, |c| c.span_keys),
    ("entries_read", Agg::Sum, |c| c.entries_read),
    ("max_keys_per_tile", Agg::Max, |c| c.max_keys_per_tile),
    ("blends", Agg::Sum, |c| c.blends),
    ("max_depth", Agg::Max, |c| c.max_depth),
    ("source_reads", Agg::Sum, |c| c.source_reads),
    ("source_entries_read", Agg::Sum, |c| c.source_entries_read),
    ("carry_reads", Agg::Sum, |c| c.carry_reads),
];

/// A workload column: its name and its value from a frame's
/// `workload::FrameStats` and T's position in `TileSize::ALL` (for
/// `moved_tiles`). Every workload column is summed.
type WorkloadColumn = (&'static str, fn(&FrameStats, usize) -> u64);

/// The workload columns; instance counts unless the name says segments.
const WORKLOAD_COLUMNS: [WorkloadColumn; 19] = [
    ("instances", |st, _| st.instances.instances),
    ("unchanged", |st, _| st.unchanged.instances),
    ("moved_whole", |st, _| st.moved_whole.instances),
    ("moved_tile", |st, t| st.moved_tiles[t].instances),
    ("new_fill_fractional", |st, _| {
        st.new_fill_fractional.instances
    }),
    ("new_fill_content", |st, _| st.new_fill_content.instances),
    ("restyled", |st, _| st.restyled.instances),
    ("added", |st, _| st.added.instances),
    ("removed", |st, _| st.removed.instances),
    ("moved_at_window", |st, _| st.moved_at_window.instances),
    ("moved_inside", |st, _| st.moved_inside.instances),
    ("in_damage", |st, _| st.in_damage.instances),
    ("fills_in_use", |st, _| st.fills_in_use),
    ("segments_in_use", |st, _| st.segments_in_use),
    ("new_fills", |st, _| st.new_fills),
    ("new_fill_segments", |st, _| st.new_fill_segments),
    ("damaged_pixels", |st, _| st.damaged_pixels),
    ("surface_pixels", |st, _| st.surface_pixels),
    ("instance_segments", |st, _| st.instances.segments),
];

/// The counters of COUNTERS.md's "Group clips" as columns, in order;
/// prefixed `d_` and `w_` as [`COUNT_COLUMNS`] are.
const CLIP_COUNT_COLUMNS: [CountColumn; 10] = [
    ("clip_keys_all", Agg::Sum, |c| c.clip_keys_all),
    ("clip_keys_damage", Agg::Sum, |c| c.clip_keys_damage),
    ("clip_edge_keys", Agg::Sum, |c| c.clip_edge_keys),
    ("clip_span_keys", Agg::Sum, |c| c.clip_span_keys),
    ("clip_entries_read", Agg::Sum, |c| c.clip_entries_read),
    ("group_tiles_skipped", Agg::Sum, |c| c.group_tiles_skipped),
    ("group_tiles_passed", Agg::Sum, |c| c.group_tiles_passed),
    ("group_tiles_isolated", Agg::Sum, |c| c.group_tiles_isolated),
    ("keys_skipped", Agg::Sum, |c| c.keys_skipped),
    ("max_levels", Agg::Max, |c| c.max_levels),
];

/// The rasterization columns of the clip fills alone: sums over the
/// fills new this frame that a group clip of the frame names.
const CLIP_RASTER_FIELDS: [&str; 4] = [
    "clip_raster_segments",
    "clip_raster_pieces",
    "clip_raster_entries",
    "clip_raster_keys",
];

/// The rasterization columns: sums over the fills new this frame.
const RASTER_FIELDS: [&str; 4] = [
    "raster_segments",
    "raster_pieces",
    "raster_entries",
    "raster_keys",
];

/// The alignment classes, by the number of axes in which an instance's
/// offset is a multiple of T; see [`alignment_class`].
pub const CLASSES: [(&str, u8); 3] = [("aligned2", 2), ("aligned1", 1), ("aligned0", 0)];

/// The alignment class of an instance with offset (`dx`, `dy`) at tile
/// size `tile`, as an index into [`CLASSES`]: the class whose number of
/// axes is the number of axes in which the offset is a multiple of T.
pub fn alignment_class(dx: i32, dy: i32, tile: TileSize) -> usize {
    let t = tile.pixels() as i32;
    let axes = u8::from(dx.rem_euclid(t) == 0) + u8::from(dy.rem_euclid(t) == 0);
    CLASSES
        .iter()
        .position(|&(_, a)| a == axes)
        .expect("a class for 0, 1 and 2 axes")
}

/// A column of one `FrameCounts` field per class: the field's name and
/// the field.
type ClassColumn = (&'static str, fn(&FrameCounts) -> u64);

/// The per-class columns, all with the step's damage.
const CLASS_COLUMNS: [ClassColumn; 4] = [
    ("keys_damage", |c| c.keys_damage),
    ("source_reads", |c| c.source_reads),
    ("source_entries_read", |c| c.source_entries_read),
    ("carry_reads", |c| c.carry_reads),
];

/// The motion classes of an instance at a step, in column order; see
/// [`motion_classes`].
pub const MOTIONS: [&str; 4] = ["rest", "moved_window", "moved_inside", "new"];

/// The per-motion-class columns, all with the step's damage.
const MOTION_COLUMNS: [ClassColumn; 7] = [
    ("instances_damage", |c| c.instances_damage),
    ("keys_damage", |c| c.keys_damage),
    ("entries_read", |c| c.entries_read),
    ("blends", |c| c.blends),
    ("source_reads", |c| c.source_reads),
    ("source_entries_read", |c| c.source_entries_read),
    ("carry_reads", |c| c.carry_reads),
];

/// Every numeric column of `frames.tsv`, in order, with its summary
/// aggregation: [`base_columns`], then the motion-class columns.
pub fn columns() -> Vec<(String, Agg)> {
    let mut out = base_columns();
    out.extend(MOTIONS.iter().map(|c| (format!("instances_{c}"), Agg::Sum)));
    for (field, _) in MOTION_COLUMNS {
        for c in MOTIONS {
            out.push((format!("d_{field}_{c}"), Agg::Sum));
        }
    }
    out
}

/// The columns [`measure_with`] adds after [`columns`] when asked for
/// clips: [`CLIP_COUNT_COLUMNS`] prefixed `d_`, then `w_`, then the clip
/// fills' rasterization counts.
pub fn clip_columns() -> Vec<(String, Agg)> {
    let mut out = Vec::new();
    for prefix in ["d", "w"] {
        out.extend(
            CLIP_COUNT_COLUMNS
                .iter()
                .map(|(n, a, _)| (format!("{prefix}_{n}"), *a)),
        );
    }
    out.extend(
        CLIP_RASTER_FIELDS
            .iter()
            .map(|n| ((*n).to_string(), Agg::Sum)),
    );
    out
}

/// Every numeric column of a row: [`columns`], then, when `clips` is set,
/// [`clip_columns`].
pub fn columns_for(clips: bool) -> Vec<(String, Agg)> {
    let mut out = columns();
    if clips {
        out.extend(clip_columns());
    }
    out
}

/// The numeric columns that come before the histograms in `summary.tsv`.
pub fn base_columns() -> Vec<(String, Agg)> {
    let mut out: Vec<(String, Agg)> = WORKLOAD_COLUMNS
        .iter()
        .map(|(n, _)| ((*n).to_string(), Agg::Sum))
        .collect();
    out.extend(RASTER_FIELDS.iter().map(|n| ((*n).to_string(), Agg::Sum)));
    for prefix in ["d", "w"] {
        out.extend(
            COUNT_COLUMNS
                .iter()
                .map(|(n, a, _)| (format!("{prefix}_{n}"), *a)),
        );
    }
    for (field, _) in CLASS_COLUMNS {
        for (class, _) in CLASSES {
            out.push((format!("d_{field}_{class}"), Agg::Sum));
        }
    }
    out.push((DIFF_PIXELS.to_string(), Agg::Sum));
    out.push((DIFF_MAX.to_string(), Agg::Max));
    out
}

/// The column of pixels where the glyph render differs from the line
/// render; set on glyph rows by [`set_glyph_line_diffs`], 0 elsewhere.
pub const DIFF_PIXELS: &str = "glyph_line_diff_pixels";
/// The column of the largest absolute channel difference between the
/// glyph and line renders; as [`DIFF_PIXELS`].
pub const DIFF_MAX: &str = "glyph_line_diff_max";

/// The largest channel difference [`glyph_line_diffs`] accepts. A loose
/// guard set with the measurement plan, well above the largest
/// difference observed, 7 levels.
pub const DIFF_MAX_LIMIT: u64 = 16;
/// The largest share of the surface's pixels, in percent, that
/// [`glyph_line_diffs`] accepts as differing. A loose guard set with the
/// measurement plan, well above the most pixels observed to differ in
/// one frame, 30.
pub const DIFF_PIXELS_PERCENT_LIMIT: u64 = 1;

/// The key columns that start every row of both files.
pub const KEY_COLUMNS: [&str; 3] = ["recording", "granularity", "tile"];

/// One row of `frames.tsv`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameRow {
    /// The recording's name.
    pub recording: String,
    /// The granularity's name.
    pub granularity: String,
    /// T in pixels.
    pub tile: u32,
    /// The frame, from 0.
    pub frame: usize,
    /// One value per entry of [`columns`].
    pub values: Vec<u64>,
    /// `keys_per_tile` with the step's damage.
    pub hist_damage: Vec<u64>,
    /// `keys_per_tile` with whole-surface damage.
    pub hist_whole: Vec<u64>,
}

/// One row of `summary.tsv`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SummaryRow {
    /// The recording's name.
    pub recording: String,
    /// The granularity's name.
    pub granularity: String,
    /// T in pixels.
    pub tile: u32,
    /// The number of frames.
    pub frames: u64,
    /// One value per entry of [`columns`], aggregated as it says.
    pub values: Vec<u64>,
    /// The frames' `hist_damage` summed bucket by bucket.
    pub hist_damage: Vec<u64>,
    /// The frames' `hist_whole` summed bucket by bucket.
    pub hist_whole: Vec<u64>,
}

/// What [`measure`] returns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Measured {
    /// Rows by tile size in the order given, then by frame.
    pub rows: Vec<FrameRow>,
    /// The FNV-1a hash of each frame rendered with whole-surface damage.
    pub render_hashes: Vec<u64>,
    /// Those frames themselves when [`measure`] was asked to keep them,
    /// else empty.
    pub renders: Vec<Target>,
}

/// Fails with `$($msg)*` when `$cond` is false.
macro_rules! check {
    ($cond:expr, $($msg:tt)*) => {
        if !$cond {
            return Err(format!($($msg)*));
        }
    };
}

/// Measures `rec` at each tile size of `tiles`; `recording` and
/// `granularity` name it in the rows and in error messages. The
/// whole-surface renders are returned when `keep_renders` is set. The
/// [`DIFF_PIXELS`] and [`DIFF_MAX`] columns are left 0. Rows have the
/// values of [`columns`].
pub fn measure(
    recording: &str,
    granularity: &str,
    rec: &Recording,
    tiles: &[TileSize],
    keep_renders: bool,
) -> Result<Measured, String> {
    measure_with(recording, granularity, rec, tiles, keep_renders, false)
}

/// [`measure`], with the values of [`columns_for`]`(clips)` in each row.
pub fn measure_with(
    recording: &str,
    granularity: &str,
    rec: &Recording,
    tiles: &[TileSize],
    keep_renders: bool,
    clips: bool,
) -> Result<Measured, String> {
    let at = |k: usize, tile: Option<TileSize>| match tile {
        Some(t) => format!("{recording} {granularity} T{} frame {k}", t.pixels()),
        None => format!("{recording} {granularity} frame {k}"),
    };
    let scenes: Vec<_> = rec.sequence.scenes().collect();
    let size = rec.sequence.initial.frame.size;
    let whole = [Rect::of_surface(size)];
    let step_damage = |k: usize| -> Vec<Rect> {
        if k == 0 {
            whole.to_vec()
        } else {
            scenes[k].frame.damage.clone()
        }
    };
    let stats = workload::analyze(&rec.sequence, &rec.keys, prepare)
        .map_err(|e| format!("{recording} {granularity}: workload: {e}"))?;

    // Rendering: whole-surface damage every frame, then the step's damage
    // at each tile size, compared inside D_T.
    let full = play(
        &rec.sequence,
        prepare,
        &mut CpuRenderer::new(),
        Reuse::Retain,
        DamageMode::Full,
        TileSize::T4,
    )
    .map_err(|e| format!("{recording} {granularity}: play, whole damage: {e}"))?;
    let render_hashes = full.iter().map(|t| fnv1a64(t.as_bytes())).collect();
    for &tile in tiles {
        let incremental = play(
            &rec.sequence,
            prepare,
            &mut CpuRenderer::new(),
            Reuse::Retain,
            DamageMode::Minimal,
            tile,
        )
        .map_err(|e| format!("{recording} {granularity}: play, step damage: {e}"))?;
        for (k, (a, b)) in incremental.iter().zip(&full).enumerate() {
            if let Some((x, y)) = differs_in_written_set(a, b, &step_damage(k), tile) {
                return Err(format!(
                    "{}: rendered with the step's damage, pixel ({x}, {y}) differs from the whole render",
                    at(k, Some(tile))
                ));
            }
        }
    }

    // The last frame that uses each fill.
    let mut last_use: BTreeMap<FillId, usize> = BTreeMap::new();
    for (k, scene) in scenes.iter().enumerate() {
        for id in scene.frame.used_fills() {
            last_use.insert(id, k);
        }
    }

    let mut r = CpuRenderer::new();
    let mut held: BTreeMap<FillId, RasterId> = BTreeMap::new();
    let mut per_tile: Vec<Vec<FrameRow>> = vec![Vec::new(); tiles.len()];
    for (k, scene) in scenes.iter().enumerate() {
        let used = scene.frame.used_fills();
        let clip_fills: BTreeSet<FillId> =
            scene.frame.groups.iter().filter_map(clip_fill).collect();
        let mut new: Vec<RasterId> = Vec::new();
        // The new rasters whose fill a group clip names.
        let mut new_clips: Vec<RasterId> = Vec::new();
        let mut new_segments = 0;
        for &id in &used {
            if held.contains_key(&id) {
                continue;
            }
            let prepared = prepare(&scene.fills[&id])
                .map_err(|e| format!("{}: preparing {id}: {e}", at(k, None)))?;
            let raster = r
                .rasterize(&prepared)
                .map_err(|e| format!("{}: rasterizing {id}: {e}", at(k, None)))?;
            held.insert(id, raster);
            new.push(raster);
            if clip_fills.contains(&id) {
                new_clips.push(raster);
            }
            new_segments += prepared.segments.len() as u64;
        }
        let st = &stats.frames[k];
        check!(
            new.len() as u64 == st.new_fills && new_segments == st.new_fill_segments,
            "{}: {} new fills of {new_segments} segments, the workload says {} of {}",
            at(k, None),
            new.len(),
            st.new_fills,
            st.new_fill_segments
        );
        let (mut segments, mut pieces, mut entries) = (0, 0, 0);
        for &id in &new {
            let c = r.raster_counts(id).expect("held");
            segments += c.segments;
            pieces += c.pieces;
            entries += c.entries;
        }
        check!(
            segments == new_segments,
            "{}: raster segment counts disagree with preparation",
            at(k, None)
        );
        let (mut clip_segments, mut clip_pieces, mut clip_entries) = (0, 0, 0);
        for &id in &new_clips {
            let c = r.raster_counts(id).expect("held");
            clip_segments += c.segments;
            clip_pieces += c.pieces;
            clip_entries += c.entries;
        }

        let mut frame = scene
            .to_frame(&held)
            .map_err(|id| format!("{}: {id} not rasterized", at(k, None)))?;
        let damage = step_damage(k);
        frame.damage = damage.clone();
        check!(
            frame.instances.len() == scene.frame.instances.len(),
            "{}: the frame's instances differ from the scene's",
            at(k, None)
        );
        let motions = motion_classes(rec, k);
        let mut motion_sizes = [0u64; 4];
        for &m in &motions {
            motion_sizes[m] += 1;
        }
        check_motions(&motion_sizes, st).map_err(|e| format!("{}: {e}", at(k, None)))?;

        for (ti, &tile) in tiles.iter().enumerate() {
            let here = at(k, Some(tile));
            let tile_index = TileSize::ALL
                .iter()
                .position(|&t| t == tile)
                .expect("a tile size");
            let (mut keys, mut clip_keys) = (0, 0);
            for &id in &new {
                let tc = r.raster_tiles(id, tile, 0, 0).expect("held");
                keys += tc.keys();
                if new_clips.contains(&id) {
                    clip_keys += tc.keys();
                }
                check_lone_instance(&mut r, id, tile).map_err(|e| format!("{here}: {e}"))?;
            }

            let count = |r: &CpuRenderer, f: &Frame, d: &[Rect]| {
                r.frame_counts(f, d, tile)
                    .map_err(|e| format!("{here}: frame_counts: {e}"))
            };
            let d = count(&r, &frame, &damage)?;
            let w = count(&r, &frame, &whole)?;
            check_counts(&d, &w, &frame, &damage, tile).map_err(|e| format!("{here}: {e}"))?;
            check_counts(&w, &w, &frame, &whole, tile)
                .map_err(|e| format!("{here}, whole damage: {e}"))?;
            if clips {
                check_clip_counts(&d, &w).map_err(|e| format!("{here}: {e}"))?;
            }

            if k == 0 {
                // Counts do not change with rendering.
                let rasters: Vec<_> = held.values().map(|&id| r.raster_counts(id)).collect();
                let mut target = Target::new(size);
                r.render(&frame, tile, &mut target)
                    .map_err(|e| format!("{here}: render: {e}"))?;
                check!(
                    count(&r, &frame, &damage)? == d && count(&r, &frame, &whole)? == w,
                    "{here}: frame counts changed with rendering"
                );
                let after: Vec<_> = held.values().map(|&id| r.raster_counts(id)).collect();
                check!(
                    rasters == after,
                    "{here}: raster counts changed with rendering"
                );
            }

            // The alignment classes.
            let mut class_counts = Vec::with_capacity(CLASSES.len());
            for (class, (name, axes)) in CLASSES.into_iter().enumerate() {
                let mut sub = frame.clone();
                sub.instances
                    .retain(|i| alignment_class(i.dx, i.dy, tile) == class);
                let c = count(&r, &sub, &damage)?;
                if axes == 2 {
                    check!(
                        c.source_reads == c.keys_damage && c.source_entries_read == c.entries_read,
                        "{here}: aligned instances read {} source tiles for {} keys, {} entries for {}",
                        c.source_reads,
                        c.keys_damage,
                        c.source_entries_read,
                        c.entries_read
                    );
                }
                check!(
                    c.instances_damage <= d.instances_damage,
                    "{here}: class {name} has more instances than the frame"
                );
                class_counts.push(c);
            }
            let sum = |f: fn(&FrameCounts) -> u64| class_counts.iter().map(f).sum::<u64>();
            check!(
                sum(|c| c.keys_all) == d.keys_all
                    && sum(|c| c.keys_damage) == d.keys_damage
                    && sum(|c| c.entries_read) == d.entries_read
                    && sum(|c| c.blends) == d.blends
                    && sum(|c| c.source_reads) == d.source_reads
                    && sum(|c| c.source_entries_read) == d.source_entries_read
                    && sum(|c| c.carry_reads) == d.carry_reads
                    && sum(|c| c.instances_all) == d.instances_all,
                "{here}: the alignment classes do not sum to the frame"
            );

            let mut values = Vec::with_capacity(columns_for(clips).len());
            values.extend(WORKLOAD_COLUMNS.iter().map(|(_, f)| f(st, tile_index)));
            values.extend([segments, pieces, entries, keys]);
            values.extend(COUNT_COLUMNS.iter().map(|(_, _, f)| f(&d)));
            values.extend(COUNT_COLUMNS.iter().map(|(_, _, f)| f(&w)));
            for (_, f) in CLASS_COLUMNS {
                values.extend(class_counts.iter().map(f));
            }
            values.extend([0, 0]);

            // The motion classes.
            let mut motion_counts = Vec::with_capacity(MOTIONS.len());
            for m in 0..MOTIONS.len() {
                let mut sub = frame.clone();
                sub.instances = frame
                    .instances
                    .iter()
                    .zip(&motions)
                    .filter(|(_, c)| **c == m)
                    .map(|(i, _)| *i)
                    .collect();
                motion_counts.push(count(&r, &sub, &damage)?);
            }
            for (field, f) in MOTION_COLUMNS {
                let parts: u64 = motion_counts.iter().map(f).sum();
                let total = f(&d);
                check!(
                    parts == total,
                    "{here}: the motion classes' {field} sum to {parts}, the frame's is {total}"
                );
            }
            values.extend(motion_sizes);
            for (_, f) in MOTION_COLUMNS {
                values.extend(motion_counts.iter().map(f));
            }
            if clips {
                values.extend(CLIP_COUNT_COLUMNS.iter().map(|(_, _, f)| f(&d)));
                values.extend(CLIP_COUNT_COLUMNS.iter().map(|(_, _, f)| f(&w)));
                values.extend([clip_segments, clip_pieces, clip_entries, clip_keys]);
            }
            per_tile[ti].push(FrameRow {
                recording: recording.to_string(),
                granularity: granularity.to_string(),
                tile: tile.pixels(),
                frame: k,
                values,
                hist_damage: d.keys_per_tile.clone(),
                hist_whole: w.keys_per_tile.clone(),
            });
        }

        for id in used {
            if last_use[&id] == k {
                let raster = held.remove(&id).expect("held");
                r.release(raster)
                    .map_err(|e| format!("{}: release: {e}", at(k, None)))?;
            }
        }
    }
    Ok(Measured {
        rows: per_tile.into_iter().flatten().collect(),
        render_hashes,
        renders: if keep_renders { full } else { Vec::new() },
    })
}

/// The motion class of each instance of frame `k` of `rec`, as an index
/// into [`MOTIONS`], against frame k − 1 with instances matched by key:
///
/// - `rest` (0): same fill and offset;
/// - `moved_window` (1): same fill at another offset, and some group of
///   its chain is a moved window: every instance of that group or of a
///   group below it that is present in both frames kept its fill and
///   moved by the same nonzero amount. The whole chain is looked at so
///   that content moved with an enclosing group counts as a rigid group
///   move; with nested groups that includes a child group moved as a
///   whole inside its window, such as a scrolled view. Every recording
///   measured here has groups of depth 1 only, so this reading changes no
///   number;
/// - `moved_inside` (2): same fill at another offset, otherwise;
/// - `new` (3): absent from frame k − 1, or its fill changed.
///
/// Every instance of frame 0 is `new`.
pub fn motion_classes(rec: &Recording, k: usize) -> Vec<usize> {
    let scenes: Vec<_> = rec.sequence.scenes().collect();
    let frame = &scenes[k].frame;
    let Some(p) = k.checked_sub(1) else {
        return vec![3; frame.instances.len()];
    };
    let prev = &scenes[p].frame;
    let prev_at: BTreeMap<_, usize> = rec.keys[p]
        .iter()
        .enumerate()
        .map(|(j, key)| (*key, j))
        .collect();
    // For each instance: None when absent before; Some(None) when present
    // but not moved (same offset, or fill changed); Some(Some(delta)) when
    // moved with the same fill.
    let moves: Vec<Option<Option<(i32, i32)>>> = frame
        .instances
        .iter()
        .zip(&rec.keys[k])
        .map(|(inst, key)| {
            prev_at.get(key).map(|&j| {
                let old = &prev.instances[j];
                let delta = (inst.dx - old.dx, inst.dy - old.dy);
                (old.fill == inst.fill && delta != (0, 0)).then_some(delta)
            })
        })
        .collect();
    // Per group (index g − 1): None unseen, Some(Some(d)) all moved by d,
    // Some(None) mixed.
    let mut groups: Vec<Option<Option<(i32, i32)>>> = vec![None; frame.groups.len()];
    for (inst, m) in frame.instances.iter().zip(&moves) {
        let Some(m) = m else { continue };
        for g in frame.chain(inst.group) {
            let slot = &mut groups[g as usize - 1];
            *slot = match (*slot, m) {
                (None, Some(d)) => Some(Some(*d)),
                (Some(Some(e)), Some(d)) if e == *d => Some(Some(e)),
                _ => Some(None),
            };
        }
    }
    frame
        .instances
        .iter()
        .zip(&rec.keys[k])
        .zip(&moves)
        .map(|((inst, key), m)| match m {
            None => 3,
            Some(Some(_)) => {
                let window = frame
                    .chain(inst.group)
                    .into_iter()
                    .any(|g| matches!(groups[g as usize - 1], Some(Some(_))));
                if window { 1 } else { 2 }
            }
            Some(None) => {
                let old = &prev.instances[prev_at[key]];
                if old.fill == inst.fill { 0 } else { 3 }
            }
        })
        .collect()
}

/// The motion class sizes against the workload's tallies where the two
/// are the same notion: `rest` is the sum of `unchanged` and `restyled`;
/// the sum of `moved_window` and `moved_inside` is `moved_whole`; `new` is
/// the sum of `added`, `new_fill_content` and `new_fill_fractional`.
fn check_motions(sizes: &[u64; 4], st: &FrameStats) -> Result<(), String> {
    check!(
        sizes[0] == st.unchanged.instances + st.restyled.instances,
        "rest {} != unchanged {} + restyled {}",
        sizes[0],
        st.unchanged.instances,
        st.restyled.instances
    );
    check!(
        sizes[1] + sizes[2] == st.moved_whole.instances,
        "moved_window {} + moved_inside {} != moved_whole {}",
        sizes[1],
        sizes[2],
        st.moved_whole.instances
    );
    check!(
        sizes[3]
            == st.added.instances
                + st.new_fill_content.instances
                + st.new_fill_fractional.instances,
        "new {} != added + new_fill_content + new_fill_fractional",
        sizes[3]
    );
    Ok(())
}

/// The first pixel of D_T (from `damage`) where `a` and `b` differ.
fn differs_in_written_set(
    a: &Target,
    b: &Target,
    damage: &[Rect],
    tile: TileSize,
) -> Option<(i32, i32)> {
    let size = a.size();
    let stride = size.width as usize * 4;
    let (a, b) = (a.as_bytes(), b.as_bytes());
    for g in grow_damage(damage, tile, size) {
        for y in g.y0..g.y1 {
            let row = y as usize * stride;
            let (s, e) = (row + g.x0 as usize * 4, row + g.x1 as usize * 4);
            if a[s..e] != b[s..e] {
                let x = (s..e).step_by(4).position(|p| a[p..p + 4] != b[p..p + 4]);
                return Some((g.x0 + x.expect("a differing pixel") as i32, y));
            }
        }
    }
    None
}

/// The tiles of D_T counted independently: D_T is a union of whole tiles
/// cut to the surface, so a tile is in it iff its top-left pixel is.
fn tiles_of(damage: &[Rect], tile: TileSize, size: SurfaceSize) -> u64 {
    let grown = grow_damage(damage, tile, size);
    let t = tile.pixels();
    let mut n = 0;
    for ty in 0..size.height.div_ceil(t) {
        for tx in 0..size.width.div_ceil(t) {
            let (x, y) = ((tx * t) as i32, (ty * t) as i32);
            let inside = grown.iter().any(|g| g.contains(x, y));
            debug_assert_eq!(inside, in_written_set(damage, tile, size, x, y));
            n += u64::from(inside);
        }
    }
    n
}

/// The invariants of `tests/counters.rs`'s `invariants_between_counters`
/// for counts `c` of `frame` with `damage`, and `w` with whole-surface
/// damage.
fn check_counts(
    c: &FrameCounts,
    w: &FrameCounts,
    frame: &Frame,
    damage: &[Rect],
    tile: TileSize,
) -> Result<(), String> {
    check!(
        w.keys_damage == w.keys_all && w.instances_damage == w.instances_all,
        "whole-surface damage counts differ from the _all counts"
    );
    check!(
        c.keys_all == w.keys_all && c.instances_all == w.instances_all,
        "_all counts depend on the damage"
    );
    check!(
        c.keys_damage <= c.keys_all && c.instances_damage <= c.instances_all,
        "damage counts exceed _all counts"
    );
    check!(
        c.edge_keys + c.span_keys == c.keys_damage,
        "edge_keys + span_keys != keys_damage"
    );
    check!(
        c.sorted_all == c.keys_all && c.sorted_damage == c.keys_damage,
        "sorted counts differ from key counts"
    );
    let tiles = tiles_of(damage, tile, frame.size);
    check!(
        c.tiles == tiles,
        "tiles {} but D_T has {tiles} tiles",
        c.tiles
    );
    check!(c.tiles_touched <= c.tiles, "tiles_touched > tiles");
    let h = &c.keys_per_tile;
    check!(
        h.len() as u64 == c.max_keys_per_tile + 1,
        "histogram length is not max_keys_per_tile + 1"
    );
    check!(
        h.iter().sum::<u64>() == c.tiles,
        "histogram does not sum to tiles"
    );
    let weighted: u64 = h.iter().enumerate().map(|(n, &k)| n as u64 * k).sum();
    check!(
        weighted == c.keys_damage,
        "histogram weighted sum {weighted} != keys_damage {}",
        c.keys_damage
    );
    check!(
        c.tiles - h[0] == c.tiles_touched,
        "tiles - histogram[0] != tiles_touched"
    );
    check!(
        c.blends <= c.tiles * u64::from(tile.pixels()).pow(2) * frame.instances.len() as u64,
        "blends exceed tiles · T² · instances"
    );
    Ok(())
}

/// Relations between the "Group clips" counters of COUNTERS.md, for
/// counts `c` with the step's damage and `w` with whole-surface damage.
fn check_clip_counts(c: &FrameCounts, w: &FrameCounts) -> Result<(), String> {
    check!(
        c.clip_keys_all == w.clip_keys_all && w.clip_keys_damage == w.clip_keys_all,
        "clip_keys_all depends on the damage, or whole-surface clip_keys_damage differs from it"
    );
    for (name, x) in [("step", c), ("whole", w)] {
        check!(
            x.clip_keys_damage <= x.clip_keys_all
                && x.clip_edge_keys + x.clip_span_keys == x.clip_keys_damage,
            "{name} damage: clip key counts disagree"
        );
        check!(
            x.keys_skipped <= x.keys_damage && x.max_levels <= x.max_depth,
            "{name} damage: keys_skipped exceeds keys_damage or max_levels max_depth"
        );
    }
    Ok(())
}

/// `invariant_lone_instance_keys_equal_raster_keys` for raster `id` at
/// tile size `tile`, shifts (0, 0) and (T − 1, 1): a lone unclipped
/// instance at an offset with that remainder, on a surface that holds the
/// raster's entries, has `keys_all`, `edge_keys` and `span_keys` equal to
/// the raster's tile counts and reads all its entries.
fn check_lone_instance(r: &mut CpuRenderer, id: RasterId, tile: TileSize) -> Result<(), String> {
    let value = r.raster_value(id).map_err(|e| e.to_string())?;
    let Some((i0, i1, j0, j1)) =
        value
            .iter()
            .fold(None::<(i32, i32, i32, i32)>, |b, (i, j, _, _)| {
                Some(match b {
                    None => (i, i, j, j),
                    Some((i0, i1, j0, j1)) => (i0.min(i), i1.max(i), j0.min(j), j1.max(j)),
                })
            })
    else {
        return Ok(());
    };
    let t = tile.pixels() as i32;
    for (sx, sy) in [(0, 0), (t - 1, 1)] {
        let dx = sx - t * i0.div_euclid(t);
        let dy = sy - t * j0.div_euclid(t);
        let (w, h) = (i1 + dx + 1, j1 + dy + 1);
        if w > 8192 || h > 8192 {
            continue;
        }
        let size = SurfaceSize::new(w as u32, h as u32);
        let surface = Rect::of_surface(size);
        let mut frame = Frame::new(size, spinext_core::Color::TRANSPARENT);
        frame.instances.push(spinext_core::Instance {
            raster: id,
            dx,
            dy,
            color: spinext_core::Color::WHITE,
            opacity: 255,
            clip: surface,
            group: 0,
        });
        frame.damage = vec![surface];
        let c = r
            .frame_counts(&frame, &[surface], tile)
            .map_err(|e| e.to_string())?;
        let k = r
            .raster_tiles(id, tile, sx as u32, sy as u32)
            .expect("held");
        let entries = r.raster_counts(id).expect("held").entries;
        check!(
            c.keys_all == k.keys()
                && c.edge_keys == k.edge_tiles
                && c.span_keys == k.span_tiles
                && c.entries_read == entries,
            "{id:?} shift ({sx}, {sy}): a lone instance's keys differ from the raster's"
        );
    }
    Ok(())
}

/// For each frame, the number of pixels where `glyph` and `line` differ
/// and the largest absolute difference in any channel. Fails when the
/// frame counts differ, or when a frame's largest difference exceeds
/// [`DIFF_MAX_LIMIT`] or its differing pixels exceed
/// [`DIFF_PIXELS_PERCENT_LIMIT`] percent of the surface: shared edge
/// pixels of adjacent glyphs, blended per glyph or summed in one fill,
/// differ by a few levels on few pixels, and anything more points at
/// another cause.
pub fn glyph_line_diffs(
    recording: &str,
    glyph: &[Target],
    line: &[Target],
) -> Result<Vec<(u64, u64)>, String> {
    check!(
        glyph.len() == line.len(),
        "{recording}: glyph has {} frames, line {}",
        glyph.len(),
        line.len()
    );
    let mut out = Vec::with_capacity(glyph.len());
    for (k, (a, b)) in glyph.iter().zip(line).enumerate() {
        check!(
            a.size() == b.size(),
            "{recording} frame {k}: glyph and line surfaces differ in size"
        );
        let (mut pixels, mut max) = (0u64, 0u64);
        for (p, q) in a
            .as_bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_bytes().as_chunks::<4>().0)
        {
            if p != q {
                pixels += 1;
                for (u, v) in p.iter().zip(q) {
                    max = max.max(u64::from(u.abs_diff(*v)));
                }
            }
        }
        let size = a.size();
        let surface = u64::from(size.width) * u64::from(size.height);
        check!(
            max <= DIFF_MAX_LIMIT && pixels * 100 <= surface * DIFF_PIXELS_PERCENT_LIMIT,
            "{recording} frame {k}: glyph and line renders differ on {pixels} of {surface} pixels, by up to {max} levels"
        );
        out.push((pixels, max));
    }
    Ok(out)
}

/// Sets the [`DIFF_PIXELS`] and [`DIFF_MAX`] columns of `rows` (one
/// measurement's rows) from `diffs`, indexed by frame.
pub fn set_glyph_line_diffs(rows: &mut [FrameRow], diffs: &[(u64, u64)]) {
    let names: Vec<String> = columns().into_iter().map(|(n, _)| n).collect();
    let at = |name: &str| names.iter().position(|n| n == name).expect("a column");
    let (pi, mi) = (at(DIFF_PIXELS), at(DIFF_MAX));
    for row in rows {
        let (pixels, max) = diffs[row.frame];
        row.values[pi] = pixels;
        row.values[mi] = max;
    }
}

/// Fails unless every measurement in `hashes` (name, per-frame hashes)
/// renders the same bytes as every other, frame by frame. The message
/// names, for each pair that differs, how many frames differ and the
/// first.
pub fn check_same_renders(recording: &str, hashes: &[(&str, &[u64])]) -> Result<(), String> {
    let mut problems = Vec::new();
    for (i, (a, ha)) in hashes.iter().enumerate() {
        for (b, hb) in &hashes[i + 1..] {
            if ha.len() != hb.len() {
                problems.push(format!("{a} has {} frames, {b} {}", ha.len(), hb.len()));
                continue;
            }
            let differ: Vec<usize> = (0..ha.len()).filter(|&k| ha[k] != hb[k]).collect();
            if let Some(first) = differ.first() {
                problems.push(format!(
                    "{a} and {b} render different bytes in {} of {} frames, first frame {first}",
                    differ.len(),
                    ha.len()
                ));
            }
        }
    }
    check!(problems.is_empty(), "{recording}: {}", problems.join("; "));
    Ok(())
}

// ------------------------------------------------------------------- output

/// A histogram as `n:count` pairs for its nonzero buckets, comma
/// separated; `-` when every bucket is 0.
pub fn histogram_string(h: &[u64]) -> String {
    let parts: Vec<String> = h
        .iter()
        .enumerate()
        .filter(|(_, c)| **c != 0)
        .map(|(n, c)| format!("{n}:{c}"))
        .collect();
    if parts.is_empty() {
        "-".into()
    } else {
        parts.join(",")
    }
}

/// The header line of `frames.tsv`.
pub fn frames_header() -> String {
    frames_header_for(false)
}

/// The header line of a frames file whose rows have the values of
/// [`columns_for`]`(clips)`.
pub fn frames_header_for(clips: bool) -> String {
    let mut cols: Vec<String> = KEY_COLUMNS.iter().map(|s| (*s).to_string()).collect();
    cols.push("frame".into());
    cols.extend(columns_for(clips).into_iter().map(|(n, _)| n));
    cols.push("d_keys_per_tile".into());
    cols.push("w_keys_per_tile".into());
    cols.join("\t")
}

/// A line of `frames.tsv`.
pub fn frame_line(row: &FrameRow) -> String {
    let mut cols = vec![
        row.recording.clone(),
        row.granularity.clone(),
        row.tile.to_string(),
        row.frame.to_string(),
    ];
    cols.extend(row.values.iter().map(u64::to_string));
    cols.push(histogram_string(&row.hist_damage));
    cols.push(histogram_string(&row.hist_whole));
    cols.join("\t")
}

/// The header line of `summary.tsv`: the key columns, `frames`,
/// [`base_columns`], the two histograms, then the other columns.
pub fn summary_header() -> String {
    summary_header_for(false)
}

/// The header line of a summary file whose rows have the values of
/// [`columns_for`]`(clips)`, laid out as [`summary_header`] says.
pub fn summary_header_for(clips: bool) -> String {
    let mut cols: Vec<String> = KEY_COLUMNS.iter().map(|s| (*s).to_string()).collect();
    cols.push("frames".into());
    let names: Vec<String> = columns_for(clips).into_iter().map(|(n, _)| n).collect();
    let base = base_columns().len();
    cols.extend(names[..base].iter().cloned());
    cols.push("d_keys_per_tile".into());
    cols.push("w_keys_per_tile".into());
    cols.extend(names[base..].iter().cloned());
    cols.join("\t")
}

/// A line of `summary.tsv`.
pub fn summary_line(row: &SummaryRow) -> String {
    let mut cols = vec![
        row.recording.clone(),
        row.granularity.clone(),
        row.tile.to_string(),
        row.frames.to_string(),
    ];
    let base = base_columns().len();
    cols.extend(row.values[..base].iter().map(u64::to_string));
    cols.push(histogram_string(&row.hist_damage));
    cols.push(histogram_string(&row.hist_whole));
    cols.extend(row.values[base..].iter().map(u64::to_string));
    cols.join("\t")
}

fn merge(into: &mut Vec<u64>, h: &[u64]) {
    if into.len() < h.len() {
        into.resize(h.len(), 0);
    }
    for (a, b) in into.iter_mut().zip(h) {
        *a += b;
    }
}

/// One summary row per (recording, granularity, T) of `rows`, in the
/// order of their first rows.
pub fn summarize(rows: &[FrameRow]) -> Vec<SummaryRow> {
    summarize_for(rows, false)
}

/// [`summarize`] for rows with the values of [`columns_for`]`(clips)`.
pub fn summarize_for(rows: &[FrameRow], clips: bool) -> Vec<SummaryRow> {
    let aggs: Vec<Agg> = columns_for(clips).into_iter().map(|(_, a)| a).collect();
    let mut order: Vec<(String, String, u32)> = Vec::new();
    let mut groups: BTreeMap<(String, String, u32), SummaryRow> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for row in rows {
        assert_eq!(row.values.len(), aggs.len(), "a row of another layout");
        let key = (row.recording.clone(), row.granularity.clone(), row.tile);
        if seen.insert(key.clone()) {
            order.push(key.clone());
        }
        let s = groups.entry(key).or_insert_with(|| SummaryRow {
            recording: row.recording.clone(),
            granularity: row.granularity.clone(),
            tile: row.tile,
            frames: 0,
            values: vec![0; aggs.len()],
            hist_damage: Vec::new(),
            hist_whole: Vec::new(),
        });
        s.frames += 1;
        for ((v, &x), a) in s.values.iter_mut().zip(&row.values).zip(&aggs) {
            *v = match a {
                Agg::Sum => *v + x,
                Agg::Max => (*v).max(x),
            };
        }
        merge(&mut s.hist_damage, &row.hist_damage);
        merge(&mut s.hist_whole, &row.hist_whole);
    }
    order
        .into_iter()
        .map(|k| groups.remove(&k).expect("grouped"))
        .collect()
}
