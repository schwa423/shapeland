// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017's experiment before the build, item 2 (step g0): the
//! counts that size the flat chains, CPU only, as the subcommand
//! `spinext-timing flat-counts --out DIR [--scenes LIST]`. No timing
//! verdicts: the two times it reports (R's sweep and `flatten`) are one
//! measurement each, the least of three runs.
//!
//! **The scenes and views.** `corpus`: every fill of every corpus scene
//! (`spinext_testkit::flat::corpus_scenes`), prepared as the corpus's
//! R19b adapter prepares it (`spinext_testkit::flat::prepare_second`):
//! flattened at `second_level` of its transform, placed under M its
//! transform and t = (0, 0); one view, `adapter`, the scenes' fills in
//! scene order and each scene's in its fill order. `tiger-*` and
//! `paris-*` at 1280 × 800 and 2048 × 2048: the fills and placements of
//! the `place:` bench units ([`super::with_views`], [`super::place_view`]'s
//! inputs) for the zoom views A and B (`zoom-A`, `zoom-B`) and the rotate
//! views (`rotate-A`, `rotate-B`), each kind's paths flattened at its
//! level ([`super::flatten_paths`]).
//!
//! **First R.** R by brute force ([`runs_brute`]) and by the sweep
//! ([`runs_sweep`]) on every flattened path of every scene, before any
//! count; a mismatch stops the run naming the scene and the path. Each
//! path's R goes to `r.tsv`.
//!
//! **Then per scene and view** (`counts.tsv`, rows `scene view item
//! value`): per fill placed, the actual pieces and items of its segments
//! after `place` and `transform_flat`, counted by `spinext-metal`'s model
//! (`batch_tables` of the one fill: its `pieces_bound`, the sum of
//! `piece_bound` that `walk_box` and the queue's walk compute, and its
//! item table `items`, `batch_items`; the renderer's private walks are
//! tested equal to these), R25's exact pieces (`count_pieces`), and P,
//! P', I ([`piece_bound`], [`tight_piece_bound`], [`item_bound`]); every
//! bound must hold for every fill, or the run stops naming the scene,
//! view and fill index. A fill `place` refuses or rejects (or whose
//! flattening failed, or that is clipped) is prepared as the `place:`
//! block prepares it and counted as a first-preparation fill with its
//! actual counts.
//!
//! **Chains** ([`plan_chains`]): `plan_flush`'s rule applied to the
//! view's queue in order, a chain closing before the fill that would
//! take its pieces past 2^21 or its key widths (`bits_for` of the fill
//! count, the most rows, the most columns) past `BATCH_PIECE_MAX_BITS`; a
//! fill over 2^21 by itself left out (chunked). By actual: every fill,
//! its actual pieces and `batch_tables`' box. By P and by P': the flat
//! fills (each with the bound and the corner box's rows and columns)
//! form their own chains, as design/017's flat chains do, and the others
//! (first-preparation fills, and flat fills whose bound passes 2^21,
//! which design/017 transforms on the CPU) are planned by their actual
//! counts; the chains are the sum. Also reported without the width rule.
//!
//! **Bench views also**: place-item candidates (the model's
//! `place_items_from_bounds` and `candidates`, at T16 on the whole
//! surface, the frame the builder builds for the view) from each flat
//! fill's corner box (`open` false) against from `batch_tables`' box with
//! `RasterBound::of_segments`' `open`; the corner box not containing
//! `walk_box`'s box, counted; the instances control-box culling keeps
//! that `transformed_box` culls (the control box being F3's box, from
//! `flatten`'s `bbox`, transformed by `clip::transformed_box` over its
//! four corners) and the reverse; refusals by kind (G3 is `range`); and
//! ‖L‖_F of each view with the level `level_for` gives it.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use spinext_core::layout::{BATCH_PIECE_MAX_BITS, MAX_KEY_CAPACITY, bits_for};
use spinext_core::{
    Error, Fill, FlatPath, Path, PathCommand, Point, PreparedFill, Preparer, Rect, SurfaceSize,
    TileSize, Transform, flatten, place, transform_flat, transform_point,
};
use spinext_metal::model::batch::{FillSegments, batch_tables};
use spinext_metal::model::packed::{RasterBound, candidates, place_items_from_bounds};
use spinext_metal::model::place::{Damage, frame_tables};
use spinext_metal::model::rasterize::{count_pieces, rule_word, segments_of};
use spinext_testkit::flat::{level_for, second_level};
use spinext_testkit::flat_reference::frobenius;
use spinext_testkit::goldens::Content;

use super::{BenchFills, Entry, VIEW_LABELS, ViewFills, flatten_paths, stage_frame, with_views};
use crate::demo::clip::{self, OVERSIZED_PX};
use crate::demo::frame::DemoScene;
use crate::demo::scenes;
use crate::demo::view::{self, Guard, View};
use crate::workloads::bench::{BENCH_SCENES_VAR, BenchKind, read_bench, unit_parts};
use crate::workloads::bench_blocks::bench_scene;
use crate::workloads::flat::Fallbacks;
use crate::workloads::flat_bounds::{
    Figures, figures, item_bound, piece_bound, runs_brute, runs_sweep, tight_piece_bound,
};

/// The scenes counted when `--scenes` is not given, in order.
pub const DEFAULT_SCENES: [&str; 5] = [
    "corpus",
    "tiger-1280x800",
    "tiger-2048x2048",
    "paris-1280x800",
    "paris-2048x2048",
];

/// The piece capacity `plan_flush` cuts chains at: 2^21
/// (`PIECE_CAPACITY` in `spinext-metal`, the sorter's maximum, equal to
/// `MAX_KEY_CAPACITY`).
pub const CHAIN_CAPACITY: u64 = MAX_KEY_CAPACITY as u64;

/// The subcommand's arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CountsArgs {
    /// The directory `counts.tsv` and `r.tsv` are written to (created).
    pub out: PathBuf,
    /// The scenes, in order.
    pub scenes: Vec<String>,
}

