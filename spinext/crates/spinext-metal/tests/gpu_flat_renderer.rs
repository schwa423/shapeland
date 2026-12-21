// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017's `metal` through `FlatRenderer` (step g4), as cases of
//! the GPU harness (`harness`, described in `gpu.rs`): each in a child
//! process under API and shader validation, killed at its timeout, run
//! only when `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise
//! printing a skip line and passing. Every test is ignored until step g4
//! implements the trait for `metal` (`#[ignore = "g4"]`).
//!
//! - `flat_renderer/shared_{composite,sort,place,all}`: the testkit's
//!   shared cases (`check_flat_all`) on `metal`, with a fresh `metal`
//!   twin and `cpu` as the reference, at each `Stages`.
//! - `flat_renderer/ids_exhausted`: from `force_next_flat_id(u32::MAX −
//!   1)`, one upload and then `FlatIdsExhausted`.
//! - `flat_renderer/values_{composite,sort,place,all}`: by-hand and
//!   seeded flat fills at each `Stages`, raster values equal to `cpu`'s
//!   `rasterize` of `transform_flat`, one at a time and through
//!   `rasterize_placed_all` with zero-segment fills between others.
//! - `flat_renderer/mixed_{composite,sort,place,all}`: frames mixing R19,
//!   CPU-made R19b and flat fills, equal to `cpu`'s at tile sizes 4, 8
//!   and 16, across releases of paths and rasters, rendered in place
//!   with frames in flight.
//! - `flat_renderer/mixed_chains`: one flush of flat and prepared fills
//!   cut into several chains of each kind (`force_piece_capacity`), the
//!   flush log's flat fills and chains, values equal to `cpu`'s.
//! - `flat_renderer/errors`: the trait's errors, as `cpu`'s and `simd`'s,
//!   and a failed `rasterize_placed_all` queues nothing.
//! - `flat_renderer/no_wait`: `upload_flat` and `release_flat` with a
//!   render in flight and fills queued count no wait, encode nothing,
//!   read nothing back (the thread's `Tally`), flush nothing (the flush
//!   log, the queue, `ready_at` of the queued rasters) and commit
//!   nothing.
//! - `flat_renderer/arena`: growth with a frame in flight and fills
//!   queued on released paths, then compaction with frames in flight,
//!   observed through `arena_log`; every flat fill equal to `cpu`'s.
//! - `flat_renderer/fallback`: a flat fill over the piece capacity forced
//!   by `force_piece_capacity`, alone and between small ones: chunked as
//!   a prepared fill, equal to `cpu`'s.
//! - `flat_renderer/corpus`: every corpus fill flattened and placed as
//!   the corpus's R19b adapter does (level `second_level` of its
//!   transform, t = 0), equal to `cpu`'s; skipped when the corpus is
//!   absent unless `SPINEXT_REQUIRE_CORPUS=1`.
//!
//! The cases that flush at `Stages::All` end with `bound_overflows()` 0.
//! The model's tests are `model_flat.rs`, the stage's
//! `gpu_flat_stage.rs`, the forced reserves and the report
//! `gpu_flat_bounds.rs`, Tiger and Paris
//! `spinext-timing/tests/gpu_flat_scenes.rs`.
//!
//! Each test's comment names the mutation it is meant to catch.

mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, SMALL, run_in_child};

const MIN: u64 = 60;

/// The shared cases at one stage setting: about 1,000 cases on `metal`,
/// its twin and `cpu`.
const SHARED: Duration = Duration::from_secs(10 * MIN);
/// Twelve frames' worth of fills in one flush, and `cpu`'s.
const CHAINS: Duration = Duration::from_secs(3 * MIN);
/// The seeded cases at one stage setting, with `cpu`'s references.
const VALUES: Duration = Duration::from_secs(5 * MIN);
/// Three frames of twelve fills at three tile sizes, plus in place.
const MIXED: Duration = Duration::from_secs(5 * MIN);
/// About 4 M stored points uploaded and 1,000 fills compared.
const ARENA: Duration = Duration::from_secs(10 * MIN);
/// One fill of 720,000 segments on `metal` and `cpu`.
const FALLBACK: Duration = Duration::from_secs(5 * MIN);
/// 2,331 paths of the corpus on `metal` and `cpu`.
const CORPUS: Duration = Duration::from_secs(15 * MIN);

/// The child: runs the case its environment names, or nothing.
#[test]
fn child() {
    let Ok(case) = env::var(CASE_VAR) else {
        return;
    };
    #[cfg(target_os = "macos")]
    cases::run(&case);
    #[cfg(not(target_os = "macos"))]
    panic!("GPU case {case} in a child on a host without Metal");
}

/// The shared cases on `metal` with only segment and composite on the
/// GPU: `rasterize_placed` below `Stages::All` is `transform_flat` and
/// the CPU's rasterize.
///
/// Mutations caught: below `Stages::All`, `rasterize_placed` queueing the
/// fill for the GPU's flat chains; `rasterize_placed_all` retaining a
/// pair before a failing one; ids reused after release; `flat_bytes`
/// other than 8·n + 4·subpaths.
#[test]
fn shared_at_composite() {
    run_in_child("flat_renderer/shared_composite", SHARED);
}

/// As [`shared_at_composite`], sort on the GPU too.
#[test]
fn shared_at_sort() {
    run_in_child("flat_renderer/shared_sort", SHARED);
}

/// As [`shared_at_composite`], place on the GPU too.
#[test]
fn shared_at_place() {
    run_in_child("flat_renderer/shared_place", SHARED);
}

/// The shared cases on `metal` with every stage on the GPU: the
/// transform dispatch, the scan, `flat_expand` and the flat chains.
///
/// Mutations caught: as [`shared_at_composite`]; the vertex rule's tie
/// term dropped; the closing segment to the subpath's second point; a
/// single-vertex subpath kept in the arena; `flat_expand`'s `first` off
/// by one cell; the frames' flat fills drawn from a released path's
/// moved points.
#[test]
fn shared_at_all() {
    run_in_child("flat_renderer/shared_all", SHARED);
}

/// From `force_next_flat_id(u32::MAX − 1)`, one upload gets
/// `FlatId(u32::MAX − 1)` and the next is `FlatIdsExhausted`.
///
/// Mutations caught: exhaustion not checked (the id wraps to 0), or
/// checked one id early; `force_next_flat_id` not setting the next id.
#[test]
fn ids_exhausted() {
    run_in_child("flat_renderer/ids_exhausted", SMALL);
}

