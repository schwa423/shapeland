// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017 step g1-t, `cpu` and `simd` through `FlatRenderer` (g1):
//! `simd` at 1, 2 and all threads equals `cpu`, and both equal `cpu`'s
//! `rasterize` of `transform_flat`, in raster values and in frames; the
//! trait's errors on both ("The API", "Testing plan" items "By hand" and
//! "Seeded equality").
//!
//! Every test is ignored until step g1 implements the trait for `cpu`
//! and `simd` (`#[ignore = "g1"]`).
//!
//! g1-t's first pass. design/017 moves these cases into testkit
//! `flat_renderer.rs` (`check_flat_*`, in `conformance`'s `Report`
//! form); they stay here until the `Check` those reports carry is
//! settled. `metal`'s copy is in `spinext-metal/tests/gpu_flat_renderer.rs`.
//!
//! Each test's comment names the mutation it is meant to catch.

use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Color, Error, FillRule, FlatPath, Frame, Instance, Path, Placed, RasterId, RasterValue, Rect,
    Renderer, SurfaceSize, Target, TileSize, Transform, flatten, place, transform_flat,
};
use spinext_cpu::CpuRenderer;
use spinext_simd::SimdRenderer;
use spinext_testkit::flat::{generated_inputs, square_9_10};
use spinext_testkit::rng::Rng;

/// 2^20 (R7, R20).
const LIMIT: i32 = 1 << 20;

/// k (R19b G5).
const K: u32 = 39;

/// A = 2^k·I, C = 0: each vertex is its stored point.
const UNIT: Placed = Placed {
    a: [1 << K, 0, 0, 1 << K],
    c: [0, 0],
};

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

/// Every placement of design/016's generated inputs that `flatten` and
/// `place` accept.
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

/// The by-hand cases of design/017's testing plan that a renderer
/// accepts: example 9.10's square at t = (0.25, 0) and (1/64, 0); the
/// empty path; one `MoveTo`; a single-vertex subpath between two others;
/// a zero-length segment; an all-horizontal fill; segments of 8 and 9
/// cells, at a cell boundary and half a cell off it; a vertical segment
/// of 2^20 subpixels.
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
    let mut paths: Vec<(&str, Path)> = vec![("empty", Path::new())];
    let mut p = Path::new();
    p.move_to(3.0, 4.0);
    paths.push(("one MoveTo", p));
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

/// Pairs that fail `validate_placed`: a corner vertex one past 2^20; a
/// box corner past it though no vertex is; G6 one past.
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

/// The renderers compared with `cpu`: `cpu` itself and `simd` at 1, 2 and
/// all threads.
fn renderers() -> Vec<(String, Box<dyn FlatRenderer>)> {
    let all = SimdRenderer::new();
    vec![
        ("cpu".to_owned(), Box::new(CpuRenderer::new())),
        (
            "simd 1 thread".to_owned(),
            Box::new(SimdRenderer::with_threads(1)),
        ),
        (
            "simd 2 threads".to_owned(),
            Box::new(SimdRenderer::with_threads(2)),
        ),
        (format!("simd {} threads", all.threads()), Box::new(all)),
    ]
}

/// `cpu`'s raster value of `transform_flat(flat, placed)`, the reference
/// of every flat fill (the trait's `rasterize_placed`).
fn reference_value(c: &Case) -> RasterValue {
    let mut cpu = CpuRenderer::new();
    let id = cpu
        .rasterize(&transform_flat(&c.flat, &c.placed))
        .unwrap_or_else(|e| panic!("{}: {e:?}", c.name));
    cpu.raster_value(id).expect("held")
}