/// Parses `--out DIR [--scenes a,b,...]`.
pub fn parse_counts_args(args: &[String]) -> Result<CountsArgs, String> {
    let mut out = None;
    let mut list: Vec<String> = DEFAULT_SCENES.iter().map(|s| s.to_string()).collect();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(value()?)),
            "--scenes" => {
                list = value()?.split(',').map(str::to_string).collect();
                for s in &list {
                    if s != "corpus" && unit_parts(s).is_none() {
                        return Err(format!("no scene {s:?}"));
                    }
                }
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    Ok(CountsArgs {
        out: out.ok_or("--out DIR is required")?,
        scenes: list,
    })
}

/// One fill of a chain's queue, as `plan_flush` sees it: its pieces'
/// bound and its box's rows and columns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Queued {
    /// The piece bound the chain sums.
    pub pieces: u64,
    /// The box's pixel rows.
    pub rows: u32,
    /// The box's pixel columns.
    pub columns: u32,
}

/// What [`plan_chains`] cuts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChainPlan {
    /// Chains.
    pub chains: u64,
    /// Fills over the capacity by themselves, left out (chunked).
    pub chunked: u64,
}

impl std::ops::Add for ChainPlan {
    type Output = ChainPlan;
    fn add(self, o: ChainPlan) -> ChainPlan {
        ChainPlan {
            chains: self.chains + o.chains,
            chunked: self.chunked + o.chunked,
        }
    }
}

/// `plan_flush`'s rule (`spinext-metal`'s `renderer.rs`, `plan_flush`
/// and `ChainLayout::takes`) on `queue` in order: a fill over `capacity`
/// is left out; a chain takes the next fill while its pieces' sum stays
/// within `capacity` and, when `max_bits` is given, `bits_for` of its
/// fill count, its most rows and its most columns sum to at most
/// `max_bits`; else it closes and the fill starts the next. A chain
/// holds at least one fill.
pub fn plan_chains(queue: &[Queued], capacity: u64, max_bits: Option<u32>) -> ChainPlan {
    let mut plan = ChainPlan::default();
    // The open chain: fills, pieces, most rows, most columns.
    let mut open: Option<(u32, u64, u32, u32)> = None;
    for q in queue {
        if q.pieces > capacity {
            plan.chunked += 1;
            continue;
        }
        if let Some((n, p, r, c)) = open {
            let widths = bits_for(n + 1) + bits_for(r.max(q.rows)) + bits_for(c.max(q.columns));
            let fits = p + q.pieces <= capacity && max_bits.is_none_or(|m| widths <= m);
            if !fits {
                plan.chains += 1;
                open = None;
            }
        }
        let (n, p, r, c) = open.unwrap_or((0, 0, 0, 0));
        open = Some((n + 1, p + q.pieces, r.max(q.rows), c.max(q.columns)));
    }
    plan.chains += u64::from(open.is_some());
    plan
}

/// A fill's actual counts under the renderer's model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Actual {
    /// Segments.
    pub segments: u64,
    /// The piece bound the renderer reserves and cuts chains by:
    /// `batch_tables`' `pieces_bound`.
    pub pieces: u64,
    /// R25's pieces (`count_pieces`).
    pub exact_pieces: u64,
    /// Items (`batch_tables`' item table).
    pub items: u64,
    /// `batch_tables`' bound: (row0, column0, rows, columns).
    pub bound: (i32, i32, u32, u32),
}

/// The actual counts of a prepared fill, by the renderer's model.
pub fn actual_of(pf: &PreparedFill) -> Actual {
    let segments = segments_of(pf);
    let batch = batch_tables(&[FillSegments {
        segments: &segments,
        rule: rule_word(pf.rule),
        header: 0,
    }]);
    let f = batch.fills[0];
    Actual {
        segments: segments.len() as u64,
        pieces: batch.pieces_bound,
        exact_pieces: segments.iter().map(|s| u64::from(count_pieces(s))).sum(),
        items: batch.items.len() as u64,
        bound: (f.row0, f.column0, f.rows, f.columns),
    }
}

/// The corner box under `placed`: the vertices the vertex rule gives the
/// four corners of the stored points' box, as (X min, X max, Y min, Y
/// max), subpixels; `None` without stored points.
pub fn corner_box(f: &Figures, placed: &spinext_core::Placed) -> Option<[i32; 4]> {
    let [x0, x1, y0, y1] = f.stored_box?;
    let v = [[x0, y0], [x1, y0], [x0, y1], [x1, y1]].map(|q| transform_point(placed, q));
    Some([
        v.iter().map(|p| p[0]).min()?,
        v.iter().map(|p| p[0]).max()?,
        v.iter().map(|p| p[1]).min()?,
        v.iter().map(|p| p[1]).max()?,
    ])
}

/// A box of subpixels as (row0, column0, rows, columns), its rows and
/// columns by `div_euclid(32)` as `walk_box` converts endpoints; all 0
/// for none.
pub fn box_cells(b: Option<[i32; 4]>) -> (i32, i32, u32, u32) {
    match b {
        None => (0, 0, 0, 0),
        Some([x0, x1, y0, y1]) => {
            let (c0, c1) = (x0.div_euclid(32), x1.div_euclid(32));
            let (r0, r1) = (y0.div_euclid(32), y1.div_euclid(32));
            (r0, c0, (r1 - r0 + 1) as u32, (c1 - c0 + 1) as u32)
        }
    }
}

/// Whether box `outer` (row0, column0, rows, columns) contains `inner`;
/// an empty `inner` is contained by anything.
fn contains(outer: (i32, i32, u32, u32), inner: (i32, i32, u32, u32)) -> bool {
    if inner.2 == 0 || inner.3 == 0 {
        return true;
    }
    let end = |a: i32, n: u32| i64::from(a) + i64::from(n);
    outer.0 <= inner.0
        && outer.1 <= inner.1
        && end(outer.0, outer.2) >= end(inner.0, inner.2)
        && end(outer.1, outer.3) >= end(inner.1, inner.3)
}

/// A flattened path's figures and R.
#[derive(Clone, Copy, Debug)]
struct PathInfo {
    figures: Figures,
    r: u64,
}

/// A view's fills as the counts take them: per fill, its flattened path
/// (index into the scene's paths) and placement, or its first
/// preparation.
enum CountFill<'a> {
    /// Placed from the flattened path `flat` under (M, t); `fallback`
    /// prepares it by the first preparation if `place` fails.
    Flat {
        flat: usize,
        m: Transform,
        t: [f64; 2],
        fallback: &'a dyn Fn() -> Result<PreparedFill, String>,
    },
    /// Prepared by the first preparation (clipped, or its path failed to
    /// flatten).
    First(PreparedFill),
}

