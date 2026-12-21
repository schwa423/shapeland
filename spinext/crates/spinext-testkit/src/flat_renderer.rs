// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The shared cases of design/017's `FlatRenderer` ("Test surfaces",
//! "The shared renderer cases"), run on `cpu` and `simd` (step g1) and on
//! `metal` (g4), after `intermediates.rs`'s pattern: they return a
//! [`FlatReport`] of their own, so `conformance.rs` is untouched.
//!
//! - [`check_flat_uploads`]: each `InvalidFlatPath` case of
//!   `validate_flat`; ids consecutive from the first the case receives
//!   and never reused; `flat_bytes` = 8·n + 4·subpaths; `UnknownFlat`
//!   after release and for an id never issued; a raster outliving its
//!   path.
//! - [`check_flat_errors`]: `PlacedOutOfRange`; a failing
//!   `rasterize_placed_all` retains nothing, observed against `twin`
//!   driven in lockstep without that call.
//! - [`check_flat_rasters`]: `rasterize_placed`, one at a time and in a
//!   batch with zero-segment fills between others, byte-equal to the
//!   reference's `rasterize(&transform_flat(..))`.
//! - [`check_flat_frames`]: frames mixing R19, CPU-made R19b and flat
//!   fills, across releases, equal to the reference's.
//!
//! A check never panics on a renderer's wrong answer: it records a
//! failure and goes on to the next case. Each check's comment names the
//! wrong renderer it is meant to fail; `spinext-cpu/tests/flat_renderer.rs`
//! runs each against a faulty renderer and requires a failure.

use std::fmt;

use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Color, Error, Fill, FillRule, FlatPath, Frame, Instance, Path, Placed, PreparedFill, RasterId,
    RasterValue, Rect, Renderer, SurfaceSize, Target, TileSize, Transform, flatten, place, prepare,
    transform_flat,
};

use crate::flat::{generated_inputs, level_for, random_path, square_9_10};
use crate::rng::Rng;

/// One failure of a shared case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatFailure {
    /// `"uploads"`, `"errors"`, `"rasters"` or `"frames"`.
    pub check: &'static str,
    /// The case: its name, or seed and index.
    pub case: String,
    /// What was expected.
    pub expected: String,
    /// What the renderer gave.
    pub actual: String,
}

/// What the shared cases found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FlatReport {
    /// Cases run.
    pub cases: usize,
    /// All of the failures, in the order found.
    pub failures: Vec<FlatFailure>,
}

impl FlatReport {
    /// No failure.
    pub fn passed(&self) -> bool {
        self.failures.is_empty()
    }

    /// Adds `other`'s cases and failures.
    pub fn extend(&mut self, other: FlatReport) {
        self.cases += other.cases;
        self.failures.extend(other.failures);
    }

    /// Counts one case.
    fn case(&mut self) {
        self.cases += 1;
    }

    /// Records a failure.
    fn fail(
        &mut self,
        check: &'static str,
        case: impl fmt::Display,
        expected: impl fmt::Display,
        actual: impl fmt::Display,
    ) {
        self.failures.push(FlatFailure {
            check,
            case: case.to_string(),
            expected: expected.to_string(),
            actual: actual.to_string(),
        });
    }

    /// Records a failure unless `expected == actual`; returns whether
    /// they were equal.
    fn expect_eq<T: PartialEq + fmt::Debug>(
        &mut self,
        check: &'static str,
        case: impl fmt::Display,
        expected: &T,
        actual: &T,
    ) -> bool {
        if expected == actual {
            true
        } else {
            self.fail(check, case, format!("{expected:?}"), format!("{actual:?}"));
            false
        }
    }
}

impl fmt::Display for FlatReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} cases, {} failures", self.cases, self.failures.len())?;
        for x in &self.failures {
            write!(
                f,
                "\n{} {}: expected {}, got {}",
                x.check, x.case, x.expected, x.actual
            )?;
        }
        Ok(())
    }
}

