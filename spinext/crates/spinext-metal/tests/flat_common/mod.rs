// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Helpers shared by design/017's tests of the flat stage (step g2-t):
//! `model_flat.rs`, `gpu_flat_stage.rs`, `gpu_flat_bounds.rs` and
//! `spinext-timing/tests/gpu_flat_scenes.rs` (which includes this file by
//! path).
//!
//! - The cases: by-hand flat paths and placements of design/017's testing
//!   plan, seeded ones from design/016's generated inputs, the corpus's.
//! - [`reference_stage`]: the words "The layout, exactly" and the
//!   kernels' descriptions give, built from `transform_flat`,
//!   `segment_items` and core's bounds, apart from the model: what
//!   `flat_stage(flat_tables(..))` and `run_flat_stage` must equal.
//! - [`actual`]: a fill's actual pieces (`walk_box`'s bound), items and
//!   box, which P, I and the corner box must contain.
//! - [`assert_stage_eq`]: a comparison naming the first word that
//!   differs.

// Each test file includes this module and uses only part of it.
#![allow(dead_code)]

use spinext_core::flat::{item_bound, piece_bound, validate_flat, validate_placed};
use spinext_core::layout::{BatchItem, Segment};
use spinext_core::{FillRule, FlatPath, Path, Placed, Transform, flatten, place, transform_flat};
use spinext_metal::model::flat::{
    FLAT_ITEM_ALIGN, FLAT_SEGMENT_ALIGN, FlatChain, FlatRow, FlatStageOutput, FlatTables,
};
use spinext_metal::model::rasterize::segments_of;
use spinext_metal::model::testing::segment_items;
use spinext_metal::msl::{RC_FLAT_LEN, RC_FLAT_TOTAL, RC_ITEMS, RC_OVERFLOW, RC_WORDS};
use spinext_testkit::flat::{by_hand_inputs, clamp_inputs, generated_inputs, square_9_10};

/// 2^20 (R7, R20).
pub const LIMIT: i32 = 1 << 20;

/// k (R19b G5).
pub const K: u32 = 39;

/// A = 2^k·I, C = 0: each vertex is its stored point.
pub const UNIT: Placed = Placed {
    a: [1 << K, 0, 0, 1 << K],
    c: [0, 0],
};

/// No forced reserve.
pub const NO_RESERVE: [u32; 2] = [u32::MAX, u32::MAX];

/// Word `at` of a counts row. A function, so that a word index past a
/// skeleton's `RC_WORDS` is not a constant index into an array.
pub fn word(rc: &[u32], at: u32) -> u32 {
    rc[at as usize]
}

/// Sets word `at` of a counts row; as [`word`].
pub fn set_word(rc: &mut [u32], at: u32, value: u32) {
    rc[at as usize] = value;
}

/// One flat fill: a name, its path and its placement.
#[derive(Clone, Debug)]
pub struct FlatCase {
    pub name: String,
    pub flat: FlatPath,
    pub placed: Placed,
}

/// A `FlatPath` with these points and ends and every other field valid:
/// level 1, a box and h that are not 0, e = 0, Q the largest |q| on each
/// axis.
pub fn flat_of(points: Vec<[i32; 2]>, ends: Vec<u32>) -> FlatPath {
    let q = |i: usize| {
        points
            .iter()
            .map(|p| p[i].unsigned_abs())
            .max()
            .unwrap_or(0)
    };
    FlatPath {
        rule: FillRule::NonZero,
        level: 1.0,
        bbox: [-1.0, 1.0, -1.0, 1.0],
        origin: [0.0, 0.0],
        half_extent: 1.0,
        exp: 0,
        q_max: [q(0), q(1)],
        points,
        subpath_ends: ends,
    }
}

/// The square (0, 0), (10, 0), (10, 10), (0, 10): n 4, P 15, I 7 under
/// [`UNIT`].
pub fn square() -> FlatPath {
    flat_of(vec![[0, 0], [10, 0], [10, 10], [0, 10]], vec![4])
}

/// The triangle (0, 0), (64, 0), (0, 64): n 3, P 18, I 6 under [`UNIT`].
pub fn triangle() -> FlatPath {
    flat_of(vec![[0, 0], [64, 0], [0, 64]], vec![3])
}

/// A lone `MoveTo`: one stored point, n = 0, not empty.
pub fn lone_move_to() -> FlatPath {
    flat_of(vec![[3, 4]], vec![1])
}