/// One view's results.
#[derive(Clone, Debug, Default)]
struct ViewCounts {
    fills: u64,
    flat_fills: u64,
    first_fills: u64,
    stored_segments: u64,
    actual: Actual,
    sum_p: u128,
    sum_p2: u128,
    sum_i: u128,
    /// Largest bound / actual, and the fill index, per bound.
    ratio_p: (f64, usize),
    ratio_p2: (f64, usize),
    ratio_i: (f64, usize),
    fallbacks: Fallbacks,
    chains_actual: ChainPlan,
    chains_p: ChainPlan,
    chains_p2: ChainPlan,
    chains_actual_pieces_only: ChainPlan,
    chains_p_pieces_only: ChainPlan,
    chains_p2_pieces_only: ChainPlan,
    /// Flat fills whose P or P' passes 2^21 (planned by actual).
    over_capacity_p: u64,
    over_capacity_p2: u64,
    corner_misses_walk_box: u64,
    /// Per fill, today's bound and the corner bound, for candidates.
    bounds_today: Vec<RasterBound>,
    bounds_corner: Vec<RasterBound>,
}

/// Counts one view's fills, checking every bound.
fn count_view(
    scene: &str,
    view: &str,
    fills: &[CountFill<'_>],
    flats: &[Result<FlatPath, Error>],
    info: &[Option<PathInfo>],
) -> Result<ViewCounts, String> {
    let mut v = ViewCounts::default();
    let mut q_actual = Vec::new();
    let mut q_p = Vec::new();
    let mut q_p2 = Vec::new();
    let mut q_first_p = Vec::new();
    let mut q_first_p2 = Vec::new();
    for (k, cf) in fills.iter().enumerate() {
        v.fills += 1;
        let (pf, flat) = match cf {
            CountFill::First(pf) => (pf.clone(), None),
            CountFill::Flat {
                flat,
                m,
                t,
                fallback,
            } => {
                let fp = flats[*flat].as_ref().expect("a flat fill's path flattened");
                match place(fp, *m, *t) {
                    Ok(placed) => (transform_flat(fp, &placed), Some((*flat, placed))),
                    Err(e) => {
                        v.fallbacks.count(&e);
                        (fallback()?, None)
                    }
                }
            }
        };
        let a = actual_of(&pf);
        v.actual.segments += a.segments;
        v.actual.pieces += a.pieces;
        v.actual.exact_pieces += a.exact_pieces;
        v.actual.items += a.items;
        let qa = Queued {
            pieces: a.pieces,
            rows: a.bound.2,
            columns: a.bound.3,
        };
        q_actual.push(qa);
        let today = {
            let segs = segments_of(&pf);
            RasterBound::of_segments(&segs)
        };
        v.bounds_today.push(today);
        let Some((path, placed)) = flat else {
            v.first_fills += 1;
            q_first_p.push(qa);
            q_first_p2.push(qa);
            v.bounds_corner.push(today);
            continue;
        };
        v.flat_fills += 1;
        let pi = info[path].expect("a flattened path's figures");
        let f = pi.figures;
        v.stored_segments += f.n;
        if f.n != a.segments {
            return Err(format!(
                "{scene} {view} fill {k}: {} stored segments but {} written",
                f.n, a.segments
            ));
        }
        let p = piece_bound(&f, placed.a);
        let p2 = tight_piece_bound(&f, placed.a, pi.r);
        let i = item_bound(&f, placed.a);
        if p < u128::from(a.pieces) || p2 < u128::from(a.pieces) || i < u128::from(a.items) {
            return Err(format!(
                "bound violated: {scene} {view} fill {k}: pieces {} items {}, P {p}, P' {p2}, I \
                 {i} (n {}, L_x {}, L_y {}, R {}, A {:?})",
                a.pieces, a.items, f.n, f.lx, f.ly, pi.r, placed.a
            ));
        }
        v.sum_p += p;
        v.sum_p2 += p2;
        v.sum_i += i;
        let ratio = |b: u128, act: u64, best: &mut (f64, usize)| {
            if act > 0 {
                let r = b as f64 / act as f64;
                if r > best.0 {
                    *best = (r, k);
                }
            }
        };
        ratio(p, a.pieces, &mut v.ratio_p);
        ratio(p2, a.pieces, &mut v.ratio_p2);
        ratio(i, a.items, &mut v.ratio_i);
        let corner = box_cells(corner_box(&f, &placed));
        if !contains(corner, a.bound) {
            v.corner_misses_walk_box += 1;
        }
        v.bounds_corner.push(RasterBound {
            row0: corner.0,
            column0: corner.1,
            rows: corner.2,
            columns: corner.3,
            open: false,
        });
        for (b, q, first, over) in [
            (p, &mut q_p, &mut q_first_p, &mut v.over_capacity_p),
            (p2, &mut q_p2, &mut q_first_p2, &mut v.over_capacity_p2),
        ] {
            if b > u128::from(CHAIN_CAPACITY) {
                *over += 1;
                first.push(qa);
            } else {
                q.push(Queued {
                    pieces: b as u64,
                    rows: corner.2,
                    columns: corner.3,
                });
            }
        }
    }
    let plan =
        |q: &[Queued], w: bool| plan_chains(q, CHAIN_CAPACITY, w.then_some(BATCH_PIECE_MAX_BITS));
    v.chains_actual = plan(&q_actual, true);
    v.chains_p = plan(&q_p, true) + plan(&q_first_p, true);
    v.chains_p2 = plan(&q_p2, true) + plan(&q_first_p2, true);
    v.chains_actual_pieces_only = plan(&q_actual, false);
    v.chains_p_pieces_only = plan(&q_p, false) + plan(&q_first_p, false);
    v.chains_p2_pieces_only = plan(&q_p2, false) + plan(&q_first_p2, false);
    Ok(v)
}

/// The control box under L of a fill whose F3 box is `bbox`: its four
/// corners transformed by `clip::transformed_box` (R18's expression,
/// `clip.rs`'s `transform`, in that order).
fn control_box(bbox: [f64; 4], l: [[f64; 2]; 2]) -> Option<[f64; 4]> {
    let [x0, x1, y0, y1] = bbox;
    let p = Path {
        commands: vec![
            PathCommand::MoveTo(Point::new(x0, y0)),
            PathCommand::LineTo(Point::new(x1, y0)),
            PathCommand::LineTo(Point::new(x1, y1)),
            PathCommand::LineTo(Point::new(x0, y1)),
        ],
    };
    clip::transformed_box(&p, l)
}

/// Culling under one view: instances `transformed_box` culls that the
/// control box keeps, and the reverse; instances whose fill has no F3 box
/// (its flattening failed; culled as today).
#[derive(Clone, Copy, Debug, Default)]
struct Culling {
    instances: u64,
    kept_today: u64,
    kept_control: u64,
    control_keeps_today_culls: u64,
    control_culls_today_keeps: u64,
    no_f3_box: u64,
}

/// The builder's culling of `scene`'s instances under `view` (as
/// `view_fills` tests a box against G), by `transformed_box` and by the
/// control box from F3's box (`f3`, per fill).
fn culling(
    scene: &DemoScene,
    view: &View,
    size: SurfaceSize,
    f3: &HashMap<spinext_testkit::scene::FillId, Option<[f64; 4]>>,
) -> Result<Culling, String> {
    let m = view.matrix();
    let guard = Guard::around(view, (size.width, size.height));
    let g = guard
        .rect(view)
        .ok_or("the guard rectangle does not apply")?;
    let mut c = Culling::default();
    for inst in &scene.desc.frame.instances {
        let a = scene.anchors[&inst.fill];
        let f = &scene.desc.fills[&inst.fill];
        let p = view::place(view, [a[0] + f64::from(inst.dx), a[1] + f64::from(inst.dy)])
            .ok_or_else(|| format!("no placement for {}", inst.fill))?;
        let Some(b) = clip::transformed_box(&f.path, m) else {
            continue;
        };
        c.instances += 1;
        let at = [
            p.offset[0] as f64 + p.phase[0],
            p.offset[1] as f64 + p.phase[1],
        ];
        let misses = |b: [f64; 4]| {
            at[0] + b[2] < g[0] as f64
                || at[0] + b[0] > g[2] as f64
                || at[1] + b[3] < g[1] as f64
                || at[1] + b[1] > g[3] as f64
        };
        let today = !misses(b);
        let control = match f3.get(&inst.fill).copied().flatten() {
            Some(bbox) => {
                let cb = control_box(bbox, m).ok_or("an empty control box")?;
                !misses(cb)
            }
            None => {
                c.no_f3_box += 1;
                today
            }
        };
        c.kept_today += u64::from(today);
        c.kept_control += u64::from(control);
        c.control_keeps_today_culls += u64::from(control && !today);
        c.control_culls_today_keeps += u64::from(!control && today);
    }
    Ok(c)
}

/// The least of three runs of `f`, seconds.
fn least_of_three(mut f: impl FnMut()) -> f64 {
    (0..3)
        .map(|_| {
            let t = Instant::now();
            f();
            t.elapsed().as_secs_f64()
        })
        .fold(f64::INFINITY, f64::min)
}

/// One scene's loaded state.
enum Loaded {
    Corpus {
        /// Per corpus scene, its fills.
        scenes: Vec<Vec<Arc<Fill>>>,
        /// Every fill in order, flattened at its level.
        flats: Vec<Result<FlatPath, Error>>,
        /// The fills' levels, in the same order.
        levels: Vec<f64>,
    },
    Bench {
        zoom: Box<BenchFills>,
        rotate: Box<BenchFills>,
        zoom_flats: Vec<Result<FlatPath, Error>>,
        rotate_flats: Vec<Result<FlatPath, Error>>,
    },
}

/// Loads the corpus's fills, flattened.
fn load_corpus() -> Result<Loaded, String> {
    let scenes = spinext_testkit::flat::corpus_scenes().ok_or("the corpus is absent")??;
    let mut per = Vec::new();
    for s in &scenes {
        if let Content::Scene(desc) = &s.content {
            per.push(desc.fills.values().cloned().collect::<Vec<_>>());
        }
    }
    let all: Vec<&Arc<Fill>> = per.iter().flatten().collect();
    let levels: Vec<f64> = all.iter().map(|f| second_level(f.transform)).collect();
    let flats = all
        .iter()
        .zip(&levels)
        .map(|(f, &l)| flatten(&f.path, f.rule, l))
        .collect();
    Ok(Loaded::Corpus {
        scenes: per,
        flats,
        levels,
    })
}

/// Loads a bench unit's scene and its zoom and rotate fills, flattened.
fn load_bench(unit: &str) -> Result<Loaded, String> {
    let (name, dims) = unit_parts(unit).ok_or_else(|| format!("no bench unit {unit:?}"))?;
    let bench = scenes::find(name).ok_or_else(|| format!("no bench scene {name:?}"))?;
    let var = std::env::var_os(BENCH_SCENES_VAR);
    let (bytes, source) = read_bench(bench, var.as_deref())?;
    let text = String::from_utf8(bytes).map_err(|e| format!("scene {name}: {e}"))?;
    let (scene, home) = bench_scene(bench, &text, dims)?;
    drop(text);
    let zoom = with_views(scene.clone(), home, dims, BenchKind::Zoom, source)
        .map_err(|e| format!("{unit} zoom: {e}"))?;
    let rotate = with_views(scene, home, dims, BenchKind::Rotate, source)
        .map_err(|e| format!("{unit} rotate: {e}"))?;
    let zoom_flats = flatten_paths(&zoom.paths, zoom.level);
    let rotate_flats = flatten_paths(&rotate.paths, rotate.level);
    Ok(Loaded::Bench {
        zoom: Box::new(zoom),
        rotate: Box::new(rotate),
        zoom_flats,
        rotate_flats,
    })
}

/// R of every flattened path of `flats`, by the brute force and by the
/// sweep, which must agree; reusing `memo` (keyed by the fill's pointer
/// and level) for a path met before. Appends each path's row to `r_tsv`.
#[expect(clippy::too_many_arguments, reason = "one internal call site per kind")]
fn runs_of(
    scene: &str,
    kind: &str,
    paths: &[&Arc<Fill>],
    levels: &[f64],
    flats: &[Result<FlatPath, Error>],
    memo: &mut HashMap<(usize, u64), u64>,
    r_tsv: &mut String,
    brute_seconds: &mut f64,
) -> Result<Vec<Option<PathInfo>>, String> {
    let mut out = Vec::with_capacity(flats.len());
    for (k, fp) in flats.iter().enumerate() {
        let Ok(fp) = fp else {
            out.push(None);
            continue;
        };
        let key = (Arc::as_ptr(paths[k]) as usize, levels[k].to_bits());
        let f = figures(&fp.points, &fp.subpath_ends);
        let r = match memo.get(&key) {
            Some(&r) => r,
            None => {
                let t = Instant::now();
                let brute = runs_brute(&fp.points, &fp.subpath_ends);
                *brute_seconds += t.elapsed().as_secs_f64();
                let sweep = runs_sweep(&fp.points, &fp.subpath_ends);
                if brute != sweep {
                    return Err(format!(
                        "R mismatch: {scene} {kind} path {k}: brute force {brute}, sweep {sweep} \
                         ({} stored segments)",
                        f.n
                    ));
                }
                memo.insert(key, sweep);
                sweep
            }
        };
        let subpaths = stored_subpaths(fp);
        let _ = writeln!(r_tsv, "{scene}\t{kind}\t{k}\t{}\t{subpaths}\t{r}\t{r}", f.n);
        out.push(Some(PathInfo { figures: f, r }));
    }
    Ok(out)
}

/// Subpaths of at least two stored points.
fn stored_subpaths(fp: &FlatPath) -> usize {
    crate::workloads::flat_bounds::subpaths(&fp.points, &fp.subpath_ends).count()
}

/// The fills of a bench view as [`CountFill`]s; the fallbacks are
/// prepared by `preparer` as `place_view` prepares them.
fn bench_fills<'a>(
    vf: &'a ViewFills,
    flats: &[Result<FlatPath, Error>],
    fallbacks: &'a [Box<dyn Fn() -> Result<PreparedFill, String> + 'a>],
) -> Result<Vec<CountFill<'a>>, String> {
    let mut out = Vec::with_capacity(vf.entries.len());
    for (k, e) in vf.entries.iter().enumerate() {
        out.push(match e {
            Entry::Whole { phase, flat, .. } if flats[*flat].is_ok() => CountFill::Flat {
                flat: *flat,
                m: vf.m,
                t: *phase,
                fallback: &*fallbacks[k],
            },
            _ => CountFill::First(fallbacks[k]()?),
        });
    }
    Ok(out)
}

