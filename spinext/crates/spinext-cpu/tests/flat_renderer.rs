// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017 step g1-t, `cpu` through `FlatRenderer` (g1): the shared
//! cases of `spinext_testkit::flat_renderer` with `cpu` as its own twin
//! and reference; id exhaustion through `flat_store_mut`; and each shared
//! check run on a faulty renderer, [`Faulty`] (`cpu` with one fault),
//! which it must report, so that a check that cannot fail is caught.
//!
//! Every test is ignored until step g1 implements the trait for `cpu`
//! (`#[ignore = "g1"]`).

use std::collections::BTreeMap;

use spinext_core::flat_renderer::{FlatId, FlatRenderer, FlatStore};
use spinext_core::{
    Error, FillRule, FlatPath, Frame, Placed, PreparedFill, RasterId, RasterValue, Renderer,
    Target, TileSize,
};
use spinext_cpu::CpuRenderer;
use spinext_testkit::flat_renderer::{
    FlatReport, check_flat_all, check_flat_errors, check_flat_frames, check_flat_rasters,
    check_flat_uploads,
};

/// Every shared case on `cpu`.
///
/// Mutations caught: any of the faults of [`Faulty`] in `cpu` itself.
#[test]
#[ignore = "g1"]
fn shared_cases() {
    let report = check_flat_all(
        &mut CpuRenderer::new(),
        &mut CpuRenderer::new(),
        &mut CpuRenderer::new(),
    );
    assert!(report.passed(), "{report}");
    assert!(report.cases > 500, "{report}");
}

/// From `FlatStore::starting_at(u32::MAX - 1)`, one upload gets
/// `FlatId(u32::MAX - 1)` and the next is `FlatIdsExhausted`.
///
/// Mutations caught: `cpu` not using its store's ids; exhaustion not
/// checked (the id wraps to 0).
#[test]
#[ignore = "g1"]
fn ids_exhausted() {
    let mut r = CpuRenderer::new();
    *r.flat_store_mut() = FlatStore::starting_at(u32::MAX - 1);
    let f = square();
    assert_eq!(r.upload_flat(&f), Ok(FlatId(u32::MAX - 1)));
    assert_eq!(r.upload_flat(&f), Err(Error::FlatIdsExhausted));
}

/// The square (0, 0), (10, 0), (10, 10), (0, 10).
fn square() -> FlatPath {
    FlatPath {
        rule: FillRule::NonZero,
        level: 1.0,
        bbox: [-1.0, 1.0, -1.0, 1.0],
        origin: [0.0, 0.0],
        half_extent: 1.0,
        exp: 0,
        q_max: [10, 10],
        points: vec![[0, 0], [10, 0], [10, 10], [0, 10]],
        subpath_ends: vec![4],
    }
}

/// One fault of [`Faulty`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    /// None: `Faulty` is `cpu`.
    None,
    /// An upload after a release returns the released id.
    ReuseId,
    /// `rasterize_placed` and `rasterize_placed_all` add one subpixel to
    /// t's x (C_x + 2^39).
    WrongT,
    /// `rasterize_placed_all` rasterizes the pairs one at a time,
    /// keeping those before a failing one.
    RetainOnFailure,
    /// `rasterize_placed` rasterizes an empty fill where `cpu` refuses
    /// the placement.
    NoRefusal,
}

/// `cpu` behind its own flat ids, with one fault.
struct Faulty {
    inner: CpuRenderer,
    fault: Fault,
    /// Our ids to `cpu`'s.
    ids: BTreeMap<FlatId, FlatId>,
    next: u32,
    released: Vec<FlatId>,
}

impl Faulty {
    fn new(fault: Fault) -> Self {
        Self {
            inner: CpuRenderer::new(),
            fault,
            ids: BTreeMap::new(),
            next: 0,
            released: Vec::new(),
        }
    }

    fn inner_id(&self, id: FlatId) -> Result<FlatId, Error> {
        self.ids.get(&id).copied().ok_or(Error::UnknownFlat(id))
    }