/// One flush of flat and prepared fills cut into chains of each kind.
///
/// Mutations caught: flat and prepared fills in one chain (Q7 (a): no
/// flat chain counted); the flat chains' `BatchFill`s written over the
/// prepared chains' in the `fills` table (values differ); every flat
/// fill taking the CPU's fallback (no flat fill counted); the flat queue
/// cut at the piece capacity by actual pieces rather than Σ P (fewer
/// chains); a chain closed one fill early or late (`<` for `≤` in the
/// cut); the prepared queue's chains not counted in `chains`.
#[test]
fn mixed_chains() {
    run_in_child("flat_renderer/mixed_chains", CHAINS);
}

/// The CPU fallback's threshold under `force_piece_capacity`: a flat
/// fill whose P equals the capacity goes in a flat chain; one whose P is
/// the capacity plus one falls back.
///
/// Mutations caught: the fallback taken at P ≥ capacity rather than P >
/// capacity (the first fill counts in no flat chain); the fallback taken
/// only past capacity + 1 (the second counts in `flat_fills`); a fallback
/// fill missing from `fills`.
#[test]
fn fallback_threshold() {
    run_in_child("flat_renderer/fallback_threshold", SMALL);
}

/// Flat fills' raster values equal `cpu`'s with only segment and
/// composite on the GPU.
///
/// Mutations caught: below `Stages::All`, `rasterize_placed` queueing the
/// fill for the GPU instead of `transform_flat` and `add_on_cpu`.
#[test]
fn values_at_composite() {
    run_in_child("flat_renderer/values_composite", VALUES);
}

/// As [`values_at_composite`], sort on the GPU too.
#[test]
fn values_at_sort() {
    run_in_child("flat_renderer/values_sort", VALUES);
}

/// As [`values_at_composite`], place on the GPU too.
#[test]
fn values_at_place() {
    run_in_child("flat_renderer/values_place", VALUES);
}

/// Every stage on the GPU: the transform dispatch, the scan and
/// `flat_expand`, and the flat chains.
///
/// Mutations caught: the vertex rule's tie term dropped; the closing
/// segment to the subpath's second point; a single-vertex subpath kept;
/// ⌊ for ⌈ in the item count; `flat_expand`'s `first` off by one cell;
/// the fill search taking the first base ≤ g (a zero-segment fill
/// before another wins its segments); the padding dropped.
#[test]
fn values_at_all() {
    run_in_child("flat_renderer/values_all", VALUES);
}

/// Mixed frames equal `cpu`'s with only segment and composite on the GPU.
///
/// Mutations caught: as [`values_at_composite`], seen in whole frames.
#[test]
fn mixed_at_composite() {
    run_in_child("flat_renderer/mixed_composite", MIXED);
}

/// As [`mixed_at_composite`], sort on the GPU too.
#[test]
fn mixed_at_sort() {
    run_in_child("flat_renderer/mixed_sort", MIXED);
}

/// As [`mixed_at_composite`], place on the GPU too.
#[test]
fn mixed_at_place() {
    run_in_child("flat_renderer/mixed_place", MIXED);
}

/// Mixed frames equal `cpu`'s with every stage on the GPU.
///
/// Mutations caught: flat fills and first-preparation fills sharing a
/// chain's tables (the flat chains' `BatchFill`s written over the
/// others'); the flat queue not cleared at the end of a flush (a later
/// frame draws a released fill again); `flush_queue`'s early return
/// testing the first queue only (a frame of flat fills alone draws
/// nothing).
#[test]
fn mixed_at_all() {
    run_in_child("flat_renderer/mixed_all", MIXED);
}

/// The trait's errors on `metal`.
///
/// Mutations caught: `upload_flat` without `validate_flat`;
/// `rasterize_placed` without `validate_placed`; `rasterize_placed_all`
/// queueing the pairs before a later one fails; a released handle issued
/// again.
#[test]
fn errors() {
    run_in_child("flat_renderer/errors", SMALL);
}

/// No wait, no encoder and no read at upload or release.
///
/// Mutations caught: `upload_flat` waiting for the frames in flight
/// before writing the arena; `release_flat` flushing the queue.
#[test]
fn no_wait_at_upload_or_release() {
    run_in_child("flat_renderer/no_wait", SMALL);
}

/// Arena growth and compaction with fills queued and frames in flight.
///
/// Mutations caught: growth copying live paths only (a queued fill of a
/// released path reads another path's points); compaction moving a path
/// a committed frame still reads; bases rewritten for live paths but not
/// for released ones named by queued fills.
#[test]
fn arena_growth_and_compaction() {
    run_in_child("flat_renderer/arena", ARENA);
}

/// A flat fill over the piece capacity takes the CPU fallback.
///
/// Mutations caught: the fallback skipped (the fill's chain clamps and
/// draws a wrong raster, or the bound overflows); the fallback reading
/// the path from a released or moved place; the fallback fill counted in
/// `flat_fills` or cut into a flat chain (`flat_fills` and `flat_chains`
/// count the flat queue only); a fallback fill missing from `fills`.
#[test]
fn piece_capacity_fallback() {
    run_in_child("flat_renderer/fallback", FALLBACK);
}

/// The corpus's flat fills equal `cpu`'s.
///
/// Mutations caught: as [`values_at_all`], on the corpus's paths; P
/// without its 3n term (a chain clamps: values differ).
#[test]
fn corpus_equals_cpu() {
    run_in_child("flat_renderer/corpus", CORPUS);
}

#[cfg(target_os = "macos")]
mod cases {
    use spinext_core::flat_renderer::{FlatId, FlatRenderer};
    use spinext_core::{
        Color, Error, FillRule, FlatPath, Frame, Instance, Path, Placed, PreparedFill, RasterId,
        RasterValue, Rect, Renderer, SurfaceSize, Target, TileSize, Transform, flatten, place,
        transform_flat,
    };
    use spinext_cpu::CpuRenderer;
    use spinext_metal::metal::{MTLCreateSystemDefaultDevice, tally};
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{ArenaLog, Hooks, Stages};
    use spinext_testkit::flat::{
        generated_inputs, level_for, random_path, second_level, square_9_10,
    };
    use spinext_testkit::flat_renderer::check_flat_all;
    use spinext_testkit::goldens::Content;
    use spinext_testkit::rng::Rng;