/// The first preparation of each entry of `vf`, as `place_view` falls
/// back (`Preparer::prepare` of the shifted fill) or clips.
fn entry_fallbacks(vf: &ViewFills) -> Vec<Box<dyn Fn() -> Result<PreparedFill, String> + '_>> {
    vf.entries
        .iter()
        .map(|e| -> Box<dyn Fn() -> Result<PreparedFill, String>> {
            match e {
                Entry::Whole { shifted, .. } => Box::new(move || {
                    Preparer::new()
                        .prepare(shifted)
                        .map_err(|e| format!("prepare: {e:?}"))
                }),
                Entry::Clipped {
                    fill,
                    shift,
                    region,
                } => Box::new(move || {
                    clip::clip_fill(&fill.path, fill.rule, vf.l, *shift, region)
                        .map(|c| c.fill)
                        .map_err(|e| format!("clipping: {e}"))
                }),
            }
        })
        .collect()
}

/// Appends a view's rows to `tsv` and its line to `lines`.
fn report_view(
    scene: &str,
    view: &str,
    v: &ViewCounts,
    extra: &[(String, String)],
    tsv: &mut String,
    lines: &mut Vec<String>,
) {
    let mut row = |k: &str, val: String| {
        let _ = writeln!(tsv, "{scene}\t{view}\t{k}\t{val}");
    };
    let plan = |p: ChainPlan| format!("{} (chunked {})", p.chains, p.chunked);
    let ratio = |r: (f64, usize)| format!("{:.3} (fill {})", r.0, r.1);
    row("fills", v.fills.to_string());
    row("flat_fills", v.flat_fills.to_string());
    row("first_preparation_fills", v.first_fills.to_string());
    row("refused", v.fallbacks.refused_item());
    row("errors", v.fallbacks.errors_item());
    row("stored_segments_n", v.stored_segments.to_string());
    row("segments", v.actual.segments.to_string());
    row("actual_pieces", v.actual.pieces.to_string());
    row("actual_pieces_r25", v.actual.exact_pieces.to_string());
    row("actual_items", v.actual.items.to_string());
    row("sum_p", v.sum_p.to_string());
    row("sum_p_tight", v.sum_p2.to_string());
    row("sum_i", v.sum_i.to_string());
    row("max_ratio_p", ratio(v.ratio_p));
    row("max_ratio_p_tight", ratio(v.ratio_p2));
    row("max_ratio_i", ratio(v.ratio_i));
    row("bounds_violated", "0".into());
    row("chains_actual", plan(v.chains_actual));
    row("chains_p", plan(v.chains_p));
    row("chains_p_tight", plan(v.chains_p2));
    row(
        "chains_actual_pieces_only",
        plan(v.chains_actual_pieces_only),
    );
    row("chains_p_pieces_only", plan(v.chains_p_pieces_only));
    row("chains_p_tight_pieces_only", plan(v.chains_p2_pieces_only));
    row("flat_fills_p_over_capacity", v.over_capacity_p.to_string());
    row(
        "flat_fills_p_tight_over_capacity",
        v.over_capacity_p2.to_string(),
    );
    row(
        "corner_box_misses_walk_box",
        v.corner_misses_walk_box.to_string(),
    );
    for (k, val) in extra {
        row(k, val.clone());
    }
    lines.push(format!(
        "{scene} {view}: n {} | pieces {} (R25 {}) P {} P' {} | items {} I {} | chains actual {} \
         P {} P' {} | ratios P {:.2} P' {:.2} I {:.2} | refused {}",
        v.stored_segments,
        v.actual.pieces,
        v.actual.exact_pieces,
        v.sum_p,
        v.sum_p2,
        v.actual.items,
        v.sum_i,
        v.chains_actual.chains,
        v.chains_p.chains,
        v.chains_p2.chains,
        v.ratio_p.0,
        v.ratio_p2.0,
        v.ratio_i.0,
        v.fallbacks.refused_item(),
    ));
    for (k, val) in extra {
        lines.push(format!("  {k}: {val}"));
    }
}

