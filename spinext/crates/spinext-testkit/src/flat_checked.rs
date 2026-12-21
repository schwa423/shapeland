// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The shared case of design/018 section 3 ("Validation done twice"),
//! step h2: `FlatRenderer::upload_checked` and `rasterize_checked_all`
//! against `upload_flat` and `rasterize_placed_all` on a twin, run on
//! `cpu`, `simd` and `metal`. It reports in `flat_renderer`'s
//! [`FlatReport`], check `"checked"`; that module is untouched.
//!
//! [`check_flat_checked`]: the checked path gives the same ids and the
//! same raster values, byte for byte, as the unchecked path on the same
//! fills; a batch naming a [`CheckedPlaced`] made from other figures,
//! which does not `fit` the path held and whose placement that path's
//! figures refuse, is `PlacedOutOfRange` and retains nothing.
//!
//! A check never panics on a renderer's wrong answer: it records a
//! failure and goes on. `spinext-cpu/tests/flat_checked.rs` runs it on
//! faulty renderers and requires a failure.

use std::fmt;

use spinext_core::flat::{CheckedFlat, CheckedPlaced, validate_flat, validate_placed};
use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Error, FillRule, FlatPath, Placed, RasterId, RasterValue, Transform, flatten, place,
};

use crate::flat::{generated_inputs, square_9_10};
use crate::flat_renderer::{FlatFailure, FlatReport};

/// The check's name in a [`FlatFailure`].
const C: &str = "checked";

/// 2^20 (R7, R20).
const LIMIT: i32 = 1 << 20;

/// k (R19b G5).
const K: u32 = 39;

/// A = 2^k·I, C = 0: each vertex is its stored point.
const UNIT: Placed = Placed {
    a: [1 << K, 0, 0, 1 << K],
    c: [0, 0],
};

/// The seeds of [`check_flat_checked`]'s fills, for the callers.
pub const CHECKED_SEEDS: [u64; 2] = [0x018_c4ec_0001, 0x018_c4ec_0002];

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

/// Records a failure.
fn fail(
    out: &mut FlatReport,
    case: impl fmt::Display,
    expected: impl fmt::Display,
    actual: impl fmt::Display,
) {
    out.failures.push(FlatFailure {
        check: C,
        case: case.to_string(),
        expected: expected.to_string(),
        actual: actual.to_string(),
    });
}

/// Counts a case and records a failure unless `want == got`; returns
/// whether they were equal.
fn expect_eq<T: PartialEq + fmt::Debug>(
    out: &mut FlatReport,
    case: impl fmt::Display,
    want: &T,
    got: &T,
) -> bool {
    out.cases += 1;
    if want == got {
        true
    } else {
        fail(out, case, format!("{want:?}"), format!("{got:?}"));
        false
    }
}

/// A path's fills: the path, and the placements `place` accepted.
struct Paths {
    name: String,
    flat: FlatPath,
    placed: Vec<Placed>,
}

/// The paths of `seed`: example 9.10's square at level 2 under t = (0.25,
/// 0) and (1/64, 0); the empty path; a single-vertex subpath between two
/// others; and design/016's generated inputs of `seed` (eight), each
/// with the placements `place` accepts.
fn paths(seed: u64) -> Vec<Paths> {
    let mut out = Vec::new();
    let square = flatten(&square_9_10(), FillRule::NonZero, 2.0).expect("flattens");
    out.push(Paths {
        name: "square 9.10".to_owned(),
        placed: [[0.25, 0.0], [1.0 / 64.0, 0.0]]
            .iter()
            .map(|t| place(&square, Transform::IDENTITY, *t).expect("places"))
            .collect(),
        flat: square,
    });
    let empty = flatten(&spinext_core::Path::new(), FillRule::NonZero, 2.0).expect("flattens");
    out.push(Paths {
        name: "empty".to_owned(),
        placed: vec![place(&empty, Transform::IDENTITY, [0.5, 0.25]).expect("places")],
        flat: empty,
    });
    out.push(Paths {
        name: "single-vertex subpath between two others".to_owned(),
        flat: flat_of(
            vec![
                [0, 0],
                [400, 0],
                [0, 300],
                [900, 900],
                [500, 500],
                [800, 500],
            ],
            vec![3, 4, 6],
        ),
        placed: vec![UNIT],
    });
    for input in generated_inputs(seed, 8) {
        let Ok(flat) = flatten(&input.path, input.rule, input.level) else {
            continue;
        };
        let placed: Vec<Placed> = input
            .placements
            .iter()
            .filter_map(|&(m, t)| place(&flat, Transform::new(m[0], m[1], m[2], m[3]), t).ok())
            .collect();
        if !placed.is_empty() {
            out.push(Paths {
                name: format!("seed {seed:#x} {}", input.name),
                flat,
                placed,
            });
        }
    }
    out
}