    use super::harness::{NO_DEVICE, PASSED};

    /// 2^20 (R7, R20).
    const LIMIT: i32 = 1 << 20;

    /// k (R19b G5).
    const K: u32 = 39;

    /// A = 2^k·I, C = 0: each vertex is its stored point.
    const UNIT: Placed = Placed {
        a: [1 << K, 0, 0, 1 << K],
        c: [0, 0],
    };

    pub fn run(case: &str) {
        if MTLCreateSystemDefaultDevice().is_none() {
            println!("{NO_DEVICE}");
            return;
        }
        let stage = |s: &str| match s {
            "composite" => Stages::Composite,
            "sort" => Stages::Sort,
            "place" => Stages::Place,
            "all" => Stages::All,
            _ => panic!("unknown stages {s}"),
        };
        objc2::rc::autoreleasepool(|_| match case.rsplit_once('_') {
            Some(("flat_renderer/shared", s)) => shared(stage(s)),
            Some(("flat_renderer/values", s)) => values(stage(s)),
            Some(("flat_renderer/mixed", s)) if s != "chains" => mixed(stage(s)),
            _ => match case {
                "flat_renderer/ids_exhausted" => ids_exhausted(),
                "flat_renderer/mixed_chains" => mixed_chains(),
                "flat_renderer/errors" => errors(),
                "flat_renderer/no_wait" => no_wait(),
                "flat_renderer/arena" => arena(),
                "flat_renderer/fallback" => fallback(),
                "flat_renderer/fallback_threshold" => fallback_threshold(),
                "flat_renderer/corpus" => corpus(),
                _ => panic!("unknown GPU case {case}"),
            },
        });
        println!("{PASSED}: {case}");
    }

    fn renderer(stages: Stages) -> MetalRenderer {
        MetalRenderer::with_stages(stages).expect("a Metal device")
    }

    /// The shared cases with a fresh `metal` twin of the same stages and
    /// `cpu` as the reference.
    fn shared(stages: Stages) {
        let mut r = renderer(stages);
        let report = check_flat_all(&mut r, &mut renderer(stages), &mut CpuRenderer::new());
        assert!(report.passed(), "{stages:?}: {report}");
        assert!(report.cases > 500, "{stages:?}: {report}");
        if stages == Stages::All {
            assert_no_overflow("shared", &mut r);
        }
    }

    fn ids_exhausted() {
        let mut r = renderer(Stages::All);
        let f = flat_of(vec![[0, 0], [10, 0], [10, 10], [0, 10]], vec![4]);
        r.force_next_flat_id(u32::MAX - 1);
        assert_eq!(r.upload_flat(&f), Ok(FlatId(u32::MAX - 1)));
        assert_eq!(r.upload_flat(&f), Err(Error::FlatIdsExhausted));
    }

    /// A flat fill to compare.
    struct Case {
        name: String,
        flat: FlatPath,
        placed: Placed,
    }

