// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/018 step h2-t, `metal` (h2): section 3's overrides of
//! `upload_checked` and `rasterize_checked_all`, as cases of the GPU
//! harness (`harness`, described in `gpu.rs`): each in a child process
//! under API and shader validation, killed at its timeout, run only when
//! `SPINEXT_REQUIRE_METAL=1` is set (D-21) and otherwise printing a skip
//! line and passing.
//!
//! - `flat_checked/shared_{composite,all}`: the testkit's shared case
//!   (`check_flat_checked`, every seed) on `metal` with a fresh `metal`
//!   twin of the same stages; at `Stages::All` `bound_overflows` 0.
//! - `flat_checked/unfit`: witnesses whose placement the held path's
//!   figures accept but made from figures that differ in one key field
//!   (n, Q_x or L_x, each larger than the path's, so a wrong acceptance
//!   would over-reserve, never under-reserve): `metal` refuses each batch
//!   with `PlacedOutOfRange` (it compares the witness's key with the
//!   record's instead of validating again), retaining nothing; a
//!   following batch and upload get the twin's ids; equal witnesses of
//!   the same figures are accepted with the twin's values.
//!
//! Every case makes its witnesses with h2's constructors and is ignored
//! until then (`#[ignore = "h2"]`); `flat_checked/unfit` also needs
//! `metal`'s override (the default body validates again and accepts).
//!
//! Each test's comment names the mutation it is meant to catch.

mod harness;

use std::env;
use std::time::Duration;

use harness::{CASE_VAR, run_in_child};

/// The shared case's two seeds at one stage setting, on `metal` and its
/// twin.
const SHARED: Duration = Duration::from_secs(5 * 60);
/// A few small batches.
const UNFIT: Duration = Duration::from_secs(2 * 60);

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

/// The shared case with only segment and composite on the GPU.
///
/// Mutations caught: `upload_checked` storing figures other than the
/// witness's or copying other points (a raster differs from the twin's);
/// `rasterize_checked_all` dropping or reordering pairs; a witness that
/// does not fit accepted; a refused batch retaining a pair.
#[test]
#[ignore = "h2"]
fn shared_at_composite() {
    run_in_child("flat_checked/shared_composite", SHARED);
}

/// The shared case with every stage on the GPU: the witness's bounds
/// reserve the flat chains' pieces and rows.
///
/// Mutations caught: as [`shared_at_composite`]; the witness's bounds
/// used for another pair of the batch (a chain clamps: values differ, or
/// `bound_overflows` is not 0).
#[test]
#[ignore = "h2"]
fn shared_at_all() {
    run_in_child("flat_checked/shared_all", SHARED);
}

/// `metal` refuses a witness that does not fit the record, though the
/// record's figures accept its placement.
///
/// Mutations caught: `rasterize_checked_all` not calling `fits` (the
/// batch is accepted); `fits` ignoring n, Q_x or L_x; the refusal after
/// queueing the pairs before the bad one.
#[test]
#[ignore = "h2"]
fn unfit_witness_refused() {
    run_in_child("flat_checked/unfit", UNFIT);
}

#[cfg(target_os = "macos")]
mod cases {
    use spinext_core::flat::{
        CheckedFlat, CheckedPlaced, FlatFigures, validate_flat, validate_placed,
    };
    use spinext_core::flat_renderer::FlatRenderer;
    use spinext_core::{Error, FillRule, FlatPath, Placed, Renderer};
    use spinext_metal::metal::MTLCreateSystemDefaultDevice;
    use spinext_metal::renderer::MetalRenderer;
    use spinext_metal::renderer::testing::{Hooks, Stages};
    use spinext_testkit::flat_checked::{CHECKED_SEEDS, check_flat_checked};