/// `got`'s outcome as text.
fn describe<T>(r: &Result<T, Error>) -> String {
    match r {
        Ok(_) => "Ok".to_owned(),
        Err(e) => format!("Err({e:?})"),
    }
}

/// Uploads `flat` to `r` by `upload_checked` and to `twin` by
/// `upload_flat`: the id, if both gave the same `Ok`.
fn upload_both(
    r: &mut dyn FlatRenderer,
    twin: &mut dyn FlatRenderer,
    name: &str,
    flat: &FlatPath,
    out: &mut FlatReport,
) -> Option<(FlatId, CheckedFlat)> {
    let c = match CheckedFlat::new(flat.clone()) {
        Ok(c) => c,
        Err(e) => {
            fail(out, name, "a witness", format!("Err({e:?})"));
            return None;
        }
    };
    let got = r.upload_checked(&c);
    let want = twin.upload_flat(flat);
    if !expect_eq(out, format!("{name}: upload id"), &want, &got) {
        return None;
    }
    got.ok().map(|id| (id, c))
}

/// One batch: `r.rasterize_checked_all(pairs)` against
/// `twin.rasterize_placed_all` of the same pairs unwrapped; the ids
/// equal, then each raster's value equal to the twin's; every raster
/// released on both.
fn batch_both(
    r: &mut dyn FlatRenderer,
    twin: &mut dyn FlatRenderer,
    name: &str,
    pairs: &[(FlatId, CheckedPlaced)],
    out: &mut FlatReport,
) {
    let plain: Vec<(FlatId, Placed)> = pairs.iter().map(|(i, c)| (*i, c.placed())).collect();
    let got = r.rasterize_checked_all(pairs);
    let want = twin.rasterize_placed_all(&plain);
    if !expect_eq(out, format!("{name}: raster ids"), &want, &got) {
        for id in got.into_iter().flatten() {
            let _ = r.release(id);
        }
        for id in want.into_iter().flatten() {
            let _ = twin.release(id);
        }
        return;
    }
    let ids: Vec<RasterId> = got.unwrap_or_default();
    for (k, id) in ids.into_iter().enumerate() {
        let a: Result<RasterValue, Error> = r.raster_value(id);
        let b = twin.raster_value(id);
        out.cases += 1;
        if a != b {
            fail(
                out,
                format!("{name}: fill {k}'s raster"),
                "the twin's value",
                describe(&a),
            );
        }
        let _ = r.release(id);
        let _ = twin.release(id);
    }
}