/// The case of `flat` under `placed`.
pub fn case(name: &str, flat: FlatPath, placed: Placed) -> FlatCase {
    FlatCase {
        name: name.to_owned(),
        flat,
        placed,
    }
}

/// The zero-segment cases: the empty path, one `MoveTo` (flattened and
/// by hand), single-vertex subpaths only.
pub fn zero_segment_cases() -> Vec<FlatCase> {
    let mut p = Path::new();
    p.move_to(3.0, 4.0);
    let mut out = Vec::new();
    for (name, path) in [("empty", Path::new()), ("one MoveTo", p)] {
        let flat = flatten(&path, FillRule::NonZero, 2.0).expect("flattens");
        let placed = place(&flat, Transform::IDENTITY, [0.5, 0.25]).expect("places");
        out.push(case(name, flat, placed));
    }
    out.push(case("lone MoveTo by hand", lone_move_to(), UNIT));
    out.push(case(
        "single-vertex subpaths",
        flat_of(vec![[0, 0], [5, 5], [-9, 9]], vec![1, 2, 3]),
        UNIT,
    ));
    out
}

/// The by-hand cases of design/017's testing plan that a renderer
/// accepts: SPEC 9.10's square at t = (0.25, 0) and (1/64, 0); a
/// single-vertex subpath between two others; a zero-length segment; an
/// all-horizontal fill; segments of 8 and 9 cells; a vertical segment of
/// 2^20 subpixels; a corner vertex at 2^20; the square and triangle of
/// the worked example; the zero-segment cases.
pub fn by_hand_cases() -> Vec<FlatCase> {
    let mut out = Vec::new();
    let s910 = flatten(&square_9_10(), FillRule::NonZero, 2.0).expect("flattens");
    for t in [[0.25, 0.0], [1.0 / 64.0, 0.0]] {
        let placed = place(&s910, Transform::IDENTITY, t).expect("places");
        out.push(case(
            &format!("square 9.10 at t = {t:?}"),
            s910.clone(),
            placed,
        ));
    }
    let mut paths: Vec<(&str, Path)> = Vec::new();
    let mut p = Path::new();
    p.move_to(0.0, 0.0)
        .line_to(4.0, 0.0)
        .line_to(0.0, 3.0)
        .move_to(9.0, 9.0)
        .move_to(5.0, 5.0)
        .line_to(8.0, 5.0)
        .line_to(5.0, 8.0);
    paths.push(("single-vertex subpath between two others", p));
    let mut p = Path::new();
    p.move_to(0.0, 0.0)
        .line_to(3.0, 0.0)
        .line_to(3.0, 0.0)
        .line_to(0.0, 3.0)
        .close();
    paths.push(("zero-length segment", p));
    let mut p = Path::new();
    p.move_to(0.0, 1.0).line_to(5.0, 1.0).line_to(9.0, 1.0);
    paths.push(("all horizontal", p));
    for (name, path) in paths {
        let flat = flatten(&path, FillRule::EvenOdd, 2.0).expect("flattens");
        let placed = place(&flat, Transform::IDENTITY, [0.375, 0.75]).expect("places");
        out.push(case(name, flat, placed));
    }
    out.push(case(
        "single-vertex subpath between two others, by hand",
        flat_of(
            vec![[0, 0], [4, 0], [0, 3], [100, -100], [5, 5], [8, 5], [5, 8]],
            vec![3, 4, 7],
        ),
        UNIT,
    ));
    for (name, len, off) in [
        ("8 cells", 8 * 32, 0),
        ("8 cells, half a cell off", 8 * 32, 16),
        ("9 cells", 9 * 32, 0),
        ("9 cells, half a cell off", 9 * 32, 16),
    ] {
        out.push(case(
            name,
            flat_of(vec![[off, 0], [off + len, 5], [off, 9]], vec![3]),
            UNIT,
        ));
    }
    out.push(case(
        "vertical 2^20",
        flat_of(vec![[0, 0], [0, LIMIT], [7, LIMIT]], vec![3]),
        UNIT,
    ));
    out.push(case(
        "corner vertex at 2^20",
        flat_of(vec![[0, 0], [LIMIT, 0], [0, 1]], vec![3]),
        UNIT,
    ));
    out.push(case("square", square(), UNIT));
    out.push(case("triangle", triangle(), UNIT));
    out.extend(zero_segment_cases());
    out
}

