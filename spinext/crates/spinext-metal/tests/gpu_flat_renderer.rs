// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017 step g1-t, `metal` through `FlatRenderer` (g4, and the
//! overflow counter of g3), as cases of the GPU harness (`harness`,
//! described in `gpu.rs`): each in a child process under API and shader
//! validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing. Every test is ignored until step g4 implements the
//! trait for `metal` (`#[ignore = "g4"]`).
//!
//! - `flat_renderer/values_{composite,sort,place,all}`: by-hand and
//!   seeded flat fills at each `Stages`, raster values equal to `cpu`'s
//!   `rasterize` of `transform_flat`, one at a time and through
//!   `rasterize_placed_all` with zero-segment fills between others; at
//!   `Stages::All` the last flush reports no bound overflow.
//! - `flat_renderer/mixed_{composite,sort,place,all}`: frames mixing R19,
//!   CPU-made R19b and flat fills, equal to `cpu`'s at tile sizes 4, 8
//!   and 16, across releases of paths and rasters, rendered in place
//!   with frames in flight.
//! - `flat_renderer/errors`: the trait's errors, as `cpu`'s and `simd`'s
//!   (`spinext-simd/tests/flat_renderer.rs`), and a failed
//!   `rasterize_placed_all` queues nothing.
//! - `flat_renderer/no_wait`: `upload_flat` and `release_flat` with a
//!   render in flight and fills queued count no wait, encode nothing and
//!   read nothing back (the thread's `Tally`), and queue nothing.
//! - `flat_renderer/arena`: uploads past any small arena, releases past
//!   half of it with fills queued on released paths and renders in
//!   flight, more uploads, then every queued and new flat fill equal to
//!   `cpu`'s.
//! - `flat_renderer/fallback`: a flat fill whose piece bound P passes
//!   2^21 (720,000 segments), alone and between small ones, equal to
//!   `cpu`'s.
//! - `flat_renderer/corpus`: every corpus fill flattened and placed as
//!   the corpus's R19b adapter does (level `second_level` of its
//!   transform, t = 0), equal to `cpu`'s, and no bound overflow; skipped
//!   when the corpus is absent unless `SPINEXT_REQUIRE_CORPUS=1`.
//!
//! Not written here, because design/017 leaves their names open: the GPU
//! stage against the model (the model's functions in `model/flat.rs` and
//! the stage's `testing` hooks are not named); a chain forced past its
//! reserve and its report at the first render after completion, by move
//! frames and at drop (no hook forces a flat chain's reserve below its
//! true count: `force_piece_capacity` moves fills to the CPU fallback
//! instead); confirming that compaction and growth happened (`arena`
//! checks the values only); Tiger and Paris (their loader is private to
//! `spinext-timing`). design/017 places the overflow tests in
//! `gpu_bounded_loops.rs`, an existing file this step may not edit.
//!
//! Each test's comment names the mutation it is meant to catch.

mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, SMALL, run_in_child};

const MIN: u64 = 60;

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

/// Flat fills' raster values equal `cpu`'s with only segment and
/// composite on the GPU.
///
/// Mutations caught: below `Stages::All`, `rasterize_placed` queueing the
/// fill for the GPU instead of `transform_flat` and `add_on_cpu`.
#[test]
#[ignore = "g4"]
fn values_at_composite() {
    run_in_child("flat_renderer/values_composite", VALUES);
}

/// As [`values_at_composite`], sort on the GPU too.
#[test]
#[ignore = "g4"]
fn values_at_sort() {
    run_in_child("flat_renderer/values_sort", VALUES);
}

/// As [`values_at_composite`], place on the GPU too.
#[test]
#[ignore = "g4"]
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
/// before another wins its segments); the padding dropped; the overflow
/// counter counting a chain that did not clamp.
#[test]
#[ignore = "g4"]
fn values_at_all() {
    run_in_child("flat_renderer/values_all", VALUES);
}

/// Mixed frames equal `cpu`'s with only segment and composite on the GPU.
///
/// Mutations caught: as [`values_at_composite`], seen in whole frames.
#[test]
#[ignore = "g4"]
fn mixed_at_composite() {
    run_in_child("flat_renderer/mixed_composite", MIXED);
}

/// As [`mixed_at_composite`], sort on the GPU too.
#[test]
#[ignore = "g4"]
fn mixed_at_sort() {
    run_in_child("flat_renderer/mixed_sort", MIXED);
}

/// As [`mixed_at_composite`], place on the GPU too.
#[test]
#[ignore = "g4"]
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
#[ignore = "g4"]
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
#[ignore = "g4"]
fn errors() {
    run_in_child("flat_renderer/errors", SMALL);
}

/// No wait, no encoder and no read at upload or release.
///
/// Mutations caught: `upload_flat` waiting for the frames in flight
/// before writing the arena; `release_flat` flushing the queue.
#[test]
#[ignore = "g4"]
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
#[ignore = "g4"]
fn arena_growth_and_compaction() {
    run_in_child("flat_renderer/arena", ARENA);
}

/// A flat fill over the piece capacity takes the CPU fallback.
///
/// Mutations caught: the fallback skipped (the fill's chain clamps and
/// draws a wrong raster, or the bound overflows); the fallback reading
/// the path from a released or moved place.
#[test]
#[ignore = "g4"]
fn piece_capacity_fallback() {
    run_in_child("flat_renderer/fallback", FALLBACK);
}

