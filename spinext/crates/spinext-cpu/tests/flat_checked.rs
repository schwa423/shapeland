// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/018 step h2-t, `cpu` (h2): the shared case of
//! `spinext_testkit::flat_checked` on `cpu`, whose `upload_checked` and
//! `rasterize_checked_all` are the trait's default bodies, with a `cpu`
//! twin; and the check run on renderers with one fault each
//! ([`Faulty`]), which it must report, so that a check that cannot fail
//! is caught.
//!
//! The check makes its witnesses with `CheckedFlat::new` and
//! `CheckedPlaced::new`, so every test is ignored until h2 implements them
//! (`#[ignore = "h2"]`); `cpu` itself keeps the default bodies.

use spinext_core::flat::{CheckedFlat, CheckedPlaced};
use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Error, FillRule, FlatPath, Frame, Placed, PreparedFill, RasterId, RasterValue, Renderer,
    Target, TileSize,
};
use spinext_cpu::CpuRenderer;
use spinext_testkit::flat_checked::{CHECKED_SEEDS, check_flat_checked};
use spinext_testkit::flat_renderer::FlatReport;

/// The shared case on `cpu` for each seed.
///
/// Mutations caught: the default `upload_checked` uploading anything but
/// the witness's path; the default `rasterize_checked_all` dropping or
/// reordering pairs, or not validating again.
#[test]
#[ignore = "h2"]
fn shared_case() {
    for seed in CHECKED_SEEDS {
        let report = check_flat_checked(&mut CpuRenderer::new(), &mut CpuRenderer::new(), seed);
        assert!(report.passed(), "seed {seed:#x}: {report}");
        assert!(report.cases > 40, "seed {seed:#x}: {report}");
    }
}

/// One fault of [`Faulty`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    /// None: `Faulty` is `cpu`.
    None,
    /// `rasterize_checked_all` answers a refused batch with an empty
    /// raster per pair (a witness that does not fit accepted).
    AcceptUnfit,
    /// `rasterize_checked_all` rasterizes the pairs one at a time,
    /// keeping those before a failing one.
    RetainOnFailure,
    /// `rasterize_checked_all` rasterizes the pairs sorted by handle.
    Sorted,
    /// `upload_checked` uploads the witness's path with its last subpath
    /// end's points reversed.
    Reversed,
}

/// `cpu` with one fault in its checked methods.
struct Faulty {
    inner: CpuRenderer,
    fault: Fault,
}

impl Faulty {
    fn new(fault: Fault) -> Self {
        Self {
            inner: CpuRenderer::new(),
            fault,
        }
    }
}

impl Renderer for Faulty {
    fn name(&self) -> &str {
        "faulty cpu"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        self.inner.rasterize(fill)
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.inner.release(raster)
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.inner.raster_value(raster)
    }

    fn render(&mut self, frame: &Frame, tile: TileSize, target: &mut Target) -> Result<(), Error> {
        self.inner.render(frame, tile, target)
    }
}

impl FlatRenderer for Faulty {
    fn upload_flat(&mut self, flat: &FlatPath) -> Result<FlatId, Error> {
        self.inner.upload_flat(flat)
    }

    fn rasterize_placed(&mut self, flat: FlatId, placed: &Placed) -> Result<RasterId, Error> {
        self.inner.rasterize_placed(flat, placed)
    }

    fn rasterize_placed_all(&mut self, fills: &[(FlatId, Placed)]) -> Result<Vec<RasterId>, Error> {
        self.inner.rasterize_placed_all(fills)
    }

    fn release_flat(&mut self, flat: FlatId) -> Result<(), Error> {
        self.inner.release_flat(flat)
    }

    fn flat_bytes(&self, flat: FlatId) -> Result<u64, Error> {
        self.inner.flat_bytes(flat)
    }

    fn upload_checked(&mut self, flat: &CheckedFlat) -> Result<FlatId, Error> {
        if self.fault != Fault::Reversed {
            return self.inner.upload_checked(flat);
        }
        let mut f = flat.path().clone();
        let n = f.subpath_ends.len();
        let start = if n >= 2 {
            f.subpath_ends[n - 2] as usize
        } else {
            0
        };
        f.points[start..].reverse();
        self.inner.upload_flat(&f)
    }

    fn rasterize_checked_all(
        &mut self,
        fills: &[(FlatId, CheckedPlaced)],
    ) -> Result<Vec<RasterId>, Error> {
        let plain: Vec<(FlatId, Placed)> = fills.iter().map(|(i, c)| (*i, c.placed())).collect();
        match self.fault {
            Fault::AcceptUnfit => match self.inner.rasterize_placed_all(&plain) {
                Err(Error::PlacedOutOfRange) => fills
                    .iter()
                    .map(|_| {
                        self.inner.rasterize(&PreparedFill {
                            segments: Vec::new(),
                            rule: FillRule::NonZero,
                        })
                    })
                    .collect(),
                got => got,
            },
            Fault::RetainOnFailure => plain
                .iter()
                .map(|(i, p)| self.inner.rasterize_placed(*i, p))
                .collect(),
            Fault::Sorted => {
                let mut sorted = plain.clone();
                sorted.sort_by_key(|(i, _)| *i);
                self.inner.rasterize_placed_all(&sorted)
            }
            Fault::None | Fault::Reversed => self.inner.rasterize_checked_all(fills),
        }
    }
}

/// `check_flat_checked` of `fault` on a `Faulty` against a `cpu` twin.
fn run(fault: Fault) -> FlatReport {
    let mut out = FlatReport::default();
    for seed in CHECKED_SEEDS {
        out.extend(check_flat_checked(
            &mut Faulty::new(fault),
            &mut CpuRenderer::new(),
            seed,
        ));
    }
    out
}

/// Requires `report` to have found a failure whose case contains `case`.
#[track_caller]
fn assert_fails(report: &FlatReport, case: &str) {
    assert!(
        report
            .failures
            .iter()
            .any(|f| f.check == "checked" && f.case.contains(case)),
        "the check missed the fault at {case:?}: {report}"
    );
}

/// `Faulty` without a fault passes, so the failures below are the
/// faults'.
///
/// Mutations caught: a check failing an honest renderer.
#[test]
#[ignore = "h2"]
fn the_faultless_wrapper_passes() {
    let report = run(Fault::None);
    assert!(report.passed(), "{report}");
}

/// The check reports a witness that does not fit accepted.
#[test]
#[ignore = "h2"]
fn catches_an_unfit_witness_accepted() {
    assert_fails(&run(Fault::AcceptUnfit), "witness of other figures");
}

/// The check reports a refused batch that retains the pairs before the
/// bad one (the ids after it run ahead of the twin's).
#[test]
#[ignore = "h2"]
fn catches_a_retained_pair() {
    assert_fails(&run(Fault::RetainOnFailure), "after the refusal");
}

/// The check reports a batch rasterized out of order.
#[test]
#[ignore = "h2"]
fn catches_a_reordered_batch() {
    assert_fails(&run(Fault::Sorted), "raster");
}

/// The check reports a checked upload of another path.
#[test]
#[ignore = "h2"]
fn catches_another_path_uploaded() {
    assert_fails(&run(Fault::Reversed), "raster");
}