/// Every placement of design/016's inputs (`by_hand_inputs`,
/// `clamp_inputs` and `generated_inputs(seed, count)`) that `flatten`,
/// `place` and `validate_placed` accept: placements across G3's
/// boundary included.
pub fn seeded_cases(seed: u64, count: usize) -> Vec<FlatCase> {
    let mut inputs = by_hand_inputs();
    inputs.extend(clamp_inputs());
    inputs.extend(generated_inputs(seed, count));
    let mut out = Vec::new();
    for input in inputs {
        let Ok(flat) = flatten(&input.path, input.rule, input.level) else {
            continue;
        };
        let Ok(fig) = validate_flat(&flat) else {
            continue;
        };
        for (k, &(m, t)) in input.placements.iter().enumerate() {
            let Ok(placed) = place(&flat, Transform::new(m[0], m[1], m[2], m[3]), t) else {
                continue;
            };
            if validate_placed(&fig, &placed).is_err() {
                continue;
            }
            out.push(FlatCase {
                name: format!("{seed:#x} {} placement {k}", input.name),
                flat: flat.clone(),
                placed,
            });
        }
    }
    out
}

/// The corpus's fills flattened and placed as its R19b adapter places
/// them (level `second_level` of the fill's transform, t = 0), each
/// passing `validate_placed`; `None` when the corpus is absent (a panic
/// then if `SPINEXT_REQUIRE_CORPUS` is set).
pub fn corpus_cases() -> Option<Vec<FlatCase>> {
    use spinext_testkit::goldens::Content;
    let scenes = match spinext_testkit::flat::corpus_scenes() {
        None => {
            assert!(
                !spinext_testkit::conformance::corpus_required(),
                "the corpus is absent"
            );
            println!("the corpus is absent; its cases are skipped");
            return None;
        }
        Some(s) => s.expect("the corpus loads"),
    };
    let mut out = Vec::new();
    for scene in &scenes {
        let Content::Scene(desc) = &scene.content else {
            continue;
        };
        for (k, fill) in desc.fills.values().enumerate() {
            let m = fill.transform;
            let Ok(flat) = flatten(
                &fill.path,
                fill.rule,
                spinext_testkit::flat::second_level(m),
            ) else {
                continue;
            };
            let Ok(placed) = place(&flat, m, [0.0, 0.0]) else {
                continue;
            };
            let Ok(fig) = validate_flat(&flat) else {
                continue;
            };
            if validate_placed(&fig, &placed).is_err() {
                continue;
            }
            out.push(FlatCase {
                name: format!("{} fill {k}", scene.name),
                flat,
                placed,
            });
        }
    }
    Some(out)
}

/// The pairs of `cases`, as the model and the hooks take them.
pub fn pairs(cases: &[FlatCase]) -> Vec<(&FlatPath, Placed)> {
    cases.iter().map(|c| (&c.flat, c.placed)).collect()
}

/// Chain lengths cutting `fills` fills into chains of at most `per`.
pub fn chains_of(fills: usize, per: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut left = fills;
    while left > 0 {
        out.push(left.min(per));
        left -= left.min(per);
    }
    out
}

/// The subpaths of `f` of at least two stored points, in order.
pub fn kept_subpaths(f: &FlatPath) -> Vec<&[[i32; 2]]> {
    let mut out = Vec::new();
    let mut start = 0usize;
    for &end in &f.subpath_ends {
        let sub = &f.points[start..end as usize];
        start = end as usize;
        if sub.len() >= 2 {
            out.push(sub);
        }
    }
    out
}

/// ⌈v / a⌉·a.
fn align(v: u32, a: u32) -> u32 {
    v.div_ceil(a) * a
}