/// The corpus's flat fills equal `cpu`'s, with no bound overflow.
///
/// Mutations caught: as [`values_at_all`], on the corpus's paths; P
/// without its 3n term (a chain clamps: values differ or an overflow is
/// counted).
#[test]
#[ignore = "g4"]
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
    use spinext_metal::renderer::testing::{Hooks, Stages};
    use spinext_testkit::flat::{
        generated_inputs, level_for, random_path, second_level, square_9_10,
    };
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
            Some(("flat_renderer/values", s)) => values(stage(s)),
            Some(("flat_renderer/mixed", s)) => mixed(stage(s)),
            _ => match case {
                "flat_renderer/errors" => errors(),
                "flat_renderer/no_wait" => no_wait(),
                "flat_renderer/arena" => arena(),
                "flat_renderer/fallback" => fallback(),
                "flat_renderer/corpus" => corpus(),
                _ => panic!("unknown GPU case {case}"),
            },
        });
        println!("{PASSED}: {case}");
    }

    fn renderer(stages: Stages) -> MetalRenderer {
        MetalRenderer::with_stages(stages).expect("a Metal device")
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

    /// The bound overflows of the last flush, after a `flush()`.
    fn assert_no_overflow(what: &str, r: &mut MetalRenderer) {
        r.flush();
        let n = r.flush_log().bound_overflows;
        assert_eq!(n, 0, "{what}: {n} bound overflows");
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
        for (c, &f) in cases.iter().zip(&ids).skip(8) {
            r.rasterize_placed(f, &c.placed).expect("valid");
        }
        let queued = r.queued_fills();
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

    fn arena() {
        let size = SurfaceSize::new(61, 50);
        let mut r = renderer(Stages::All);
        let mut frame = Frame::new(size, Color::new(0, 0, 0, 255));
        frame.damage = vec![Rect::of_surface(size)];
        let mut want: Vec<(RasterId, FlatPath)> = Vec::new();
        let mut tokens = Vec::new();
        let make = |k: usize| circle(256 + 64 * (k % 13), 200.0 + (k % 37) as f64 * 9.0, [0, 0]);
        // About 2 M stored points: past any small arena.
        let first: Vec<(FlatId, FlatPath)> = (0..4000)
            .map(|k| {
                let f = make(k);
                (r.upload_flat(&f).expect("valid"), f)
            })
            .collect();
        // Queue fills on every tenth path, render in place unwaited, then
        // release nine paths in ten, those queued included.
        for (k, (id, f)) in first.iter().enumerate() {
            if k % 10 == 0 {
                want.push((r.rasterize_placed(*id, &UNIT).expect("valid"), f.clone()));
            }
        }
        tokens.push(
            r.render_in_place(&frame, TileSize::T16, &[Rect::of_surface(size)])
                .expect("renders"),
        );
        for (k, (id, f)) in first.iter().enumerate() {
            if k % 10 == 3 {
                want.push((r.rasterize_placed(*id, &UNIT).expect("valid"), f.clone()));
            }
        }
        for (k, (id, _)) in first.iter().enumerate() {
            if k % 10 != 7 {
                r.release_flat(*id).expect("held");
            }
        }
        // More uploads while that frame is in flight; then the live paths
        // and the new ones rasterized, with another frame in flight.
        let second: Vec<(FlatId, FlatPath)> = (0..4000)
            .map(|k| {
                let f = make(k + 5);
                (r.upload_flat(&f).expect("valid"), f)
            })
            .collect();
        tokens.push(
            r.render_in_place(&frame, TileSize::T16, &[Rect::of_surface(size)])
                .expect("renders"),
        );
        for (k, (id, f)) in first.iter().enumerate() {
            if k % 10 == 7 && k % 20 == 7 {
                want.push((r.rasterize_placed(*id, &UNIT).expect("valid"), f.clone()));
            }
        }
        for (k, (id, f)) in second.iter().enumerate() {
            if k % 8 == 0 {
                want.push((r.rasterize_placed(*id, &UNIT).expect("valid"), f.clone()));
            }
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
        // P = ⌈...⌉ + ⌈n/16⌉ + 3n > 2^21 for n = 720,000.
        let big = circle(720_000, 30_000.0, [0, 0]);
        let small: Vec<Case> = seeded_cases(0x017_4004, 4);
        let b = r.upload_flat(&big).expect("valid");
        let id = r.rasterize_placed(b, &UNIT).expect("valid");
        let got = r.raster_value(id).expect("held");
        assert!(got == reference_value(&big, &UNIT), "alone: differs");
        let mut pairs = Vec::new();
        for c in small.iter().take(3) {
            pairs.push((r.upload_flat(&c.flat).expect("valid"), c.placed));
        }
        pairs.insert(1, (b, UNIT));
        let ids = r.rasterize_placed_all(&pairs).expect("valid");
        let mut refs: Vec<(&FlatPath, &Placed)> =
            small.iter().take(3).map(|c| (&c.flat, &c.placed)).collect();
        refs.insert(1, (&big, &UNIT));
        for (k, (id, (f, p))) in ids.into_iter().zip(refs).enumerate() {
            let got = r.raster_value(id).expect("held");
            assert!(
                got == reference_value(f, p),
                "fill {k} of the batch differs"
            );
        }
        assert_no_overflow("fallback", &mut r);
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