    use super::harness::{NO_DEVICE, PASSED};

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
        objc2::rc::autoreleasepool(|_| match case {
            "flat_checked/shared_composite" => shared(Stages::Composite),
            "flat_checked/shared_all" => shared(Stages::All),
            "flat_checked/unfit" => unfit(),
            _ => panic!("unknown GPU case {case}"),
        });
        println!("{PASSED}: {case}");
    }

    fn renderer(stages: Stages) -> MetalRenderer {
        MetalRenderer::with_stages(stages).expect("a Metal device")
    }

    fn shared(stages: Stages) {
        let mut r = renderer(stages);
        let mut twin = renderer(stages);
        for seed in CHECKED_SEEDS {
            let report = check_flat_checked(&mut r, &mut twin, seed);
            assert!(report.passed(), "{stages:?} seed {seed:#x}: {report}");
            assert!(report.cases > 40, "{stages:?} seed {seed:#x}: {report}");
        }
        if stages == Stages::All {
            r.flush();
            assert_eq!(r.bound_overflows(), 0, "bound_overflows");
        }
    }

    /// The rectangle (0, 0), (400, 0), (400, 300), (0, 300): under UNIT
    /// its corner box is X 0 to 400, Y 0 to 300 subpixels, in range.
    fn rectangle() -> FlatPath {
        FlatPath {
            rule: FillRule::NonZero,
            level: 1.0,
            bbox: [-1.0, 1.0, -1.0, 1.0],
            origin: [0.0, 0.0],
            half_extent: 1.0,
            exp: 0,
            q_max: [400, 300],
            points: vec![[0, 0], [400, 0], [400, 300], [0, 300]],
            subpath_ends: vec![4],
        }
    }

    /// Each batch of the rectangle's witness and one made from figures
    /// differing in one key field (larger) is refused on `metal` alone;
    /// then a batch of the rectangle's own witness twice and an upload
    /// give the twin's ids, and the rasters the twin's values.
    fn unfit() {
        let mut r = renderer(Stages::All);
        let mut twin = renderer(Stages::All);
        let flat = rectangle();
        let c = CheckedFlat::new(flat.clone()).expect("valid");
        let fig = *c.figures();
        // n = 4, L_x = 800, L_y = 600, Q = [400, 300], by hand.
        assert_eq!(
            (fig.segments, fig.lx, fig.ly, fig.q_max),
            (4, 800, 600, [400, 300])
        );
        let id = r.upload_checked(&c).expect("uploads");
        assert_eq!(twin.upload_flat(&flat), Ok(id));
        let own = CheckedPlaced::new(&fig, UNIT).expect("in range");
        assert!(own.fits(&fig));
        type Change = (&'static str, fn(&mut FlatFigures));
        let changes: [Change; 3] = [
            ("n", |f| f.segments += 1),
            ("Q_x", |f| f.q_max[0] += 1),
            ("L_x", |f| f.lx += 1000),
        ];
        for (name, change) in changes {
            let mut other = fig;
            change(&mut other);
            let w = CheckedPlaced::new(&other, UNIT).expect("in range for the other figures");
            assert!(!w.fits(&fig), "{name}: the witness does not fit");
            assert!(
                validate_placed(&fig, &UNIT).is_ok(),
                "{name}: the record's figures accept the placement"
            );
            assert_eq!(
                r.rasterize_checked_all(&[(id, own), (id, w)]),
                Err(Error::PlacedOutOfRange),
                "{name}"
            );
        }
        let got = r
            .rasterize_checked_all(&[(id, own), (id, own)])
            .expect("accepted");
        let want = twin
            .rasterize_placed_all(&[(id, UNIT), (id, UNIT)])
            .expect("accepted");
        assert_eq!(got, want, "raster ids after the refusals");
        for x in got {
            assert_eq!(r.raster_value(x), twin.raster_value(x), "{x:?}'s value");
        }
        let next = CheckedFlat::new(flat.clone()).expect("valid");
        assert_eq!(
            r.upload_checked(&next),
            twin.upload_flat(&flat),
            "the next flat id"
        );
        assert_eq!(validate_flat(&flat).ok(), Some(fig));
        r.flush();
        assert_eq!(r.bound_overflows(), 0, "bound_overflows");
    }
}