/// The seeds of [`check_flat_all`]'s rasters and frames.
pub const FLAT_SEEDS: [u64; 4] = [
    0x017_f1a7_0001,
    0x017_f1a7_0002,
    0x017_f1a7_0003,
    0x017_f1a7_0004,
];

// ------------------------------------------------------------ the cases

/// 2^20 (R7, R20).
const LIMIT: i32 = 1 << 20;

/// k (R19b G5).
const K: u32 = 39;

/// A = 2^k·I, C = 0: each vertex is its stored point.
const UNIT: Placed = Placed {
    a: [1 << K, 0, 0, 1 << K],
    c: [0, 0],
};

/// A flat fill: a name, a path and a placement `place` accepted (or one
/// written by hand that `validate_placed` accepts).
struct Case {
    name: String,
    flat: FlatPath,
    placed: Placed,
}

/// A `FlatPath` with these points and ends, every other field valid:
/// level 1, a box and h not 0, e = 0, Q the largest |q| on each axis.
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

/// 8·n + 4·subpaths, design/017's `flat_bytes`, computed here from the
/// points.
fn expected_bytes(f: &FlatPath) -> u64 {
    let mut start = 0u32;
    let (mut n, mut subpaths) = (0u64, 0u64);
    for &end in &f.subpath_ends {
        let k = u64::from(end - start);
        if k >= 2 {
            n += k;
            subpaths += 1;
        }
        start = end;
    }
    8 * n + 4 * subpaths
}

/// Each `InvalidFlatPath` case of `validate_flat` (as
/// `spinext-core/tests/flat_validate.rs`), each on a path valid but for
/// the one field.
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

/// Pairs that fail `validate_placed`: a corner vertex one past 2^20; the
/// diamond whose box corner goes past it though no vertex does; G6 one
/// past (its row exactly 2^63).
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

/// The by-hand cases of design/017's testing plan a renderer accepts:
/// example 9.10's square at t = (0.25, 0) and (1/64, 0); a single-vertex
/// subpath between two others; a zero-length segment; an all-horizontal
/// fill; segments of 8 and 9 cells, on a cell boundary and half a cell
/// off it; a vertical segment of 2^20 subpixels; a corner vertex at
/// 2^20; the zero-segment cases.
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
    out.push(Case {
        name: "corner vertex 2^20".to_owned(),
        flat: flat_of(vec![[0, 0], [LIMIT, 0], [LIMIT / 2, 1]], vec![3]),
        placed: UNIT,
    });
    out.extend(zero_segment_cases());
    out
}

/// Every placement of design/016's generated inputs that `flatten` and
/// `place` accept: similarities, shears, reflections, fractional t,
/// levels powers of two and not.
fn seeded_cases(seed: u64, count: usize) -> Vec<Case> {
    let mut out = Vec::new();
    for input in generated_inputs(seed, count) {
        let Ok(flat) = flatten(&input.path, input.rule, input.level) else {
            continue;
        };
        for (k, &(m, t)) in input.placements.iter().enumerate() {
            if let Ok(placed) = place(&flat, Transform::new(m[0], m[1], m[2], m[3]), t) {
                out.push(Case {
                    name: format!("seed {seed:#x} {} placement {k}", input.name),
                    flat: flat.clone(),
                    placed,
                });
            }
        }
    }
    out
}

/// The reference's raster value of `transform_flat(flat, placed)`.
fn reference_value(
    reference: &mut dyn Renderer,
    flat: &FlatPath,
    placed: &Placed,
) -> Result<RasterValue, Error> {
    let id = reference.rasterize(&transform_flat(flat, placed))?;
    let v = reference.raster_value(id);
    let _ = reference.release(id);
    v
}

/// `got`'s outcome against `want`'s, as a failure's text.
fn describe<T>(r: &Result<T, Error>) -> String {
    match r {
        Ok(_) => "Ok".to_owned(),
        Err(e) => format!("Err({e:?})"),
    }
}

// ------------------------------------------------------------ the checks