/// The place-item candidates of view `i` of `b` from each fill's bound
/// in `bounds` (the batch's order), at T16 on the whole surface.
fn candidates_of(b: &BenchFills, i: usize, bounds: &[RasterBound]) -> Result<u64, String> {
    let (frame, n) = stage_frame(&b.scene, &b.views[i], b.size)?;
    if n != bounds.len() {
        return Err(format!(
            "the builder's batch has {n} fills, the counts {}",
            bounds.len()
        ));
    }
    let tables = frame_tables(&frame, |id| id.0 - 1);
    let damage = Damage::of(&[Rect::of_surface(b.size)], TileSize::T16, b.size);
    let items = place_items_from_bounds(&tables, bounds, &damage, TileSize::T16, b.size);
    Ok(candidates(&items))
}

/// F3's box of every fill of `scene` (from `flatten`'s `bbox` at
/// `level`; `None` where flattening fails).
fn f3_boxes(
    scene: &DemoScene,
    level: f64,
) -> HashMap<spinext_testkit::scene::FillId, Option<[f64; 4]>> {
    scene
        .desc
        .fills
        .iter()
        .map(|(&id, f)| (id, flatten(&f.path, f.rule, level).ok().map(|fp| fp.bbox)))
        .collect()
}

/// The subcommand: loads every scene, checks R by brute force against
/// the sweep on every path, then counts per scene and view; writes
/// `counts.tsv` and `r.tsv` under `args.out` and returns the lines to
/// print.
pub fn run_counts(args: &CountsArgs) -> Result<Vec<String>, String> {
    let mut lines = Vec::new();
    let mut loaded = Vec::new();
    for s in &args.scenes {
        let t = Instant::now();
        let l = if s == "corpus" {
            load_corpus()?
        } else {
            load_bench(s)?
        };
        eprintln!(
            "flat-counts: loaded {s} in {:.1} s",
            t.elapsed().as_secs_f64()
        );
        loaded.push((s.clone(), l));
    }
    // R first, on every path; a mismatch stops the run here.
    let mut r_tsv =
        String::from("scene\tkind\tpath\tstored_segments\tsubpaths\tr_sweep\tr_brute\n");
    let mut infos: Vec<Vec<Vec<Option<PathInfo>>>> = Vec::new();
    for (s, l) in &loaded {
        let mut memo = HashMap::new();
        let mut brute = 0.0;
        let t = Instant::now();
        let per = match l {
            Loaded::Corpus {
                scenes,
                flats,
                levels,
            } => {
                let all: Vec<&Arc<Fill>> = scenes.iter().flatten().collect();
                vec![runs_of(
                    s, "adapter", &all, levels, flats, &mut memo, &mut r_tsv, &mut brute,
                )?]
            }
            Loaded::Bench {
                zoom,
                rotate,
                zoom_flats,
                rotate_flats,
            } => {
                let mut v = Vec::new();
                for (kind, b, flats) in
                    [("zoom", zoom, zoom_flats), ("rotate", rotate, rotate_flats)]
                {
                    let paths: Vec<&Arc<Fill>> = b.paths.iter().collect();
                    let levels = vec![b.level; paths.len()];
                    v.push(runs_of(
                        s, kind, &paths, &levels, flats, &mut memo, &mut r_tsv, &mut brute,
                    )?);
                }
                v
            }
        };
        eprintln!(
            "flat-counts: {s}: R by brute force equals the sweep on {} distinct paths (brute force \
             {brute:.1} s, all {:.1} s)",
            memo.len(),
            t.elapsed().as_secs_f64()
        );
        lines.push(format!(
            "{s}: R by brute force equals R by the sweep on all {} distinct paths (brute force \
             {brute:.1} s)",
            memo.len()
        ));
        infos.push(per);
    }
    let mut tsv = String::from("scene\tview\titem\tvalue\n");
    for ((s, l), info) in loaded.iter().zip(&infos) {
        match l {
            Loaded::Corpus { scenes, flats, .. } => {
                // R's cost against flatten on the corpus's paths.
                let ok: Vec<&FlatPath> = flats.iter().filter_map(|f| f.as_ref().ok()).collect();
                let all: Vec<&Arc<Fill>> = scenes.iter().flatten().collect();
                let levels: Vec<f64> = all.iter().map(|f| second_level(f.transform)).collect();
                let flatten_s = least_of_three(|| {
                    for (f, &l) in all.iter().zip(&levels) {
                        std::hint::black_box(flatten(&f.path, f.rule, l).ok());
                    }
                });
                let sweep_s = least_of_three(|| {
                    for fp in &ok {
                        std::hint::black_box(runs_sweep(&fp.points, &fp.subpath_ends));
                    }
                });
                let n: u64 = info[0].iter().flatten().map(|p| p.figures.n).sum();
                // Each corpus scene is its own queue; its chains summed.
                let mut total = ViewCounts::default();
                let mut k0 = 0;
                for fills in scenes {
                    let fallbacks: Vec<Box<dyn Fn() -> Result<PreparedFill, String>>> = fills
                        .iter()
                        .map(|f| -> Box<dyn Fn() -> Result<PreparedFill, String>> {
                            let f = f.clone();
                            Box::new(move || {
                                spinext_core::prepare(&f).map_err(|e| format!("{e:?}"))
                            })
                        })
                        .collect();
                    let mut cfs = Vec::new();
                    for (j, f) in fills.iter().enumerate() {
                        cfs.push(if flats[k0 + j].is_ok() {
                            CountFill::Flat {
                                flat: k0 + j,
                                m: f.transform,
                                t: [0.0, 0.0],
                                fallback: &*fallbacks[j],
                            }
                        } else {
                            CountFill::First(fallbacks[j]()?)
                        });
                    }
                    let v = count_view(s, "adapter", &cfs, flats, &info[0])?;
                    k0 += fills.len();
                    merge(&mut total, &v);
                }
                let extra = vec![
                    ("scenes".to_string(), scenes.len().to_string()),
                    ("paths_flattened".to_string(), ok.len().to_string()),
                    (
                        "flatten_errors".to_string(),
                        (flats.len() - ok.len()).to_string(),
                    ),
                    ("r_sweep_seconds".to_string(), format!("{sweep_s:.6}")),
                    (
                        "r_sweep_ns_per_stored_segment".to_string(),
                        format!("{:.2}", sweep_s * 1e9 / n.max(1) as f64),
                    ),
                    ("flatten_seconds".to_string(), format!("{flatten_s:.6}")),
                    (
                        "r_sweep_over_flatten".to_string(),
                        format!("{:.4}", sweep_s / flatten_s),
                    ),
                ];
                report_view(s, "adapter", &total, &extra, &mut tsv, &mut lines);
            }
            Loaded::Bench {
                zoom,
                rotate,
                zoom_flats,
                rotate_flats,
            } => {
                let ok: Vec<&FlatPath> =
                    zoom_flats.iter().filter_map(|f| f.as_ref().ok()).collect();
                let flatten_s = least_of_three(|| {
                    std::hint::black_box(flatten_paths(&zoom.paths, zoom.level));
                });
                let sweep_s = least_of_three(|| {
                    for fp in &ok {
                        std::hint::black_box(runs_sweep(&fp.points, &fp.subpath_ends));
                    }
                });
                let n: u64 = info[0].iter().flatten().map(|p| p.figures.n).sum();
                let mut scene_extra = vec![
                    ("level_zoom".to_string(), zoom.level.to_string()),
                    ("level_rotate".to_string(), rotate.level.to_string()),
                    ("paths_flattened_zoom".to_string(), ok.len().to_string()),
                    ("r_sweep_seconds".to_string(), format!("{sweep_s:.6}")),
                    (
                        "r_sweep_ns_per_stored_segment".to_string(),
                        format!("{:.2}", sweep_s * 1e9 / n.max(1) as f64),
                    ),
                    ("flatten_seconds".to_string(), format!("{flatten_s:.6}")),
                    (
                        "r_sweep_over_flatten".to_string(),
                        format!("{:.4}", sweep_s / flatten_s),
                    ),
                ];
                for (kind, b, flats, inf) in [
                    ("zoom", zoom, zoom_flats, &info[0]),
                    ("rotate", rotate, rotate_flats, &info[1]),
                ] {
                    let f3 = f3_boxes(&b.scene, b.level);
                    for (i, label) in VIEW_LABELS.iter().enumerate() {
                        let view = format!("{kind}-{label}");
                        let vf = &b.per_view[i];
                        let fallbacks = entry_fallbacks(vf);
                        let cfs = bench_fills(vf, flats, &fallbacks)?;
                        let v = count_view(s, &view, &cfs, flats, inf)?;
                        let today = candidates_of(b, i, &v.bounds_today)?;
                        let corner = candidates_of(b, i, &v.bounds_corner)?;
                        let c = culling(&b.scene, &b.views[i], b.size, &f3)?;
                        let l = b.views[i].matrix();
                        let norm = frobenius([l[0][0], l[0][1], l[1][0], l[1][1]]);
                        let mut extra = std::mem::take(&mut scene_extra);
                        extra.extend([
                            ("norm_l_frobenius".to_string(), format!("{norm:.6}")),
                            ("level_of_norm".to_string(), level_for(norm).to_string()),
                            ("level_used".to_string(), b.level.to_string()),
                            ("clipped_fills".to_string(), vf.clipped.to_string()),
                            ("candidates_walk_box".to_string(), today.to_string()),
                            ("candidates_corner_box".to_string(), corner.to_string()),
                            ("culling_instances".to_string(), c.instances.to_string()),
                            (
                                "culling_kept_transformed_box".to_string(),
                                c.kept_today.to_string(),
                            ),
                            (
                                "culling_kept_control_box".to_string(),
                                c.kept_control.to_string(),
                            ),
                            (
                                "control_keeps_transformed_culls".to_string(),
                                c.control_keeps_today_culls.to_string(),
                            ),
                            (
                                "control_culls_transformed_keeps".to_string(),
                                c.control_culls_today_keeps.to_string(),
                            ),
                            ("culling_no_f3_box".to_string(), c.no_f3_box.to_string()),
                            ("oversized_px".to_string(), OVERSIZED_PX.to_string()),
                        ]);
                        report_view(s, &view, &v, &extra, &mut tsv, &mut lines);
                    }
                }
            }
        }
    }
    std::fs::create_dir_all(&args.out).map_err(|e| format!("{}: {e}", args.out.display()))?;
    for (name, text) in [("counts.tsv", &tsv), ("r.tsv", &r_tsv)] {
        let p = args.out.join(name);
        std::fs::write(&p, text).map_err(|e| format!("{}: {e}", p.display()))?;
        lines.push(format!("wrote {}", p.display()));
    }
    Ok(lines)
}