/// The checked path against the unchecked one. `r` and `twin` must be
/// fresh renderers of the same type and settings. Every path of `seed`
/// (`paths`) is uploaded to `r` by `upload_checked` of its witness and
/// to `twin` by `upload_flat`; then one batch of every placement in
/// order, each as a [`CheckedPlaced`] of the witness's figures on `r` and
/// unwrapped on `twin`; then the same pairs reversed with the first
/// repeated. Ids and raster values must equal the twin's.
///
/// Then the mismatch: a path H whose stored points reach X = 2^20 (the
/// triangle (0, 0), (2^20, 0), (2^19, 1)) is uploaded to both, and on
/// `r` alone `rasterize_checked_all` of the square with its witness and
/// H with a witness made from the figures of the small triangle (0, 0),
/// (10, 0), (5, 1) under A = 2^39·I, C_x = 16 subpixels: that witness
/// does not fit H, and H under it reaches X = 2^20 + 16, which
/// `validate_placed` refuses. The batch must be `PlacedOutOfRange`.
/// Then, in lockstep, a batch and an upload on both must give the twin's
/// ids: nothing was retained.
///
/// Fails a renderer whose `upload_checked` issues other ids than
/// `upload_flat` or holds another path (a raster differs); whose
/// `rasterize_checked_all` rasterizes under the witness's bounds or
/// placement wrongly, out of order, or with one witness reused; which
/// accepts a witness that does not fit the path it names (neither
/// comparing the figures nor validating again); or whose refused batch
/// retains the pairs before the bad one.
pub fn check_flat_checked(
    r: &mut dyn FlatRenderer,
    twin: &mut dyn FlatRenderer,
    seed: u64,
) -> FlatReport {
    let mut out = FlatReport::default();
    let mut pairs = Vec::new();
    let mut square = None;
    for p in paths(seed) {
        let Some((id, c)) = upload_both(r, twin, &p.name, &p.flat, &mut out) else {
            continue;
        };
        for (k, placed) in p.placed.iter().enumerate() {
            match CheckedPlaced::new(c.figures(), *placed) {
                Ok(w) => {
                    if square.is_none() {
                        square = Some((id, w));
                    }
                    pairs.push((id, w));
                }
                Err(e) => fail(
                    &mut out,
                    format!("{} placement {k}", p.name),
                    "a witness of place's output",
                    format!("Err({e:?})"),
                ),
            }
        }
    }
    if pairs.len() < 8 {
        fail(&mut out, "the fills", "at least 8", pairs.len());
    }
    batch_both(r, twin, "the batch", &pairs, &mut out);
    let mut again: Vec<(FlatId, CheckedPlaced)> = pairs.iter().rev().copied().collect();
    if let Some(&first) = pairs.first() {
        again.push(first);
    }
    batch_both(r, twin, "the batch reversed", &again, &mut out);

    // The mismatch, on `r` alone.
    let Some(square) = square else {
        fail(&mut out, "the square", "a witness", "none");
        return out;
    };
    let h = flat_of(vec![[0, 0], [LIMIT, 0], [LIMIT / 2, 1]], vec![3]);
    let small = flat_of(vec![[0, 0], [10, 0], [5, 1]], vec![3]);
    let shifted = Placed {
        a: UNIT.a,
        c: [16 << K, 0],
    };
    let (Ok(hf), Ok(sf)) = (validate_flat(&h), validate_flat(&small)) else {
        fail(&mut out, "the mismatch's paths", "valid", "invalid");
        return out;
    };
    out.cases += 1;
    if validate_placed(&hf, &shifted).is_ok() {
        fail(&mut out, "H under the shift", "refused", "accepted");
    }
    let Some((hid, _)) = upload_both(r, twin, "H", &h, &mut out) else {
        return out;
    };
    match CheckedPlaced::new(&sf, shifted) {
        Ok(w) => {
            out.cases += 1;
            if w.fits(&hf) {
                fail(&mut out, "the mismatched witness", "not fitting H", "fits");
            }
            let got = r.rasterize_checked_all(&[square, (hid, w)]);
            expect_eq(
                &mut out,
                "a batch naming a witness of other figures",
                &Err(Error::PlacedOutOfRange),
                &got,
            );
            if let Ok(ids) = got {
                for id in ids {
                    let _ = r.release(id);
                }
            }
        }
        Err(e) => fail(
            &mut out,
            "the small triangle's witness",
            "Ok",
            format!("Err({e:?})"),
        ),
    }
    // Lockstep after the refusal.
    batch_both(
        r,
        twin,
        "a batch after the refusal",
        &[square, square],
        &mut out,
    );
    upload_both(r, twin, "an upload after the refusal", &small, &mut out);
    out
}