/// Uploads: each `InvalidFlatPath` case is refused; five valid paths get
/// ids consecutive from the first; `flat_bytes` is 8·n + 4·subpaths
/// (n = 0 included); after a release, `release_flat`, `flat_bytes`,
/// `rasterize_placed` and `rasterize_placed_all` of that id, and of an id
/// never issued, are `UnknownFlat`; the next upload's id is the next
/// one, not the released one; the other paths are still held; a raster
/// made from a path keeps its value after the path's release.
///
/// Fails a renderer that uploads without `validate_flat` (one check
/// missing), skips or reuses an id, counts dropped single-vertex points
/// or the arena's padding in `flat_bytes`, keeps a released path, drops
/// another path at a release, or releases a path's rasters with it.
pub fn check_flat_uploads(r: &mut dyn FlatRenderer) -> FlatReport {
    const C: &str = "uploads";
    let mut out = FlatReport::default();
    for (name, f) in invalid_flats() {
        out.case();
        let got = r.upload_flat(&f);
        if got != Err(Error::InvalidFlatPath) {
            out.fail(C, name, "Err(InvalidFlatPath)", describe(&got));
            if let Ok(id) = got {
                let _ = r.release_flat(id);
            }
        }
    }
    let paths = [
        flat_of(vec![[0, 0], [10, 0], [10, 10], [0, 10]], vec![4]),
        flat_of(
            vec![[0, 0], [4, 0], [0, 3], [100, -100], [5, 5], [8, 5], [5, 8]],
            vec![3, 4, 7],
        ),
        flat_of(vec![[3, 4]], vec![1]),
        flat_of(
            vec![[5, 5], [0, 0], [4, 0], [0, 3], [9, 9]],
            vec![1, 1, 4, 4, 5],
        ),
        flat_of(vec![[0, 0], [64, 0], [0, 64]], vec![3]),
    ];
    let mut ids = Vec::new();
    for (k, f) in paths.iter().enumerate() {
        out.case();
        match r.upload_flat(f) {
            Ok(id) => ids.push(id),
            Err(e) => {
                out.fail(C, format!("valid path {k}"), "Ok", format!("Err({e:?})"));
                return out;
            }
        }
    }
    let first = ids[0].0;
    for (k, id) in ids.iter().enumerate() {
        out.case();
        out.expect_eq(
            C,
            format!("id of valid path {k}"),
            &Some(FlatId(first + k as u32)),
            &Some(*id),
        );
    }
    for (k, (id, f)) in ids.iter().zip(&paths).enumerate() {
        out.case();
        out.expect_eq(
            C,
            format!("flat_bytes of valid path {k}"),
            &Ok(expected_bytes(f)),
            &r.flat_bytes(*id),
        );
    }
    // A raster of path 4 made before its release.
    out.case();
    let raster = r.rasterize_placed(ids[4], &UNIT);
    let before = raster.and_then(|id| r.raster_value(id).map(|v| (id, v)));
    if before.is_err() {
        out.fail(C, "a raster of path 4", "Ok", describe(&before));
    }
    for k in [1, 4] {
        out.case();
        out.expect_eq(
            C,
            format!("release path {k}"),
            &Ok(()),
            &r.release_flat(ids[k]),
        );
    }
    let never = FlatId(first.wrapping_add(1_000_000));
    for (name, id) in [("released path 1", ids[1]), ("an id never issued", never)] {
        let unknown = Err::<(), Error>(Error::UnknownFlat(id));
        for (what, got) in [
            ("release_flat", r.release_flat(id)),
            ("flat_bytes", r.flat_bytes(id).map(|_| ())),
            (
                "rasterize_placed",
                r.rasterize_placed(id, &UNIT).map(|_| ()),
            ),
            (
                "rasterize_placed_all",
                r.rasterize_placed_all(&[(ids[0], UNIT), (id, UNIT)])
                    .map(|_| ()),
            ),
        ] {
            out.case();
            out.expect_eq(C, format!("{what} of {name}"), &unknown, &got);
        }
    }
    for k in [0, 2, 3] {
        out.case();
        out.expect_eq(
            C,
            format!("flat_bytes of held path {k} after releases"),
            &Ok(expected_bytes(&paths[k])),
            &r.flat_bytes(ids[k]),
        );
    }
    if let Ok((raster, value)) = before {
        out.case();
        match r.raster_value(raster) {
            Ok(v) if v == value => {}
            got => out.fail(
                C,
                "the raster of released path 4",
                "its value before the release",
                describe(&got),
            ),
        }
        let _ = r.release(raster);
    }
    out.case();
    match r.upload_flat(&paths[0]) {
        Ok(id) => {
            out.expect_eq(C, "the id after releases", &FlatId(first + 5), &id);
            let _ = r.release_flat(id);
        }
        Err(e) => out.fail(C, "an upload after releases", "Ok", format!("Err({e:?})")),
    }
    for k in [0, 2, 3] {
        let _ = r.release_flat(ids[k]);
    }
    out
}