/// Adds `v`'s counts into `total` (the corpus's scenes summed): sums
/// summed, ratios the largest (the fill index then within its scene).
fn merge(total: &mut ViewCounts, v: &ViewCounts) {
    total.fills += v.fills;
    total.flat_fills += v.flat_fills;
    total.first_fills += v.first_fills;
    total.stored_segments += v.stored_segments;
    total.actual.segments += v.actual.segments;
    total.actual.pieces += v.actual.pieces;
    total.actual.exact_pieces += v.actual.exact_pieces;
    total.actual.items += v.actual.items;
    total.sum_p += v.sum_p;
    total.sum_p2 += v.sum_p2;
    total.sum_i += v.sum_i;
    for (t, x) in [
        (&mut total.ratio_p, v.ratio_p),
        (&mut total.ratio_p2, v.ratio_p2),
        (&mut total.ratio_i, v.ratio_i),
    ] {
        if x.0 > t.0 {
            *t = x;
        }
    }
    for (i, n) in v.fallbacks.refused.iter().enumerate() {
        total.fallbacks.refused[i] += n;
    }
    for (k, n) in &v.fallbacks.errors {
        *total.fallbacks.errors.entry(k.clone()).or_default() += n;
    }
    total.chains_actual = total.chains_actual + v.chains_actual;
    total.chains_p = total.chains_p + v.chains_p;
    total.chains_p2 = total.chains_p2 + v.chains_p2;
    total.chains_actual_pieces_only = total.chains_actual_pieces_only + v.chains_actual_pieces_only;
    total.chains_p_pieces_only = total.chains_p_pieces_only + v.chains_p_pieces_only;
    total.chains_p2_pieces_only = total.chains_p2_pieces_only + v.chains_p2_pieces_only;
    total.over_capacity_p += v.over_capacity_p;
    total.over_capacity_p2 += v.over_capacity_p2;
    total.corner_misses_walk_box += v.corner_misses_walk_box;
}