/// design/017's flat stage for `fills` cut into `chains` under `reserve`
/// (pieces, items), from its text: the arena of "What lives on the GPU"
/// item "Layout", the bases and lengths of "The layout, exactly", each
/// slot's segment from `transform_flat`, its count and the chain's items
/// from `segment_items` (each segment numbered from its chain's base),
/// the scan's total, `RC_ITEMS` = min(total, item bound) and
/// `RC_OVERFLOW` bit 1 when the total exceeds the item bound.
///
/// # Panics
///
/// If the chain lengths do not sum to the fills, or a path fails
/// `validate_flat`.
pub fn reference_stage(
    fills: &[(&FlatPath, Placed)],
    chains: &[usize],
    reserve: [u32; 2],
) -> FlatStageOutput {
    assert_eq!(chains.iter().sum::<usize>(), fills.len(), "chain lengths");
    let mut t = FlatTables::default();
    // Per row: its fill's pair.
    let mut row_pairs: Vec<(&FlatPath, Placed)> = Vec::new();
    let (mut dense, mut first_fill) = (0u32, 0usize);
    let (mut segment_base, mut item_base) = (0u32, 0u32);
    for &len in chains {
        let rows_start = t.rows.len() as u32;
        let mut in_chain = 0u32;
        let (mut p, mut i) = (0u64, 0u64);
        for (k, &(f, placed)) in fills[first_fill..first_fill + len].iter().enumerate() {
            let fig = validate_flat(f).expect("a valid path");
            p = p.saturating_add(piece_bound(&fig, placed.a));
            i = i.saturating_add(item_bound(&fig, placed.a));
            let n = fig.segments;
            if n == 0 {
                continue;
            }
            let arena_base = t.arena.len() as u32;
            let subs = kept_subpaths(f);
            for sub in &subs {
                for q in *sub {
                    t.arena.push(q[0] as u32);
                    t.arena.push(q[1] as u32);
                }
            }
            let mut end = 0u32;
            for sub in &subs {
                end += sub.len() as u32;
                t.arena.push(end);
            }
            assert_eq!(end, n, "n is the kept points");
            t.rows.push(FlatRow {
                dense_base: dense,
                out_base: segment_base + in_chain,
                arena_base,
                segments: n,
                ends_base: arena_base + 2 * n,
                subpaths: subs.len() as u32,
                fill: k as u32,
                pad: 0,
                a: placed.a,
                c: placed.c,
            });
            row_pairs.push((f, placed));
            dense += n;
            in_chain += n;
        }
        first_fill += len;
        let item_bound = i.min(u64::from(reserve[1])) as u32;
        t.chains.push(FlatChain {
            rows: rows_start..t.rows.len() as u32,
            segment_base,
            segments: in_chain,
            item_base,
            item_bound,
            piece_bound: p.min(u64::from(reserve[0])),
        });
        segment_base = align(segment_base + in_chain, FLAT_SEGMENT_ALIGN);
        item_base = align(item_base + item_bound, FLAT_ITEM_ALIGN);
    }
    let (slots, items_len) = match t.chains.last() {
        None => (0, 0),
        Some(c) => (
            (c.segment_base + c.segments) as usize,
            (c.item_base + c.item_bound) as usize,
        ),
    };
    let mut out = FlatStageOutput {
        segments: vec![Segment::default(); slots],
        fill_index: vec![0; slots],
        item_count: vec![0; slots],
        items: vec![BatchItem::default(); items_len],
        rc: Vec::new(),
        tables: FlatTables::default(),
    };
    for chain in &t.chains {
        for r in chain.rows.clone() {
            let row = t.rows[r as usize];
            let (f, placed) = row_pairs[r as usize];
            let segs = segments_of(&transform_flat(f, &placed));
            assert_eq!(segs.len(), row.segments as usize, "transform_flat's n");
            for (j, s) in segs.iter().enumerate() {
                let slot = row.out_base as usize + j;
                out.segments[slot] = *s;
                out.fill_index[slot] = row.fill;
                out.item_count[slot] =
                    segment_items(s, slot as u32 - chain.segment_base).len() as u32;
            }
        }
        let mut items = Vec::new();
        for j in 0..chain.segments {
            let s = out.segments[(chain.segment_base + j) as usize];
            items.extend(segment_items(&s, j));
        }
        let total = items.len() as u32;
        let kept = total.min(chain.item_bound);
        for (k, item) in items.iter().take(kept as usize).enumerate() {
            out.items[chain.item_base as usize + k] = *item;
        }
        let mut rc = [0u32; RC_WORDS];
        set_word(&mut rc, RC_FLAT_LEN, chain.segments);
        set_word(&mut rc, RC_FLAT_TOTAL, total);
        set_word(&mut rc, RC_ITEMS, kept);
        set_word(
            &mut rc,
            RC_OVERFLOW,
            if total > chain.item_bound { 2 } else { 0 },
        );
        out.rc.push(rc);
    }
    out.tables = t;
    out
}

/// The chains whose counts row has a non-zero `RC_OVERFLOW`: what the
/// renderer adds to `bound_overflows` for them.
pub fn overflow_count(rc: &[[u32; RC_WORDS]]) -> u64 {
    rc.iter().filter(|w| word(&w[..], RC_OVERFLOW) != 0).count() as u64
}