/// `f` uploaded to `r` and `twin`, which must give the same id.
fn upload_both(
    r: &mut dyn FlatRenderer,
    twin: &mut dyn FlatRenderer,
    what: &str,
    out: &mut FlatReport,
    f: &FlatPath,
) -> Option<FlatId> {
    out.case();
    match (r.upload_flat(f), twin.upload_flat(f)) {
        (Ok(a), Ok(b)) if a == b => Some(a),
        (a, b) => {
            out.fail(
                "errors",
                what,
                format!("the twin's {b:?}"),
                format!("{a:?}"),
            );
            None
        }
    }
}

/// Errors: each out-of-range pair is `PlacedOutOfRange` at
/// `rasterize_placed`; `rasterize_placed_all` of a good pair then that
/// one, or then a released id, fails with the pair's error and retains
/// nothing. `r` and `twin` must be fresh renderers of the same type and
/// settings: every other call goes to both in lockstep, the two failing
/// `rasterize_placed_all` calls to `r` alone, and every later id, flat
/// id and raster value of `r` must equal `twin`'s.
///
/// Fails a renderer whose refusal is missing (an out-of-range `Placed`
/// rasterized, or another error returned), or whose failing
/// `rasterize_placed_all` retains the pairs before the bad one (or
/// issues ids for them): its later ids run ahead of the twin's.
pub fn check_flat_errors(r: &mut dyn FlatRenderer, twin: &mut dyn FlatRenderer) -> FlatReport {
    const C: &str = "errors";
    let mut out = FlatReport::default();
    let good = &by_hand_cases()[0];
    let Some(g) = upload_both(r, twin, "upload of a good path", &mut out, &good.flat) else {
        return out;
    };
    let mut bad = Vec::new();
    for (name, f, p) in out_of_range_pairs() {
        let Some(id) = upload_both(r, twin, name, &mut out, &f) else {
            continue;
        };
        out.case();
        let got = r.rasterize_placed(id, &p);
        let want = twin.rasterize_placed(id, &p);
        if got != Err(Error::PlacedOutOfRange) {
            out.fail(C, name, "Err(PlacedOutOfRange)", describe(&got));
        }
        if got.is_ok() != want.is_ok() {
            out.fail(C, name, "the twin's outcome", describe(&got));
        }
        bad.push((name, id, p));
    }
    // Retaining nothing: the failing batches on `r` alone.
    let released = upload_both(r, twin, "upload of a path to release", &mut out, &good.flat);
    if let Some(x) = released {
        let _ = r.release_flat(x);
        let _ = twin.release_flat(x);
        out.case();
        let got = r.rasterize_placed_all(&[(g, good.placed), (x, good.placed)]);
        out.expect_eq(
            C,
            "rasterize_placed_all with a released id",
            &Err(Error::UnknownFlat(x)),
            &got,
        );
    }
    for (name, id, p) in &bad {
        out.case();
        let got = r.rasterize_placed_all(&[(g, good.placed), (*id, *p)]);
        out.expect_eq(
            C,
            format!("rasterize_placed_all with {name}"),
            &Err(Error::PlacedOutOfRange),
            &got,
        );
    }
    // Lockstep after the failures: rasters, a batch, an upload.
    for k in 0..3 {
        out.case();
        let a = r.rasterize_placed(g, &good.placed);
        let b = twin.rasterize_placed(g, &good.placed);
        if !out.expect_eq(C, format!("raster id {k} after the failures"), &b, &a) {
            continue;
        }
        if let (Ok(a), Ok(b)) = (a, b) {
            out.case();
            let (va, vb) = (r.raster_value(a), twin.raster_value(b));
            if va != vb {
                out.fail(
                    C,
                    format!("raster {k}'s value"),
                    "the twin's",
                    describe(&va),
                );
            }
        }
    }
    out.case();
    let a = r.rasterize_placed_all(&[(g, good.placed), (g, UNIT)]);
    let b = twin.rasterize_placed_all(&[(g, good.placed), (g, UNIT)]);
    out.expect_eq(C, "a batch after the failures", &b, &a);
    upload_both(
        r,
        twin,
        "an upload after the failures",
        &mut out,
        &good.flat,
    );
    out
}