    fn placed(&self, p: &Placed) -> Placed {
        let mut p = *p;
        if self.fault == Fault::WrongT {
            p.c[0] += 1 << 39;
        }
        p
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
        let inner = self.inner.upload_flat(flat)?;
        let id = match self.released.pop() {
            Some(old) if self.fault == Fault::ReuseId => old,
            _ => {
                let id = FlatId(self.next);
                self.next += 1;
                id
            }
        };
        self.ids.insert(id, inner);
        Ok(id)
    }

    fn rasterize_placed(&mut self, flat: FlatId, placed: &Placed) -> Result<RasterId, Error> {
        let inner = self.inner_id(flat)?;
        let p = self.placed(placed);
        match self.inner.rasterize_placed(inner, &p) {
            Err(Error::PlacedOutOfRange) if self.fault == Fault::NoRefusal => {
                self.inner.rasterize(&PreparedFill {
                    segments: Vec::new(),
                    rule: FillRule::NonZero,
                })
            }
            got => got,
        }
    }

    fn rasterize_placed_all(&mut self, fills: &[(FlatId, Placed)]) -> Result<Vec<RasterId>, Error> {
        if self.fault == Fault::RetainOnFailure {
            return fills
                .iter()
                .map(|(f, p)| self.rasterize_placed(*f, p))
                .collect();
        }
        let mut inner = Vec::with_capacity(fills.len());
        for (f, p) in fills {
            inner.push((self.inner_id(*f)?, self.placed(p)));
        }
        self.inner.rasterize_placed_all(&inner)
    }

    fn release_flat(&mut self, flat: FlatId) -> Result<(), Error> {
        let inner = self.inner_id(flat)?;
        self.inner.release_flat(inner)?;
        self.ids.remove(&flat);
        self.released.push(flat);
        Ok(())
    }

    fn flat_bytes(&self, flat: FlatId) -> Result<u64, Error> {
        self.inner.flat_bytes(self.inner_id(flat)?)
    }
}

/// Requires `report` to have found a failure of `check`.
#[track_caller]
fn assert_fails(report: &FlatReport, check: &str) {
    assert!(
        report.failures.iter().any(|f| f.check == check),
        "the {check} check missed the fault: {report}"
    );
}

/// `Faulty` without a fault passes every check, so the failures below
/// are the faults'.
///
/// Mutations caught: a check failing an honest renderer.
#[test]
#[ignore = "g1"]
fn the_faultless_wrapper_passes() {
    let report = check_flat_all(
        &mut Faulty::new(Fault::None),
        &mut Faulty::new(Fault::None),
        &mut CpuRenderer::new(),
    );
    assert!(report.passed(), "{report}");
}

/// `check_flat_uploads` reports an id reused after a release.
#[test]
#[ignore = "g1"]
fn uploads_catch_a_reused_id() {
    assert_fails(
        &check_flat_uploads(&mut Faulty::new(Fault::ReuseId)),
        "uploads",
    );
}

/// `check_flat_errors` reports a failing `rasterize_placed_all` that
/// retains the pairs before the bad one.
#[test]
#[ignore = "g1"]
fn errors_catch_a_retained_fill() {
    let report = check_flat_errors(
        &mut Faulty::new(Fault::RetainOnFailure),
        &mut Faulty::new(Fault::RetainOnFailure),
    );
    assert_fails(&report, "errors");
}

/// `check_flat_errors` reports a missing refusal.
#[test]
#[ignore = "g1"]
fn errors_catch_a_missing_refusal() {
    let report = check_flat_errors(
        &mut Faulty::new(Fault::NoRefusal),
        &mut Faulty::new(Fault::NoRefusal),
    );
    assert_fails(&report, "errors");
}

/// `check_flat_rasters` reports a wrong t.
#[test]
#[ignore = "g1"]
fn rasters_catch_a_wrong_t() {
    let report = check_flat_rasters(&mut Faulty::new(Fault::WrongT), &mut CpuRenderer::new(), 1);
    assert_fails(&report, "rasters");
}

/// `check_flat_frames` reports a wrong t in a frame's flat fills.
#[test]
#[ignore = "g1"]
fn frames_catch_a_wrong_t() {
    let report = check_flat_frames(&mut Faulty::new(Fault::WrongT), &mut CpuRenderer::new(), 1);
    assert_fails(&report, "frames");
}