/// The first index where `got` and `want` differ, or where one ends.
fn first_difference<T: PartialEq + core::fmt::Debug>(got: &[T], want: &[T]) -> Option<String> {
    if let Some(i) = got.iter().zip(want).position(|(a, b)| a != b) {
        return Some(format!("at {i}: got {:?}, want {:?}", got[i], want[i]));
    }
    (got.len() != want.len()).then(|| format!("length: got {}, want {}", got.len(), want.len()))
}

/// Asserts `got` = `want`, naming the first buffer and word that differ.
pub fn assert_stage_eq(what: &str, got: &FlatStageOutput, want: &FlatStageOutput) {
    let checks = [
        (
            "arena",
            first_difference(&got.tables.arena, &want.tables.arena),
        ),
        (
            "rows",
            first_difference(&got.tables.rows, &want.tables.rows),
        ),
        (
            "chains",
            first_difference(&got.tables.chains, &want.tables.chains),
        ),
        ("segments", first_difference(&got.segments, &want.segments)),
        (
            "fill_index",
            first_difference(&got.fill_index, &want.fill_index),
        ),
        (
            "item_count",
            first_difference(&got.item_count, &want.item_count),
        ),
        ("items", first_difference(&got.items, &want.items)),
        ("rc", first_difference(&got.rc, &want.rc)),
    ];
    for (name, d) in checks {
        if let Some(d) = d {
            panic!("{what}: {name} differs {d}");
        }
    }
    assert!(got == want, "{what}: differs");
}

/// What a fill gives: its segments' actual pieces (`walk_box`'s bound:
/// per segment not horizontal, the multiples of 32 strictly between its
/// ends' y, the same for x, plus 1), its items (Σ `segment_items`), and
/// the box (row0, column0, rows, columns) of its segments' end points in
/// pixels, or `None` with no segment.
pub struct Actual {
    pub pieces: u64,
    pub items: u64,
    pub vertex_box: Option<(i32, i32, u32, u32)>,
}

/// The multiples of 32 strictly between `a` and `b`.
fn crossed(a: i32, b: i32) -> u64 {
    let (lo, hi) = (i64::from(a.min(b)), i64::from(a.max(b)));
    ((hi - 1).div_euclid(32) - lo.div_euclid(32)).max(0) as u64
}

/// [`Actual`] of `f` under `placed`.
pub fn actual(f: &FlatPath, placed: &Placed) -> Actual {
    let segs = segments_of(&transform_flat(f, placed));
    let mut pieces = 0u64;
    let mut items = 0u64;
    let mut b: Option<(i32, i32, i32, i32)> = None;
    for (j, s) in segs.iter().enumerate() {
        if s.y0 != s.y1 {
            pieces += crossed(s.y0, s.y1) + crossed(s.x0, s.x1) + 1;
        }
        items += segment_items(s, j as u32).len() as u64;
        for (x, y) in [(s.x0, s.y0), (s.x1, s.y1)] {
            let (r, c) = (y.div_euclid(32), x.div_euclid(32));
            b = Some(match b {
                None => (r, r, c, c),
                Some((r0, r1, c0, c1)) => (r0.min(r), r1.max(r), c0.min(c), c1.max(c)),
            });
        }
    }
    Actual {
        pieces,
        items,
        vertex_box: b.map(|(r0, r1, c0, c1)| (r0, c0, (r1 - r0 + 1) as u32, (c1 - c0 + 1) as u32)),
    }
}

/// Checks P ≥ actual pieces, I ≥ items and the corner box ⊇ the box of
/// every vertex for one case; returns a failure's text.
pub fn bounds_hold(c: &FlatCase) -> Result<(), String> {
    let fig = validate_flat(&c.flat).map_err(|e| format!("{}: {e:?}", c.name))?;
    let b = validate_placed(&fig, &c.placed).map_err(|e| format!("{}: {e:?}", c.name))?;
    let a = actual(&c.flat, &c.placed);
    if b.pieces < a.pieces {
        return Err(format!("{}: P {} < pieces {}", c.name, b.pieces, a.pieces));
    }
    if b.items < a.items {
        return Err(format!("{}: I {} < items {}", c.name, b.items, a.items));
    }
    if let Some((r0, c0, rows, columns)) = a.vertex_box {
        let inside = b.row0 <= r0
            && b.column0 <= c0
            && i64::from(b.row0) + i64::from(b.rows) >= i64::from(r0) + i64::from(rows)
            && i64::from(b.column0) + i64::from(b.columns) >= i64::from(c0) + i64::from(columns);
        if !inside {
            return Err(format!(
                "{}: corner box {b:?} misses the vertices' box {:?}",
                c.name, a.vertex_box
            ));
        }
    }
    Ok(())
}