/// Rasters: every by-hand case and the seeded cases of `seed`, each
/// uploaded and rasterized by `rasterize_placed`, byte-equal to
/// `reference`'s `rasterize(&transform_flat(..))`; then all of them again
/// in one `rasterize_placed_all`, each zero-segment case between two
/// others, in order.
///
/// Fails a renderer that rasterizes under a wrong t or A (C ignored, a
/// row swapped), drops or misplaces the closing segment, keeps a
/// single-vertex subpath, rasterizes another upload's path, or answers a
/// batch out of order or with one placement reused.
pub fn check_flat_rasters(
    r: &mut dyn FlatRenderer,
    reference: &mut dyn Renderer,
    seed: u64,
) -> FlatReport {
    const C: &str = "rasters";
    let mut out = FlatReport::default();
    let mut cases = by_hand_cases();
    cases.extend(seeded_cases(seed, 24));
    let mut uploaded = Vec::new();
    for c in &cases {
        out.case();
        let want = reference_value(reference, &c.flat, &c.placed);
        let id = match r.upload_flat(&c.flat) {
            Ok(id) => id,
            Err(e) => {
                out.fail(C, &c.name, "an upload", format!("Err({e:?})"));
                continue;
            }
        };
        uploaded.push((id, c));
        let got = match r.rasterize_placed(id, &c.placed) {
            Ok(x) => {
                let v = r.raster_value(x);
                let _ = r.release(x);
                v
            }
            Err(e) => Err(e),
        };
        if got != want {
            out.fail(C, &c.name, "the reference's value", describe(&got));
        }
    }
    let zeros: Vec<&(FlatId, &Case)> = uploaded
        .iter()
        .filter(|(_, c)| c.flat.segment_count() == 0)
        .collect();
    let mut batch: Vec<(FlatId, &Case)> = Vec::new();
    for (k, &(id, c)) in uploaded.iter().enumerate() {
        batch.push((id, c));
        if !zeros.is_empty() && k % 2 == 1 {
            let (zid, zc) = *zeros[k % zeros.len()];
            batch.push((zid, zc));
        }
    }
    let pairs: Vec<(FlatId, Placed)> = batch.iter().map(|(id, c)| (*id, c.placed)).collect();
    out.case();
    match r.rasterize_placed_all(&pairs) {
        Ok(ids) if ids.len() == pairs.len() => {
            for (k, (x, (_, c))) in ids.into_iter().zip(&batch).enumerate() {
                out.case();
                let want = reference_value(reference, &c.flat, &c.placed);
                let got = r.raster_value(x);
                if got != want {
                    out.fail(
                        C,
                        format!("batch fill {k} ({})", c.name),
                        "the reference's value",
                        describe(&got),
                    );
                }
                let _ = r.release(x);
            }
        }
        got => out.fail(
            C,
            format!("a batch of {}", pairs.len()),
            format!("{} ids", pairs.len()),
            match got {
                Ok(ids) => format!("{} ids", ids.len()),
                Err(e) => format!("Err({e:?})"),
            },
        ),
    }
    for (id, _) in uploaded {
        let _ = r.release_flat(id);
    }
    out
}