/// Every case through `upload_flat` and `rasterize_placed`, on `cpu` and
/// on `simd` at each thread count, equals `cpu`'s `rasterize` of
/// `transform_flat`.
///
/// Mutations caught: `rasterize_placed` dropping the closing segment, or
/// keeping a single-vertex subpath (the by-hand subpath cases differ);
/// the store returning another upload's path (two uploads, values
/// swapped); `rasterize_placed` ignoring C (a fractional t differs).
#[test]
#[ignore = "g1"]
fn values_equal_cpu() {
    let mut cases = by_hand_cases();
    cases.extend(seeded_cases(0x017_1001, 120));
    assert!(cases.len() > 300, "{} cases", cases.len());
    let want: Vec<RasterValue> = cases.iter().map(reference_value).collect();
    for (name, mut r) in renderers() {
        let ids: Vec<FlatId> = cases
            .iter()
            .map(|c| {
                r.upload_flat(&c.flat)
                    .unwrap_or_else(|e| panic!("{name} {}: upload: {e:?}", c.name))
            })
            .collect();
        for (k, c) in cases.iter().enumerate() {
            let id = r
                .rasterize_placed(ids[k], &c.placed)
                .unwrap_or_else(|e| panic!("{name} {}: {e:?}", c.name));
            let got = r.raster_value(id).expect("held");
            assert!(
                got == want[k],
                "{name} {}: raster value differs from cpu's",
                c.name
            );
        }
    }
}

/// `rasterize_placed_all` of every pair, one path under several
/// placements included, equals one `rasterize_placed` per pair in order.
///
/// Mutations caught: the pairs rasterized out of order, or the first
/// placement of a path reused for its others.
#[test]
#[ignore = "g1"]
fn rasterize_placed_all_in_order() {
    let cases = seeded_cases(0x017_1002, 60);
    let want: Vec<RasterValue> = cases.iter().map(reference_value).collect();
    for (name, mut r) in renderers() {
        let pairs: Vec<(FlatId, Placed)> = cases
            .iter()
            .map(|c| (r.upload_flat(&c.flat).expect("valid"), c.placed))
            .collect();
        let ids = r
            .rasterize_placed_all(&pairs)
            .unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(ids.len(), pairs.len(), "{name}");
        for (k, id) in ids.into_iter().enumerate() {
            let got = r.raster_value(id).expect("held");
            assert!(got == want[k], "{name} {}: differs", cases[k].name);
        }
    }
}