#[cfg(test)]
mod tests {
    //! Mutations, run and restored (D-19): listed on each test.

    use spinext_core::{FillRule, Segment};

    use super::*;

    fn q(pieces: u64, rows: u32, columns: u32) -> Queued {
        Queued {
            pieces,
            rows,
            columns,
        }
    }

    /// `plan_chains` cuts at the capacity (a sum equal to it fits), leaves
    /// out a fill over it without closing the open chain, and cuts on
    /// the key widths only when asked.
    /// Mutation run: `p + q.pieces < capacity` in place of `<=`: the
    /// chain of exactly the capacity was cut in two and the test failed;
    /// restored.
    #[test]
    fn plan_chains_follows_plan_flushs_rule() {
        let c = 100;
        let p = |qs: &[Queued], w: Option<u32>| plan_chains(qs, c, w);
        assert_eq!(p(&[], None), ChainPlan::default());
        assert_eq!(p(&[q(60, 1, 1), q(40, 1, 1)], None).chains, 1);
        assert_eq!(p(&[q(60, 1, 1), q(41, 1, 1)], None).chains, 2);
        let over = p(&[q(30, 1, 1), q(101, 1, 1), q(30, 1, 1)], None);
        assert_eq!(
            over,
            ChainPlan {
                chains: 1,
                chunked: 1
            }
        );
        // Widths: 2 fills (1 bit) + 2^10 rows (10 bits) + 2^10 columns
        // (10 bits) = 21 > 20.
        let wide = [q(1, 1 << 10, 1 << 10), q(1, 1, 1)];
        assert_eq!(p(&wide, None).chains, 1);
        assert_eq!(p(&wide, Some(20)).chains, 2);
        assert_eq!(p(&wide, Some(21)).chains, 1);
    }