    /// A `FlatPath` with these points and ends, every other field valid.
    fn flat_of(points: Vec<[i32; 2]>, ends: Vec<u32>) -> FlatPath {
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

    /// Every placement of design/016's generated inputs that `flatten`
    /// and `place` accept.
    fn seeded_cases(seed: u64, count: usize) -> Vec<Case> {
        let mut out = Vec::new();
        for input in generated_inputs(seed, count) {
            let Ok(flat) = flatten(&input.path, input.rule, input.level) else {
                continue;
            };
            for (k, &(m, t)) in input.placements.iter().enumerate() {
                if let Ok(placed) = place(&flat, Transform::new(m[0], m[1], m[2], m[3]), t) {
                    out.push(Case {
                        name: format!("{seed:#x} {} placement {k}", input.name),
                        flat: flat.clone(),
                        placed,
                    });
                }
            }
        }
        out
    }

    /// The zero-segment cases: the empty path, one `MoveTo`, single-vertex
    /// subpaths only.
    fn zero_segment_cases() -> Vec<Case> {
        let mut p = Path::new();
        p.move_to(3.0, 4.0);
        let mut out = Vec::new();
        for (name, path) in [("empty", Path::new()), ("one MoveTo", p)] {
            let flat = flatten(&path, FillRule::NonZero, 2.0).expect("flattens");
            out.push(Case {
                name: name.to_owned(),
                placed: place(&flat, Transform::IDENTITY, [0.5, 0.25]).expect("places"),
                flat,
            });
        }
        out.push(Case {
            name: "single-vertex subpaths".to_owned(),
            flat: flat_of(vec![[0, 0], [5, 5], [-9, 9]], vec![1, 2, 3]),
            placed: UNIT,
        });
        out
    }

    /// The by-hand cases of design/017's testing plan that a renderer
    /// accepts (as `spinext-simd/tests/flat_renderer.rs`), the
    /// zero-segment ones included.
    fn by_hand_cases() -> Vec<Case> {
        let mut out = Vec::new();
        let square = flatten(&square_9_10(), FillRule::NonZero, 2.0).expect("flattens");
        for t in [[0.25, 0.0], [1.0 / 64.0, 0.0]] {
            out.push(Case {
                name: format!("square 9.10 at t = {t:?}"),
                placed: place(&square, Transform::IDENTITY, t).expect("places"),
                flat: square.clone(),
            });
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
            out.push(Case {
                name: name.to_owned(),
                placed: place(&flat, Transform::IDENTITY, [0.375, 0.75]).expect("places"),
                flat,
            });
        }
        for (name, len, off) in [
            ("8 cells", 8 * 32, 0),
            ("8 cells, half a cell off", 8 * 32, 16),
            ("9 cells", 9 * 32, 0),
            ("9 cells, half a cell off", 9 * 32, 16),
        ] {
            out.push(Case {
                name: name.to_owned(),
                flat: flat_of(vec![[off, 0], [off + len, 5], [off, 9]], vec![3]),
                placed: UNIT,
            });
        }
        out.push(Case {
            name: "vertical 2^20".to_owned(),
            flat: flat_of(vec![[0, 0], [0, LIMIT], [7, LIMIT]], vec![3]),
            placed: UNIT,
        });
        out.extend(zero_segment_cases());
        out
    }

    /// Each `InvalidFlatPath` case of `validate_flat` (the same list as
    /// `spinext-core/tests/flat_validate.rs`).
    fn invalid_flats() -> Vec<(&'static str, FlatPath)> {
        let base = || flat_of(vec![[0, 0], [10, 0], [10, 7], [0, 7]], vec![4]);
        let pts = || vec![[0, 0], [10, 0], [10, 7], [0, 7]];
        let mut out = vec![
            ("ends decreasing", flat_of(pts(), vec![3, 1, 4])),
            ("an end past the points", flat_of(pts(), vec![5])),
            ("an inner end past the points", flat_of(pts(), vec![6, 4])),
            ("last end short of the points", flat_of(pts(), vec![3])),
            ("no end for the points", flat_of(pts(), vec![])),
        ];
        let big = (1 << 29) + 1;
        out.push((
            "q_x past 2^29",
            flat_of(vec![[0, 0], [big, 0], [0, 1]], vec![3]),
        ));
        out.push((
            "q_y past 2^29",
            flat_of(vec![[0, 0], [0, -big], [1, 0]], vec![3]),
        ));
        let mut f = base();
        f.q_max[0] -= 1;
        out.push(("q_x past Q_x", f));
        let mut f = base();
        f.q_max[1] -= 1;
        out.push(("q_y past Q_y", f));
        let mut f = flat_of(vec![[0, 0], [i32::MIN, 0], [0, 1]], vec![3]);
        f.q_max = [u32::MAX, 1];
        out.push(("q_x = i32::MIN", f));
        for (name, level) in [
            ("level 0", 0.0),
            ("level -0", -0.0),
            ("level negative", -1.0),
            ("level NaN", f64::NAN),
            ("level +inf", f64::INFINITY),
        ] {
            let mut f = base();
            f.level = level;
            out.push((name, f));
        }
        let mut f = base();
        f.exp = -989;
        f.half_extent = 2f64.powi(-961);
        out.push(("e = -989", f));
        let mut f = base();
        f.exp = 932;
        f.half_extent = 2f64.powi(961);
        out.push(("e = 932", f));
        let mut f = base();
        f.half_extent = 0.0;
        f.exp = 1;
        out.push(("e = 1 with h = 0", f));
        let n = (1usize << 20) + 1;
        let points: Vec<[i32; 2]> = (0..n)
            .map(|i| [(i % 1000) as i32, (i / 1000) as i32])
            .collect();
        out.push(("n = 2^20 + 1", flat_of(points, vec![n as u32])));
        out
    }

    /// Pairs that fail `validate_placed`.
    fn out_of_range_pairs() -> Vec<(&'static str, FlatPath, Placed)> {
        let h = LIMIT / 2;
        let mut g6 = flat_of(vec![[0, 0], [1, 0], [1, 1], [0, 1]], vec![4]);
        g6.q_max = [1 << 29, 1];
        vec![
            (
                "corner vertex 2^20 + 1",
                flat_of(vec![[0, 0], [LIMIT + 1, 0], [0, 1]], vec![3]),
                UNIT,
            ),
            (
                "diamond's box corner",
                flat_of(
                    vec![[2 * h, 0], [0, 2 * h], [-2 * h, 0], [0, -2 * h]],
                    vec![4],
                ),
                Placed {
                    a: [1 << K, 1 << K, 0, 1 << K],
                    c: [0, 0],
                },
            ),
            (
                "G6 one past",
                g6,
                Placed {
                    a: [(1 << 34) - (1 << 9), 0, 0, 1 << K],
                    c: [0, 0],
                },
            ),
        ]
    }

    /// `cpu`'s raster value of `transform_flat(flat, placed)`.
    fn reference_value(flat: &FlatPath, placed: &Placed) -> RasterValue {
        let mut cpu = CpuRenderer::new();
        let id = cpu
            .rasterize(&transform_flat(flat, placed))
            .expect("the reference rasterizes");
        cpu.raster_value(id).expect("held")
    }

    /// Uploads and rasterizes `cases` one by one, then checks each value.
    fn check_one_by_one(what: &str, r: &mut MetalRenderer, cases: &[Case]) {
        let ids: Vec<RasterId> = cases
            .iter()
            .map(|c| {
                let f = r
                    .upload_flat(&c.flat)
                    .unwrap_or_else(|e| panic!("{what} {}: upload: {e:?}", c.name));
                r.rasterize_placed(f, &c.placed)
                    .unwrap_or_else(|e| panic!("{what} {}: {e:?}", c.name))
            })
            .collect();
        for (c, id) in cases.iter().zip(ids) {
            let got = r.raster_value(id).expect("held");
            assert!(
                got == reference_value(&c.flat, &c.placed),
                "{what} {}: raster value differs from cpu's",
                c.name
            );
        }
    }

    /// A `flush()` at the end of a case, then no overflow reported.
    fn assert_no_overflow(what: &str, r: &mut MetalRenderer) {
        r.flush();
        assert_eq!(r.bound_overflows(), 0, "{what}: bound_overflows");
    }

    fn values(stages: Stages) {
        let what = format!("{stages:?}");
        let mut r = renderer(stages);
        let mut cases = by_hand_cases();
        cases.extend(seeded_cases(0x017_4001, 80));
        check_one_by_one(&what, &mut r, &cases);
        // Through `rasterize_placed_all`, the zero-segment fills between
        // the others, so that a chain holds fills of no segment.
        let zeros = zero_segment_cases();
        let mut mixed: Vec<&Case> = Vec::new();
        for (k, c) in cases.iter().take(60).enumerate() {
            mixed.push(c);
            mixed.push(&zeros[k % zeros.len()]);
        }
        let pairs: Vec<(FlatId, Placed)> = mixed
            .iter()
            .map(|c| (r.upload_flat(&c.flat).expect("valid"), c.placed))
            .collect();
        let ids = r.rasterize_placed_all(&pairs).expect("valid");
        assert_eq!(ids.len(), pairs.len(), "{what}");
        for (c, id) in mixed.iter().zip(ids) {
            let got = r.raster_value(id).expect("held");
            assert!(
                got == reference_value(&c.flat, &c.placed),
                "{what} {} in a batch: differs",
                c.name
            );
        }
        if stages == Stages::All {
            assert_no_overflow(&what, &mut r);
        }
    }

    /// Twelve seeded fills for a mixed frame: each a flat path and
    /// placement a few pixels across near the origin, and its R19
    /// preparation.
    fn seeded_frame_fills(rng: &mut Rng) -> Vec<(Case, PreparedFill)> {
        let mut out = Vec::new();
        while out.len() < 12 {
            let f = rng.uniform(0.5, 4.0);
            let theta = rng.uniform(0.0, std::f64::consts::TAU);
            let (s, c) = theta.sin_cos();
            let sh = rng.uniform(-1.0, 1.0);
            let m = [c * f, (sh * c - s) * f, s * f, (sh * s + c) * f];
            let m = Transform::new(m[0], m[1], m[2], m[3]);
            let px = rng.uniform(3.0, 12.0);
            let path = random_path(rng, px / f, [0.0, 0.0]);
            let rule = if rng.below(2) == 0 {
                FillRule::NonZero
            } else {
                FillRule::EvenOdd
            };
            let norm = (m.m00 * m.m00 + m.m01 * m.m01 + m.m10 * m.m10 + m.m11 * m.m11).sqrt();
            let t = [rng.unit(), rng.unit()];
            let Ok(flat) = flatten(&path, rule, level_for(norm)) else {
                continue;
            };
            let Ok(placed) = place(&flat, m, t) else {
                continue;
            };
            let Ok(prepared) = spinext_core::prepare(&spinext_core::Fill {
                path,
                rule,
                transform: m,
            }) else {
                continue;
            };
            out.push((
                Case {
                    name: String::new(),
                    flat,
                    placed,
                },
                prepared,
            ));
        }
        out
    }

    /// Three frames on 61 × 50, each of twelve fills: R19, CPU-made R19b
    /// and flat in turn; every frame equal to `cpu`'s at tile sizes 4, 8
    /// and 16 by `render`, then rendered in place and left in flight
    /// while the next frame's fills are uploaded and queued and half of
    /// the paths held, some named by queued fills, are released; the
    /// last in-place frame's pixels equal `cpu`'s.
    fn mixed(stages: Stages) {
        let what = format!("{stages:?}");
        let size = SurfaceSize::new(61, 50);
        let mut r = renderer(stages);
        let mut cpu = CpuRenderer::new();
        let mut rng = Rng::new(0x017_4002);
        let mut held: Vec<(FlatId, FlatId)> = Vec::new();
        let mut in_flight = Vec::new();
        let mut last: Option<(Vec<u8>, Vec<RasterId>, Vec<RasterId>)> = None;
        for frame_no in 0..3 {
            let mut frame = Frame::new(size, Color::new(20, 30, 40, 255));
            frame.damage = vec![Rect::of_surface(size)];
            let (mut ours, mut theirs) = (Vec::new(), Vec::new());
            for (k, (c, fill)) in seeded_frame_fills(&mut rng).iter().enumerate() {
                let (a, b) = match k % 3 {
                    0 => (
                        r.rasterize(fill).expect("valid"),
                        cpu.rasterize(fill).expect("valid"),
                    ),
                    1 => {
                        let pf = transform_flat(&c.flat, &c.placed);
                        (
                            r.rasterize(&pf).expect("valid"),
                            cpu.rasterize(&pf).expect("valid"),
                        )
                    }
                    _ => {
                        let fa = r.upload_flat(&c.flat).expect("valid");
                        let fb = cpu.upload_flat(&c.flat).expect("valid");
                        held.push((fa, fb));
                        (
                            r.rasterize_placed(fa, &c.placed).expect("valid"),
                            cpu.rasterize_placed(fb, &c.placed).expect("valid"),
                        )
                    }
                };
                ours.push(a);
                theirs.push(b);
                frame.instances.push(Instance {
                    raster: RasterId(k as u32),
                    dx: rng.range(0, 50) as i32,
                    dy: rng.range(0, 40) as i32,
                    color: Color::new(90, 40, 20, 200),
                    opacity: 200,
                    clip: Rect::of_surface(size),
                    group: 0,
                });
            }
            let with = |ids: &[RasterId]| {
                let mut f = frame.clone();
                for inst in &mut f.instances {
                    inst.raster = ids[inst.raster.0 as usize];
                }
                f
            };
            // Released after this frame's fills were queued: the queued
            // flat fills of these paths must still read them.
            let keep = held.split_off(held.len() / 2);
            for (fa, fb) in held {
                r.release_flat(fa).expect("held");
                cpu.release_flat(fb).expect("held");
            }
            held = keep;
            let mut want = Target::new(size);
            cpu.render(&with(&theirs), TileSize::T16, &mut want)
                .expect("renders");
            for tile in TileSize::ALL {
                let mut got = Target::new(size);
                let mut want_t = Target::new(size);
                r.render(&with(&ours), tile, &mut got).expect("renders");
                cpu.render(&with(&theirs), tile, &mut want_t)
                    .expect("renders");
                assert!(
                    got.as_bytes() == want_t.as_bytes(),
                    "{what} frame {frame_no} T{}: differs from cpu's",
                    tile.pixels()
                );
            }
            // Left in flight while the next frame's paths are released and
            // its fills uploaded and queued.
            in_flight.push(
                r.render_in_place(&with(&ours), TileSize::T16, &[Rect::of_surface(size)])
                    .expect("renders"),
            );
            if let Some((_, a, b)) = last.take() {
                for (x, y) in a.into_iter().zip(b) {
                    r.release(x).expect("held");
                    cpu.release(y).expect("held");
                }
            }
            last = Some((want.as_bytes().to_vec(), ours, theirs));
        }
        let token = in_flight.pop().expect("three frames");
        token.wait();
        let (want, _, _) = last.expect("three frames");
        assert!(
            token.pixels() == want,
            "{what}: the last in-place frame differs"
        );
    }

    fn errors() {
        let mut r = renderer(Stages::All);
        for (case, f) in &invalid_flats() {
            assert_eq!(
                r.upload_flat(f).err(),
                Some(Error::InvalidFlatPath),
                "{case}"
            );
        }
        let good = by_hand_cases().swap_remove(0);
        let g = r.upload_flat(&good.flat).expect("valid");
        for (case, f, p) in &out_of_range_pairs() {
            let id = r.upload_flat(f).unwrap_or_else(|e| panic!("{case}: {e:?}"));
            let queued = r.queued_fills();
            assert_eq!(
                r.rasterize_placed(id, p).err(),
                Some(Error::PlacedOutOfRange),
                "{case}"
            );
            assert_eq!(
                r.rasterize_placed_all(&[(g, good.placed), (id, *p)]).err(),
                Some(Error::PlacedOutOfRange),
                "{case} after a good pair"
            );
            assert_eq!(
                r.queued_fills(),
                queued,
                "{case}: a failed call queued a fill"
            );
        }
        let raster = r.rasterize_placed(g, &good.placed).expect("valid");
        r.release_flat(g).expect("held");
        for (what, got) in [
            (
                "rasterize_placed",
                r.rasterize_placed(g, &good.placed).err(),
            ),
            (
                "rasterize_placed_all",
                r.rasterize_placed_all(&[(g, good.placed)]).err(),
            ),
            ("release_flat", r.release_flat(g).err()),
            ("flat_bytes", r.flat_bytes(g).err()),
        ] {
            assert_eq!(got, Some(Error::UnknownFlat(g)), "{what} after release");
        }
        let never = FlatId(u32::MAX - 7);
        assert_eq!(
            r.rasterize_placed(never, &UNIT).err(),
            Some(Error::UnknownFlat(never)),
            "a handle never issued"
        );
        let again = r.upload_flat(&good.flat).expect("valid");
        assert_ne!(again, g, "a released handle was issued again");
        assert!(
            r.raster_value(raster).expect("held") == reference_value(&good.flat, &good.placed),
            "the raster outlives its path"
        );
    }

    fn no_wait() {
        let size = SurfaceSize::new(61, 50);
        let mut r = renderer(Stages::All);
        let cases = seeded_cases(0x017_4003, 20);
        let mut frame = Frame::new(size, Color::new(0, 0, 0, 255));
        frame.damage = vec![Rect::of_surface(size)];
        let ids: Vec<FlatId> = cases
            .iter()
            .map(|c| r.upload_flat(&c.flat).expect("valid"))
            .collect();
        for (c, &f) in cases.iter().zip(&ids).take(8) {
            let id = r.rasterize_placed(f, &c.placed).expect("valid");
            frame.instances.push(Instance {
                raster: id,
                dx: 30,
                dy: 25,
                color: Color::new(90, 40, 20, 200),
                opacity: 255,
                clip: Rect::of_surface(size),
                group: 0,
            });
        }
        let token = r
            .render_in_place(&frame, TileSize::T16, &[Rect::of_surface(size)])
            .expect("renders");
        // Fills queued on paths that are then released.
        let queued_ids: Vec<RasterId> = cases
            .iter()
            .zip(&ids)
            .skip(8)
            .map(|(c, &f)| r.rasterize_placed(f, &c.placed).expect("valid"))
            .collect();
        let queued = r.queued_fills();
        let log = r.flush_log();
        let start = tally();
        for c in &cases {
            r.upload_flat(&c.flat).expect("valid");
        }
        for &f in &ids {
            r.release_flat(f).expect("held");
        }
        let t = tally().since(start);
        assert_eq!(t.waits, 0, "upload and release waited");
        assert_eq!(t.encoders, 0, "upload and release encoded");
        assert_eq!(t.bytes_read, 0, "upload and release read back");
        assert_eq!(r.queued_fills(), queued, "upload or release flushed");
        assert_eq!(r.flush_log(), log, "upload or release flushed");
        for id in queued_ids {
            assert_eq!(
                r.ready_at(id),
                Ok(None),
                "upload or release committed a queued fill"
            );
        }
        token.wait();
    }

    /// A closed polygon of `n` points on a circle of radius `radius`
    /// subpixels about `centre`.
    fn circle(n: usize, radius: f64, centre: [i32; 2]) -> FlatPath {
        let points = (0..n)
            .map(|i| {
                let a = std::f64::consts::TAU * i as f64 / n as f64;
                [
                    centre[0] + (radius * a.cos()).round() as i32,
                    centre[1] + (radius * a.sin()).round() as i32,
                ]
            })
            .collect();
        flat_of(points, vec![n as u32])
    }

    /// The arena words of `f`: 2n + its kept subpaths.
    fn words_of(f: &FlatPath) -> u64 {
        let fig = spinext_core::flat::validate_flat(f).expect("valid");
        2 * u64::from(fig.segments) + u64::from(fig.subpaths)
    }

    /// Asserts the arena log's counts against what was uploaded and
    /// released, before any compaction.
    fn assert_counts(what: &str, log: ArenaLog, appended: u64, released: u64) {
        assert_eq!(log.end, appended, "{what}: end");
        assert_eq!(log.live, appended - released, "{what}: live");
        assert_eq!(log.holes, released, "{what}: holes");
        assert!(log.words >= log.end, "{what}: capacity {log:?}");
    }

    fn arena() {
        let size = SurfaceSize::new(61, 50);
        let mut r = renderer(Stages::All);
        let mut frame = Frame::new(size, Color::new(0, 0, 0, 255));
        frame.damage = vec![Rect::of_surface(size)];
        let damage = [Rect::of_surface(size)];
        let log0 = r.arena_log();
        assert_eq!(
            (
                log0.end,
                log0.live,
                log0.holes,
                log0.growths,
                log0.compactions
            ),
            (0, 0, 0, 0, 0),
            "a new renderer's arena"
        );
        let make = |k: usize| circle(256 + 64 * (k % 13), 200.0 + (k % 37) as f64 * 9.0, [0, 0]);
        let mut want: Vec<(RasterId, FlatPath)> = Vec::new();
        let mut tokens = Vec::new();
        let (mut appended, mut released) = (0u64, 0u64);
        let mut held: Vec<(FlatId, usize)> = Vec::new();
        let upload = |r: &mut MetalRenderer, k: usize, appended: &mut u64| {
            let f = make(k);
            *appended += words_of(&f);
            (r.upload_flat(&f).expect("valid"), k)
        };
        for k in 0..400 {
            held.push(upload(&mut r, k, &mut appended));
        }
        // Fills on every tenth path, rendered in place and left in flight.
        for &(id, k) in held.iter().filter(|(_, k)| k % 10 == 0) {
            want.push((r.rasterize_placed(id, &UNIT).expect("valid"), make(k)));
        }
        tokens.push(
            r.render_in_place(&frame, TileSize::T16, &damage)
                .expect("renders"),
        );
        // Fills queued on paths then released before any flush.
        for &(id, k) in held.iter().filter(|(_, k)| k % 10 == 3) {
            want.push((r.rasterize_placed(id, &UNIT).expect("valid"), make(k)));
            r.release_flat(id).expect("held");
            released += words_of(&make(k));
        }
        held.retain(|(_, k)| k % 10 != 3);
        assert_counts(
            "after the first releases",
            r.arena_log(),
            appended,
            released,
        );
        // Uploads until the arena grows, the frame in flight and the fills
        // on released paths queued.
        let growths = r.arena_log().growths;
        let mut k = 400;
        while r.arena_log().growths == growths && appended < 1 << 24 {
            held.push(upload(&mut r, k, &mut appended));
            k += 1;
        }
        let grown = r.arena_log();
        assert!(
            grown.growths > growths,
            "no growth in {appended} words: {grown:?}"
        );
        assert_counts("after growth", grown, appended, released);
        for &(id, k) in held.iter().filter(|(_, k)| k % 50 == 1) {
            want.push((r.rasterize_placed(id, &UNIT).expect("valid"), make(k)));
        }
        // Nine paths in ten released, queued ones included, so that the
        // holes exceed the live words; the next flush compacts, with the
        // first frame possibly still in flight.
        let mut kept = Vec::new();
        for (n, &(id, k)) in held.iter().enumerate() {
            if n % 10 == 7 {
                kept.push((id, k));
            } else {
                r.release_flat(id).expect("held");
                released += words_of(&make(k));
            }
        }
        let before = r.arena_log();
        assert_counts("before compaction", before, appended, released);
        assert!(before.holes > before.live, "{before:?}");
        tokens.push(
            r.render_in_place(&frame, TileSize::T16, &damage)
                .expect("renders"),
        );
        let after = r.arena_log();
        assert_eq!(
            after.compactions,
            before.compactions + 1,
            "the flush did not compact: {after:?}"
        );
        assert_eq!(after.live, before.live, "compaction: live");
        assert!(after.end < before.end, "compaction: {after:?}");
        // The kept paths and new ones after compaction.
        for &(id, k) in kept.iter().step_by(3) {
            want.push((r.rasterize_placed(id, &UNIT).expect("valid"), make(k)));
        }
        for j in 0..40 {
            let (id, k) = upload(&mut r, k + j, &mut appended);
            want.push((r.rasterize_placed(id, &UNIT).expect("valid"), make(k)));
        }
        for (id, f) in &want {
            let got = r.raster_value(*id).expect("held");
            assert!(
                got == reference_value(f, &UNIT),
                "arena: a flat fill differs"
            );
        }
        for t in tokens {
            t.wait();
        }
        assert_no_overflow("arena", &mut r);
    }

    fn fallback() {
        let mut r = renderer(Stages::All);
        // P > 1,000 and the actual pieces too: about 2,750.
        r.force_piece_capacity(1000);
        let big = circle(2000, 3000.0, [0, 0]);
        let small = [
            flat_of(vec![[0, 0], [10, 0], [10, 10], [0, 10]], vec![4]),
            flat_of(vec![[0, 0], [64, 0], [0, 64]], vec![3]),
            circle(64, 100.0, [40, 40]),
        ];
        let b = r.upload_flat(&big).expect("valid");
        let id = r.rasterize_placed(b, &UNIT).expect("valid");
        r.flush();
        let log = r.flush_log();
        assert_eq!(
            (
                log.fills,
                log.chunked_fills,
                log.flat_fills,
                log.flat_chains
            ),
            (1, 1, 0, 0),
            "alone: the fallback counts in fills and chunked_fills only: {log:?}"
        );
        let got = r.raster_value(id).expect("held");
        assert!(got == reference_value(&big, &UNIT), "alone: differs");
        let mut pairs: Vec<(FlatId, Placed)> = small
            .iter()
            .map(|f| (r.upload_flat(f).expect("valid"), UNIT))
            .collect();
        pairs.insert(1, (b, UNIT));
        let ids = r.rasterize_placed_all(&pairs).expect("valid");
        r.flush();
        let log = r.flush_log();
        assert_eq!(
            (
                log.fills,
                log.chunked_fills,
                log.flat_fills,
                log.flat_chains
            ),
            (4, 1, 3, 1),
            "between small ones: the flat queue's three fills in one flat chain: {log:?}"
        );
        let mut refs: Vec<&FlatPath> = small.iter().collect();
        refs.insert(1, &big);
        for (k, (id, f)) in ids.into_iter().zip(refs).enumerate() {
            let got = r.raster_value(id).expect("held");
            assert!(
                got == reference_value(f, &UNIT),
                "fill {k} of the batch differs"
            );
        }
        assert_no_overflow("fallback", &mut r);
    }

    /// One fill of `f` under [`UNIT`] on a renderer whose piece capacity
    /// is forced to `capacity`; the flush's log, the value checked
    /// against `cpu`'s.
    fn one_fill_at_capacity(
        f: &FlatPath,
        capacity: u32,
    ) -> spinext_metal::renderer::testing::FlushLog {
        let mut r = renderer(Stages::All);
        r.force_piece_capacity(capacity);
        let id = r.upload_flat(f).expect("valid");
        let raster = r.rasterize_placed(id, &UNIT).expect("valid");
        r.flush();
        let log = r.flush_log();
        let got = r.raster_value(raster).expect("held");
        assert!(
            got == reference_value(f, &UNIT),
            "capacity {capacity}: differs"
        );
        assert_no_overflow("threshold", &mut r);
        log
    }

    fn fallback_threshold() {
        // A by-hand shape whose P under UNIT is well above 1.
        let f = circle(64, 100.0, [40, 40]);
        let fig = spinext_core::flat::validate_flat(&f).expect("valid");
        let p = spinext_core::flat::piece_bound(&fig, UNIT.a);
        assert!(p > 16, "P {p}");
        let p = u32::try_from(p).expect("small");
        // P equal to the capacity: the flat queue, one flat chain.
        let log = one_fill_at_capacity(&f, p);
        assert_eq!(
            (
                log.fills,
                log.flat_fills,
                log.flat_chains,
                log.chunked_fills
            ),
            (1, 1, 1, 0),
            "P = capacity {p}: {log:?}"
        );
        // P one past the capacity: the CPU fallback, a prepared fill.
        let log = one_fill_at_capacity(&f, p - 1);
        assert_eq!(
            (log.fills, log.flat_fills, log.flat_chains),
            (1, 0, 0),
            "P = capacity {} + 1: {log:?}",
            p - 1
        );
        assert_eq!(
            log.chunked_fills + (log.chains - log.flat_chains),
            1,
            "P = capacity + 1: chunked or in one prepared chain: {log:?}"
        );
    }

    /// The pieces' bound of a prepared fill: per segment not horizontal,
    /// the pixel lines it crosses plus one.
    fn prepared_bound(fill: &PreparedFill) -> u64 {
        let crossed = |a: i32, b: i32| {
            let (lo, hi) = (i64::from(a.min(b)), i64::from(a.max(b)));
            ((hi - 1).div_euclid(32) - lo.div_euclid(32)).max(0) as u64
        };
        fill.segments
            .iter()
            .filter(|s| s.y0 != s.y1)
            .map(|s| crossed(s.y0, s.y1) + crossed(s.x0, s.x1) + 1)
            .sum()
    }

    /// The chains a queue of fills with these piece bounds is cut into,
    /// in order, when a chain closes before the fill that would take its
    /// Σ bound past `capacity` (every bound at most `capacity`).
    fn greedy_chains(bounds: &[u64], capacity: u64) -> u32 {
        let (mut chains, mut sum) = (0u32, 0u64);
        for &p in bounds {
            if chains == 0 || sum + p > capacity {
                chains += 1;
                sum = 0;
            }
            sum += p;
        }
        chains
    }

    fn mixed_chains() {
        let mut rng = Rng::new(0x017_4005);
        let mut fills = Vec::new();
        for _ in 0..4 {
            fills.extend(seeded_frame_fills(&mut rng));
        }
        let p_of = |c: &Case| {
            let fig = spinext_core::flat::validate_flat(&c.flat).expect("valid");
            spinext_core::flat::piece_bound(&fig, c.placed.a)
        };
        // A capacity no fill exceeds, so that the flush cuts each queue
        // into several chains and chunks nothing.
        let capacity = fills
            .iter()
            .map(|(c, p)| p_of(c).max(prepared_bound(p)))
            .max()
            .expect("fills");
        // The flat queue holds the even-indexed fills, the prepared queue
        // the odd ones; each is cut by `plan_flush`'s rule (design/017
        // "Count"): a chain closes when the next fill would take its Σ
        // bound past the capacity, or its key widths past 45 bits.
        let flat_bounds: Vec<u64> = fills.iter().step_by(2).map(|(c, _)| p_of(c)).collect();
        let prepared_bounds: Vec<u64> = fills
            .iter()
            .skip(1)
            .step_by(2)
            .map(|(_, p)| prepared_bound(p))
            .collect();
        // The widths' cut cannot fire here: under 2^10 fills, rows and
        // columns per chain take at most 30 bits.
        let largest_box = fills
            .iter()
            .map(|(c, _)| {
                let fig = spinext_core::flat::validate_flat(&c.flat).expect("valid");
                let b = spinext_core::flat::validate_placed(&fig, &c.placed).expect("valid");
                b.rows.max(b.columns)
            })
            .max()
            .expect("fills");
        assert!(
            largest_box < 1 << 10 && fills.len() < 1 << 10,
            "the widths' cut could fire"
        );
        let mut r = renderer(Stages::All);
        r.force_piece_capacity(u32::try_from(capacity).expect("small fills"));
        let mut ours = Vec::new();
        for (k, (c, p)) in fills.iter().enumerate() {
            let id = if k % 2 == 0 {
                let f = r.upload_flat(&c.flat).expect("valid");
                r.rasterize_placed(f, &c.placed).expect("valid")
            } else {
                r.rasterize(p).expect("valid")
            };
            ours.push(id);
        }
        r.flush();
        let log = r.flush_log();
        let flat_fills = fills.len().div_ceil(2) as u32;
        assert_eq!(log.flat_fills, flat_fills, "{log:?}");
        assert_eq!(log.fills as usize, fills.len(), "{log:?}");
        assert_eq!(log.chunked_fills, 0, "{log:?}");
        let flat_chains = greedy_chains(&flat_bounds, capacity);
        let prepared_chains = greedy_chains(&prepared_bounds, capacity);
        assert!(flat_chains >= 2, "the flat queue fits one chain");
        assert_eq!(
            log.flat_chains, flat_chains,
            "flat chains cut by Σ P at {capacity}: {log:?}"
        );
        assert_eq!(
            log.chains,
            flat_chains + prepared_chains,
            "chains of both queues at {capacity}: {log:?}"
        );
        for (k, ((c, p), id)) in fills.iter().zip(ours).enumerate() {
            let got = r.raster_value(id).expect("held");
            let want = if k % 2 == 0 {
                reference_value(&c.flat, &c.placed)
            } else {
                let mut cpu = CpuRenderer::new();
                let id = cpu.rasterize(p).expect("valid");
                cpu.raster_value(id).expect("held")
            };
            assert!(got == want, "fill {k} differs");
        }
        assert_no_overflow("mixed chains", &mut r);
    }

    fn corpus() {
        let require =
            std::env::var(spinext_testkit::conformance::REQUIRE_CORPUS_VAR).is_ok_and(|v| v == "1");
        let scenes = match spinext_testkit::flat::corpus_scenes() {
            None => {
                assert!(!require, "the corpus is absent");
                println!("flat_renderer/corpus: the corpus is absent; nothing compared");
                return;
            }
            Some(s) => s.expect("the corpus loads"),
        };
        let mut r = renderer(Stages::All);
        let mut compared = 0usize;
        for scene in &scenes {
            let Content::Scene(desc) = &scene.content else {
                continue;
            };
            let mut cases = Vec::new();
            for fill in desc.fills.values() {
                let m = fill.transform;
                let Ok(flat) = flatten(&fill.path, fill.rule, second_level(m)) else {
                    continue;
                };
                let Ok(placed) = place(&flat, m, [0.0, 0.0]) else {
                    continue;
                };
                cases.push(Case {
                    name: scene.name.clone(),
                    flat,
                    placed,
                });
            }
            compared += cases.len();
            check_one_by_one("corpus", &mut r, &cases);
        }
        assert!(compared > 1000, "only {compared} corpus fills compared");
        assert_no_overflow("corpus", &mut r);
    }
}