/// The trait's errors on `cpu` and `simd`: each `InvalidFlatPath` case at
/// `upload_flat`; `PlacedOutOfRange` at `rasterize_placed` and
/// `rasterize_placed_all` (a bad pair after good ones); `UnknownFlat` for
/// a released handle and one never issued, at every method that takes a
/// handle; handles never reused; a raster made from a path still held
/// after the path's release.
///
/// Mutations caught: `upload_flat` without `validate_flat`;
/// `rasterize_placed` without `validate_placed`; `release_flat` keeping
/// the path; a released handle issued again; `release_flat` releasing
/// the rasters made from the path.
#[test]
#[ignore = "g1"]
fn errors_through_the_trait() {
    let invalid = invalid_flats();
    let bad_pairs = out_of_range_pairs();
    let good = by_hand_cases().swap_remove(0);
    for (name, mut r) in renderers() {
        for (case, f) in &invalid {
            assert_eq!(
                r.upload_flat(f).err(),
                Some(Error::InvalidFlatPath),
                "{name}: {case}"
            );
        }
        let g = r.upload_flat(&good.flat).expect("valid");
        for (case, f, p) in &bad_pairs {
            let id = r
                .upload_flat(f)
                .unwrap_or_else(|e| panic!("{name} {case}: {e:?}"));
            assert_eq!(
                r.rasterize_placed(id, p).err(),
                Some(Error::PlacedOutOfRange),
                "{name}: {case}"
            );
            assert_eq!(
                r.rasterize_placed_all(&[(g, good.placed), (id, *p)]).err(),
                Some(Error::PlacedOutOfRange),
                "{name}: {case} after a good pair"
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
            assert_eq!(
                got,
                Some(Error::UnknownFlat(g)),
                "{name}: {what} after release"
            );
        }
        let never = FlatId(u32::MAX - 7);
        assert_eq!(
            r.rasterize_placed(never, &UNIT).err(),
            Some(Error::UnknownFlat(never)),
            "{name}: a handle never issued"
        );
        let again = r.upload_flat(&good.flat).expect("valid");
        assert_ne!(again, g, "{name}: a released handle was issued again");
        assert!(
            r.raster_value(raster).expect("held") == reference_value(&good),
            "{name}: the raster outlives its path"
        );
    }
}

/// A seeded frame on 61 × 50 mixing fills prepared by R19 (`prepare`),
/// R19b on the CPU (`rasterize` of `transform_flat`) and flat fills
/// (`rasterize_placed`), renders on `simd` at each thread count as on
/// `cpu`, at tile sizes 4, 8 and 16, over three frames with flat paths
/// released and uploaded between them.
///
/// Mutations caught: a flat fill's raster differing from the CPU-made
/// R19b raster of the same placement (the frames differ); `release_flat`
/// of one path releasing another's raster (a later frame fails).
#[test]
#[ignore = "g1"]
fn mixed_frames_equal_cpu() {
    let size = SurfaceSize::new(61, 50);
    for (name, mut r) in renderers().into_iter().skip(1) {
        let mut cpu = CpuRenderer::new();
        let mut rng = Rng::new(0x017_1003);
        let mut held: Vec<(FlatId, FlatId)> = Vec::new();
        for frame_no in 0..3 {
            let mut frame = Frame::new(size, Color::new(20, 30, 40, 255));
            frame.damage = vec![Rect::of_surface(size)];
            let mut ours = Vec::new();
            let mut theirs = Vec::new();
            let cases = seeded_frame_fills(&mut rng);
            for (k, (c, fill)) in cases.iter().enumerate() {
                let (a, b): (RasterId, RasterId) = match k % 3 {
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
            for tile in TileSize::ALL {
                let mut got = Target::new(size);
                let mut want = Target::new(size);
                r.render(&with(&ours), tile, &mut got).expect("renders");
                cpu.render(&with(&theirs), tile, &mut want)
                    .expect("renders");
                assert!(
                    got.as_bytes() == want.as_bytes(),
                    "{name} frame {frame_no} T{}: differs from cpu's",
                    tile.pixels()
                );
            }
            // Release half of the paths held; the rasters stay.
            let keep = held.split_off(held.len() / 2);
            for (fa, fb) in held {
                r.release_flat(fa).expect("held");
                cpu.release_flat(fb).expect("held");
            }
            held = keep;
            for (a, b) in ours.into_iter().zip(theirs) {
                r.release(a).expect("held");
                cpu.release(b).expect("held");
            }
        }
    }
}

/// Twelve seeded fills for a mixed frame: each a flat path and placement
/// a few pixels across near the origin, and its R19 preparation.
fn seeded_frame_fills(rng: &mut Rng) -> Vec<(Case, spinext_core::PreparedFill)> {
    let mut out = Vec::new();
    while out.len() < 12 {
        let f = rng.uniform(0.5, 4.0);
        let theta = rng.uniform(0.0, std::f64::consts::TAU);
        let (s, c) = theta.sin_cos();
        let sh = rng.uniform(-1.0, 1.0);
        let m = [c * f, (sh * c - s) * f, s * f, (sh * s + c) * f];
        let m = Transform::new(m[0], m[1], m[2], m[3]);
        let px = rng.uniform(3.0, 12.0);
        let path = spinext_testkit::flat::random_path(rng, px / f, [0.0, 0.0]);
        let rule = if rng.below(2) == 0 {
            FillRule::NonZero
        } else {
            FillRule::EvenOdd
        };
        let norm = (m.m00 * m.m00 + m.m01 * m.m01 + m.m10 * m.m10 + m.m11 * m.m11).sqrt();
        let level = spinext_testkit::flat::level_for(norm);
        let t = [rng.unit(), rng.unit()];
        let Ok(flat) = flatten(&path, rule, level) else {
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