    /// The model's counts of a square: 4 segments, the horizontal two
    /// with no pieces or items; the corner box of the identity placement
    /// equals its `batch_tables` box; a box contains itself and not a
    /// box one row lower.
    /// Mutation run: `box_cells` taking `div_euclid(16)`: the corner box
    /// had twice the rows and the test failed; restored.
    #[test]
    fn actual_counts_and_the_corner_box() {
        let s = |x0, y0, x1, y1| Segment::new(x0, y0, x1, y1);
        let pf = PreparedFill {
            segments: vec![
                s(10, 10, 100, 10),
                s(100, 10, 100, 70),
                s(100, 70, 10, 70),
                s(10, 70, 10, 10),
            ],
            rule: FillRule::NonZero,
        };
        let a = actual_of(&pf);
        assert_eq!(a.segments, 4);
        // A vertical segment from y 10 to 70 crosses 32 and 64: 3 pieces,
        // 3 cells, 1 item each.
        assert_eq!((a.pieces, a.exact_pieces, a.items), (6, 6, 2));
        assert_eq!(a.bound, (0, 0, 3, 4));
        let f = figures(&[[10, 10], [100, 10], [100, 70], [10, 70]], &[4]);
        let placed = spinext_core::Placed {
            a: [1 << 39, 0, 0, 1 << 39],
            c: [0, 0],
        };
        assert_eq!(corner_box(&f, &placed), Some([10, 100, 10, 70]));
        let cb = box_cells(corner_box(&f, &placed));
        assert_eq!(cb, a.bound);
        assert!(contains(cb, a.bound));
        assert!(!contains(cb, (1, 0, 3, 4)));
        assert!(contains(cb, (5, 5, 0, 0)));
        assert_eq!(box_cells(None), (0, 0, 0, 0));
        // P, P', I hold.
        let r = runs_sweep(&[[10, 10], [100, 10], [100, 70], [10, 70]], &[4]);
        assert!(piece_bound(&f, placed.a) >= 6 && tight_piece_bound(&f, placed.a, r) >= 6);
        assert!(item_bound(&f, placed.a) >= 2);
    }

    /// The control box of an F3 box under a rotation by 90° is the box
    /// of its transformed corners, and contains `transformed_box`'s box
    /// of a path within it.
    /// Mutation run: `control_box` with its third corner (x1, y0) in
    /// place of (x1, y1): the skewed box lost its corner (2, 1) and the
    /// test failed; restored.
    #[test]
    fn the_control_box_contains_the_transformed_box() {
        let l = [[0.0, -2.0], [2.0, 0.0]];
        let cb = control_box([1.0, 3.0, -1.0, 5.0], l).unwrap();
        assert_eq!(cb, [-10.0, 2.0, 2.0, 6.0]);
        let mut p = Path::new();
        p.move_to(1.0, 0.0);
        p.quad_to(Point::new(3.0, -1.0), Point::new(2.0, 5.0));
        p.close();
        let tb = clip::transformed_box(&p, l).unwrap();
        assert!(cb[0] <= tb[0] && cb[1] <= tb[1] && cb[2] >= tb[2] && cb[3] >= tb[3]);
        let skew = [[1.0, 1.0], [0.0, 1.0]];
        assert_eq!(
            control_box([0.0, 1.0, 0.0, 1.0], skew).unwrap(),
            [0.0, 0.0, 2.0, 1.0]
        );
    }

    /// The arguments: `--out` required, `--scenes` checked against the
    /// bench units and `corpus`, the default every scene.
    /// Mutation run: `parse_counts_args` without the `--scenes` check:
    /// `nowhere` was accepted and the test failed; restored.
    #[test]
    fn counts_arguments() {
        let a =
            |l: &[&str]| parse_counts_args(&l.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert!(a(&[]).is_err());
        let d = a(&["--out", "x"]).unwrap();
        assert_eq!(d.scenes, DEFAULT_SCENES);
        assert_eq!(
            a(&["--out", "x", "--scenes", "corpus,tiger-1280x800"])
                .unwrap()
                .scenes,
            ["corpus", "tiger-1280x800"]
        );
        assert!(a(&["--out", "x", "--scenes", "nowhere"]).is_err());
        assert!(a(&["--out"]).is_err());
    }
}