/// Twelve seeded fills for a frame: each a flat path and placement a few
/// pixels across near the origin, and its R19 preparation.
fn frame_fills(rng: &mut Rng) -> Vec<(Case, PreparedFill)> {
    let mut out = Vec::new();
    while out.len() < 12 {
        let f = rng.uniform(0.5, 4.0);
        let (s, c) = rng.uniform(0.0, std::f64::consts::TAU).sin_cos();
        let sh = rng.uniform(-1.0, 1.0);
        let m = Transform::new(c * f, (sh * c - s) * f, s * f, (sh * s + c) * f);
        let px = rng.uniform(3.0, 12.0);
        let path = random_path(rng, px / f, [0.0, 0.0]);
        let rule = if rng.below(2) == 0 {
            FillRule::NonZero
        } else {
            FillRule::EvenOdd
        };
        let norm = ((m.m00 * m.m00 + m.m01 * m.m01) + (m.m10 * m.m10 + m.m11 * m.m11)).sqrt();
        // A level of the norm or twice it, so that two levels occur.
        let level = level_for(norm) * if rng.below(2) == 0 { 1.0 } else { 2.0 };
        let t = [rng.unit(), rng.unit()];
        let Ok(flat) = flatten(&path, rule, level) else {
            continue;
        };
        let Ok(placed) = place(&flat, m, t) else {
            continue;
        };
        let Ok(prepared) = prepare(&Fill {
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

/// Frames: three frames of `seed` on 61 × 50, each of twelve fills, R19
/// (`prepare`), CPU-made R19b (`rasterize(&transform_flat(..))`) and
/// flat (`rasterize_placed`) in turn, the reference drawing every flat
/// fill as CPU-made R19b; from the second frame one flat fill per frame
/// uses a path uploaded in an earlier frame and still held. Each frame
/// equal to the reference's at tile sizes 4, 8 and 16; after it, half
/// of the paths held and every raster of the frame are released.
///
/// Fails a renderer whose flat fills differ from CPU-made R19b ones in a
/// frame (a wrong t or level, as in [`check_flat_rasters`]), whose
/// `release_flat` releases another path or the rasters made from it, or
/// that loses a held path across frames.
pub fn check_flat_frames(
    r: &mut dyn FlatRenderer,
    reference: &mut dyn Renderer,
    seed: u64,
) -> FlatReport {
    const C: &str = "frames";
    let size = SurfaceSize::new(61, 50);
    let mut out = FlatReport::default();
    let mut rng = Rng::new(seed);
    let mut held: Vec<(FlatId, Case)> = Vec::new();
    for frame_no in 0..3 {
        let name = |k: usize| format!("seed {seed:#x} frame {frame_no} fill {k}");
        let mut frame = Frame::new(size, Color::new(20, 30, 40, 255));
        frame.damage = vec![Rect::of_surface(size)];
        let (mut ours, mut theirs) = (Vec::new(), Vec::new());
        let mut failed = false;
        for (k, (c, fill)) in frame_fills(&mut rng).into_iter().enumerate() {
            out.case();
            let pair = match k % 3 {
                0 => (r.rasterize(&fill), reference.rasterize(&fill)),
                1 => {
                    let pf = transform_flat(&c.flat, &c.placed);
                    (r.rasterize(&pf), reference.rasterize(&pf))
                }
                _ => {
                    // From the second frame, fill 2 draws a held path.
                    let (id, c) = if k == 2 && !held.is_empty() {
                        let (id, c) = &held[0];
                        (
                            Ok(*id),
                            Case {
                                name: c.name.clone(),
                                flat: c.flat.clone(),
                                placed: c.placed,
                            },
                        )
                    } else {
                        let id = r.upload_flat(&c.flat);
                        if let Ok(id) = id {
                            held.push((
                                id,
                                Case {
                                    name: name(k),
                                    flat: c.flat.clone(),
                                    placed: c.placed,
                                },
                            ));
                        }
                        (id, c)
                    };
                    let pf = transform_flat(&c.flat, &c.placed);
                    (
                        id.and_then(|id| r.rasterize_placed(id, &c.placed)),
                        reference.rasterize(&pf),
                    )
                }
            };
            match pair {
                (Ok(a), Ok(b)) => {
                    ours.push(a);
                    theirs.push(b);
                }
                (a, b) => {
                    out.fail(C, name(k), describe(&b), describe(&a));
                    failed = true;
                    if let Ok(a) = a {
                        ours.push(a);
                    }
                    if let Ok(b) = b {
                        theirs.push(b);
                    }
                    continue;
                }
            }
            frame.instances.push(Instance {
                raster: RasterId(k as u32),
                dx: rng.range(0, 50) as i32,
                dy: rng.range(0, 40) as i32,
                color: Color::new(90, 40, 20, 200),
                opacity: (128 + rng.below(128)) as u8,
                clip: Rect::of_surface(size),
                group: 0,
            });
        }
        if !failed {
            let with = |ids: &[RasterId]| {
                let mut f = frame.clone();
                for inst in &mut f.instances {
                    inst.raster = ids[inst.raster.0 as usize];
                }
                f
            };
            for tile in TileSize::ALL {
                out.case();
                let mut got = Target::new(size);
                let mut want = Target::new(size);
                let a = r.render(&with(&ours), tile, &mut got);
                let b = reference.render(&with(&theirs), tile, &mut want);
                let case = format!("seed {seed:#x} frame {frame_no} T{}", tile.pixels());
                if a.is_err() || b.is_err() {
                    out.fail(C, case, describe(&b), describe(&a));
                } else if got.as_bytes() != want.as_bytes() {
                    let at = got
                        .as_bytes()
                        .iter()
                        .zip(want.as_bytes())
                        .position(|(x, y)| x != y)
                        .unwrap_or(0);
                    out.fail(
                        C,
                        case,
                        "the reference's pixels",
                        format!("pixel {} differs", at / 4),
                    );
                }
            }
        }
        // Release half of the paths held (the oldest), and the rasters.
        let keep = held.split_off(held.len() / 2);
        for (id, _) in held {
            out.case();
            out.expect_eq(
                C,
                format!("seed {seed:#x} frame {frame_no}: release_flat"),
                &Ok(()),
                &r.release_flat(id),
            );
        }
        held = keep;
        for id in ours {
            out.case();
            out.expect_eq(
                C,
                format!("seed {seed:#x} frame {frame_no}: release"),
                &Ok(()),
                &r.release(id),
            );
        }
        for id in theirs {
            let _ = reference.release(id);
        }
    }
    for (id, _) in held {
        let _ = r.release_flat(id);
    }
    out
}

/// Every shared case: [`check_flat_errors`] first, while `r` and `twin`
/// are fresh (and `twin` for nothing else), then [`check_flat_uploads`],
/// then [`check_flat_rasters`] and [`check_flat_frames`] for each of
/// [`FLAT_SEEDS`].
pub fn check_flat_all(
    r: &mut dyn FlatRenderer,
    twin: &mut dyn FlatRenderer,
    reference: &mut dyn Renderer,
) -> FlatReport {
    let mut out = check_flat_errors(r, twin);
    out.extend(check_flat_uploads(r));
    for seed in FLAT_SEEDS {
        out.extend(check_flat_rasters(r, reference, seed));
        out.extend(check_flat_frames(r, reference, seed));
    }
    out
}
