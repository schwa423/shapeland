// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/017 step g1-t, the layer (g6): "The API", item
//! "`spinext-retain`", and "Testing plan" item "Layer", against a
//! `FlatRenderer` stub failing on demand ([`Stub`]):
//!
//! - `begin_frame`'s levels from `None` and across both thresholds; the
//!   pending level made current by `commit_flat` or plain `commit`,
//!   discarded by `abandon` or a failed commit, kept by a frame with no
//!   `begin_frame`; the panics the text names.
//! - `request_with` and `Flats::request_flat`: a miss is the frame's next
//!   pending upload, a path twice in a frame one upload, a hit `Held`
//!   without calling `make`, the map keyed by (path, level).
//! - `commit_flat`: uploads, then prepared misses, then placed misses; a
//!   level change retires the old level's flats, released by
//!   `release_due_flat`; failing at upload, at `rasterize_all` and at
//!   `rasterize_placed_all`, everything as before the frame; a successful
//!   one's `CommittedFlats`, and `Committed` counting prepared misses
//!   only.
//! - `take_all_flats`, `forget_all`, `flats_held`, `flat_bytes_held`.
//!
//! Every test is ignored until step g6 implements the layer's flat API
//! (`#[ignore = "g6"]`).
//!
//! Each test's comment names the mutation it is meant to catch.

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Error, FillRule, FlatPath, Frame, Intermediates, Path, Placed, PreparedFill, RasterBytes,
    RasterId, RasterValue, Renderer, Segment, Target, TileSize, TimelineValue, flatten,
};
use spinext_retain::{CommittedFlats, FlatRef, Layer, Make, Want};

/// A renderer that issues ids, holds sets of them, checks every release
/// and fails one call on demand. It rasterizes nothing.
#[derive(Default)]
struct Stub {
    next_raster: u32,
    rasters: BTreeSet<RasterId>,
    next_flat: u32,
    /// Each held flat's `flat_bytes`, 8·n + 4·subpaths.
    flats: BTreeMap<FlatId, u64>,
    /// Upload calls made.
    uploads: usize,
    /// Fail the upload call of this index (0 the first).
    fail_upload: Option<usize>,
    fail_rasterize_all: bool,
    fail_placed_all: bool,
    /// Each `rasterize_placed_all` call's handles.
    placed_calls: Vec<Vec<FlatId>>,
    completed: u64,
}

impl Stub {
    fn new_raster(&mut self) -> RasterId {
        let id = RasterId(self.next_raster);
        self.next_raster += 1;
        self.rasters.insert(id);
        id
    }

    /// The ids it holds, rasters and flats.
    fn held(&self) -> (BTreeSet<RasterId>, BTreeSet<FlatId>) {
        (self.rasters.clone(), self.flats.keys().copied().collect())
    }
}

impl Renderer for Stub {
    fn name(&self) -> &str {
        "stub"
    }

    fn rasterize(&mut self, _fill: &PreparedFill) -> Result<RasterId, Error> {
        Ok(self.new_raster())
    }

    fn rasterize_all(&mut self, fills: &[PreparedFill]) -> Result<Vec<RasterId>, Error> {
        if self.fail_rasterize_all {
            return Err(Error::TooManySegments { count: 0 });
        }
        Ok(fills.iter().map(|_| self.new_raster()).collect())
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        if self.rasters.remove(&raster) {
            Ok(())
        } else {
            Err(Error::UnknownRaster {
                raster,
                instance: None,
            })
        }
    }

    fn raster_value(&mut self, _raster: RasterId) -> Result<RasterValue, Error> {
        panic!("the layer reads no raster value")
    }

    fn render(
        &mut self,
        _frame: &Frame,
        _tile: TileSize,
        _target: &mut Target,
    ) -> Result<(), Error> {
        panic!("the layer renders nothing")
    }
}

impl Intermediates for Stub {
    fn completed(&self) -> TimelineValue {
        TimelineValue::new(self.completed)
    }

    fn ready_at(&self, _raster: RasterId) -> Result<Option<TimelineValue>, Error> {
        Ok(Some(TimelineValue::ZERO))
    }

    fn wait_until(&self, _value: TimelineValue) {}

    fn bytes(&self, _raster: RasterId) -> Result<RasterBytes, Error> {
        Ok(RasterBytes {
            bytes: 0,
            exact: true,
        })
    }
}

impl FlatRenderer for Stub {
    fn upload_flat(&mut self, flat: &FlatPath) -> Result<FlatId, Error> {
        let call = self.uploads;
        self.uploads += 1;
        if self.fail_upload == Some(call) {
            return Err(Error::FlatIdsExhausted);
        }
        let n = flat.segment_count() as u64;
        let mut start = 0;
        let mut subpaths = 0u64;
        for &end in &flat.subpath_ends {
            if end - start >= 2 {
                subpaths += 1;
            }
            start = end;
        }
        let id = FlatId(self.next_flat);
        self.next_flat += 1;
        self.flats.insert(id, 8 * n + 4 * subpaths);
        Ok(id)
    }

    fn rasterize_placed(&mut self, flat: FlatId, _placed: &Placed) -> Result<RasterId, Error> {
        if !self.flats.contains_key(&flat) {
            return Err(Error::UnknownFlat(flat));
        }
        Ok(self.new_raster())
    }

    fn rasterize_placed_all(&mut self, fills: &[(FlatId, Placed)]) -> Result<Vec<RasterId>, Error> {
        self.placed_calls.push(fills.iter().map(|f| f.0).collect());
        if self.fail_placed_all {
            return Err(Error::PlacedOutOfRange);
        }
        if let Some(&(f, _)) = fills.iter().find(|(f, _)| !self.flats.contains_key(f)) {
            return Err(Error::UnknownFlat(f));
        }
        Ok(fills.iter().map(|_| self.new_raster()).collect())
    }

    fn release_flat(&mut self, flat: FlatId) -> Result<(), Error> {
        self.flats
            .remove(&flat)
            .map(|_| ())
            .ok_or(Error::UnknownFlat(flat))
    }

    fn flat_bytes(&self, flat: FlatId) -> Result<u64, Error> {
        self.flats
            .get(&flat)
            .copied()
            .ok_or(Error::UnknownFlat(flat))
    }
}

/// A = 2^39·I, C = 0. The layer does not look at a `Placed`.
const UNIT: Placed = Placed {
    a: [1 << 39, 0, 0, 1 << 39],
    c: [0, 0],
};

/// Path `k`: a triangle of its own size, with a curve so that its
/// flattening depends on the level.
fn path_of(k: u64) -> Path {
    let s = 2.0 + k as f64;
    let mut p = Path::new();
    p.move_to(0.0, 0.0)
        .line_to(s, 0.0)
        .quad_to(
            spinext_core::Point::new(s, s),
            spinext_core::Point::new(0.0, s),
        )
        .close();
    p
}

/// A prepared fill the stub accepts.
fn good() -> PreparedFill {
    PreparedFill {
        segments: vec![Segment::new(0, 0, 32, 32)],
        rule: FillRule::NonZero,
    }
}

type L = Layer<u8>;

/// Requests `key` as a placed miss of path `path` (counting `make`'s
/// calls in `calls`), returning its want and the `FlatRef` the frame gave.
fn request_placed(layer: &mut L, key: u8, path: u64, calls: &mut usize) -> (Want, Option<FlatRef>) {
    let mut got = None;
    let want = layer
        .request_with(key, |_, flats| {
            let (r, _) = flats.request_flat(path, |level| {
                *calls += 1;
                flatten(&path_of(path), FillRule::NonZero, level)
            })?;
            got = Some(match r {
                FlatRef::Held(id) => FlatRef::Held(id),
                FlatRef::Pending(i) => FlatRef::Pending(i),
            });
            Ok::<_, Error>((Make::Placed(r, UNIT), ()))
        })
        .expect("the request succeeds");
    (want, got)
}

/// Requests `key` as a prepared miss.
fn request_prepared(layer: &mut L, key: u8) -> Want {
    layer
        .request_with(key, |_, _| Ok::<_, Error>((Make::Prepared(good()), ())))
        .expect("the request succeeds")
}

fn is_pending(r: &Option<FlatRef>, i: u32) -> bool {
    matches!(r, Some(FlatRef::Pending(j)) if *j == i)
}

fn is_held(r: &Option<FlatRef>) -> Option<FlatId> {
    match r {
        Some(FlatRef::Held(id)) => Some(*id),
        _ => None,
    }
}

/// A layer at level 4 holding keys 1 to 3 (paths 7, 7 and 8, placed) and
/// key 4 (prepared), committed by `commit_flat`.
fn layer_at_four(r: &mut Stub) -> L {
    let mut layer = L::new();
    assert_eq!(layer.begin_frame(3.0).to_bits(), 4f64.to_bits());
    let mut calls = 0;
    request_placed(&mut layer, 1, 7, &mut calls);
    request_placed(&mut layer, 2, 7, &mut calls);
    request_placed(&mut layer, 3, 8, &mut calls);
    request_prepared(&mut layer, 4);
    layer.commit_flat(r).expect("the stub accepts the frame");
    layer
}

/// `level()` is `None` on a new layer and after a frame begun but not
/// committed; the first `begin_frame` gives the smallest power of two at
/// least its norm; `commit_flat` makes it current.
///
/// Mutations caught: `level()` returning the pending level before the
/// commit; the first level rounded down or not rounded; `commit_flat`
/// not making the pending level current.
#[test]
#[ignore = "g6"]
fn levels_from_none() {
    for (norm, want) in [(3.0, 4.0), (4.0, 4.0), (0.3, 0.5), (1000.5, 1024.0)] {
        let mut r = Stub::default();
        let mut layer = L::new();
        assert_eq!(layer.level(), None);
        assert_eq!(
            layer.begin_frame(norm).to_bits(),
            f64::to_bits(want),
            "{norm}"
        );
        assert_eq!(layer.level(), None, "{norm}: pending only");
        layer.commit_flat(&mut r).expect("an empty frame commits");
        assert_eq!(layer.level(), Some(want), "{norm}");
    }
}

/// From the current level ℓ = 4: a norm in (ℓ/4, ℓ] keeps ℓ; at most ℓ/4
/// gives the smallest power of two at least it; past ℓ gives the
/// smallest power of two at least it. Each probe is abandoned, which
/// leaves ℓ current.
///
/// Mutations caught: no hysteresis (2 gives 2); the coarser test with <
/// for ≤ ℓ/4 (1 keeps 4); the finer test with ≥ for > ℓ (4 gives 8);
/// `abandon` keeping the pending level; powers of four.
#[test]
#[ignore = "g6"]
fn levels_across_both_thresholds() {
    let mut r = Stub::default();
    let mut layer = L::new();
    layer.begin_frame(3.0);
    layer.commit_flat(&mut r).expect("an empty frame commits");
    let l = 4.0f64;
    for (norm, want) in [
        (l, l),
        (l * 0.5, l),
        (l * 0.3, l),
        (f64::from_bits((l / 4.0).to_bits() + 1), l),
        (l / 4.0, l / 4.0),
        (l / 5.0, l / 4.0),
        (l / 8.0, l / 8.0),
        (l / 8.0 * 1.0001, l / 4.0),
        (f64::from_bits(l.to_bits() + 1), 2.0 * l),
        (l * 1.5, 2.0 * l),
        (l * 2.0, 2.0 * l),
        (l * 3.0, 4.0 * l),
    ] {
        let got = layer.begin_frame(norm);
        assert_eq!(
            got.to_bits(),
            want.to_bits(),
            "norm {norm}: {got}, want {want}"
        );
        layer.abandon();
        assert_eq!(layer.level(), Some(l), "norm {norm}: abandoned");
    }
}

/// Plain `commit` makes the pending level current too; a frame with no
/// `begin_frame` keeps the current level, under either commit.
///
/// Mutations caught: only `commit_flat` promoting the level; a frame
/// without `begin_frame` setting the level to `None` or reusing the last
/// pending one.
#[test]
#[ignore = "g6"]
fn plain_commit_and_no_begin_frame() {
    let mut r = Stub::default();
    let mut layer = L::new();
    layer.begin_frame(3.0);
    request_prepared(&mut layer, 1);
    layer.commit(&mut r).expect("the stub accepts the fill");
    assert_eq!(layer.level(), Some(4.0));
    layer.begin_frame(20.0);
    layer.abandon();
    request_prepared(&mut layer, 2);
    layer.commit(&mut r).expect("commits");
    assert_eq!(layer.level(), Some(4.0), "commit without begin_frame");
    request_prepared(&mut layer, 3);
    layer.commit_flat(&mut r).expect("commits");
    assert_eq!(layer.level(), Some(4.0), "commit_flat without begin_frame");
}

/// `begin_frame` panics on a norm not finite and positive.
///
/// Mutations caught: the check missing (a NaN norm gives a NaN level),
/// or accepting 0.
#[test]
#[ignore = "g6"]
fn begin_frame_panics_on_a_bad_norm() {
    // A good norm returns, so that the panics below are the check's.
    assert_eq!(L::new().begin_frame(3.0).to_bits(), 4f64.to_bits());
    for norm in [0.0, -0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut layer = L::new();
        let r = catch_unwind(AssertUnwindSafe(|| layer.begin_frame(norm)));
        assert!(r.is_err(), "begin_frame({norm}) returned");
    }
}

/// `request_flat` panics in a frame without `begin_frame`; plain
/// `commit` panics on a frame holding a `Make::Placed`.
///
/// Mutations caught: `request_flat` using the current level, or 0, when
/// no frame level was given; `commit` dropping the placed misses.
#[test]
#[ignore = "g6"]
fn caller_bugs_panic() {
    let mut r = Stub::default();
    let mut layer = L::new();
    layer.begin_frame(3.0);
    layer.commit_flat(&mut r).expect("commits");
    let mut calls = 0;
    let got = catch_unwind(AssertUnwindSafe(|| {
        request_placed(&mut layer, 1, 7, &mut calls);
    }));
    assert!(got.is_err(), "request_flat without begin_frame returned");

    let mut layer = L::new();
    layer.begin_frame(3.0);
    request_placed(&mut layer, 1, 7, &mut calls);
    let got = catch_unwind(AssertUnwindSafe(|| layer.commit(&mut r)));
    assert!(got.is_err(), "commit of a placed miss returned");
}

/// A frame's flat misses: the first path `Pending(0)`, the same path for
/// another key `Pending(0)` again with one `make` call, another path
/// `Pending(1)`; `commit_flat` uploads each once, in order, then makes
/// one `rasterize_placed_all` naming the uploaded ids for the three
/// keys; `Committed` counts the one prepared miss and `CommittedFlats`
/// the three placed misses, their segments and the two uploads; the next
/// frame at the same level gets `Held` with no `make` call, and its
/// `CommittedFlats` counts no upload; `flats_held` and `flat_bytes_held`
/// count the two paths.
///
/// Mutations caught: `Committed` counting placed misses too;
/// `placed_segments` counting each path once rather than each miss;
/// `uploaded` counting requests; one upload per request instead of per path;
/// `Pending(i)` resolved to the wrong upload; a hit calling `make`; the
/// flat map keyed by path alone (see [`level_change_retires_flats`]).
#[test]
#[ignore = "g6"]
fn flat_hits_and_misses() {
    let mut r = Stub::default();
    let mut layer = L::new();
    layer.begin_frame(3.0);
    let mut calls = 0;
    let (_, a) = request_placed(&mut layer, 1, 7, &mut calls);
    let (_, b) = request_placed(&mut layer, 2, 7, &mut calls);
    let (_, c) = request_placed(&mut layer, 3, 8, &mut calls);
    assert!(is_pending(&a, 0) && is_pending(&b, 0) && is_pending(&c, 1));
    assert_eq!(calls, 2, "make once per path");
    request_prepared(&mut layer, 4);
    let n = |k: u64| {
        flatten(&path_of(k), FillRule::NonZero, 4.0)
            .expect("flattens")
            .segment_count()
    };
    let (committed, flats) = layer.commit_flat(&mut r).expect("commits");
    assert_eq!(committed.rasters.len(), 4);
    assert_eq!(
        (committed.prepared, committed.segments),
        (1, 1),
        "Committed counts the prepared miss only"
    );
    assert_eq!(
        flats,
        CommittedFlats {
            placed: 3,
            placed_segments: 2 * n(7) + n(8),
            uploaded: 2,
        }
    );
    assert_eq!(r.flats.len(), 2, "one upload per path");
    assert_eq!(r.placed_calls, [vec![FlatId(0), FlatId(0), FlatId(1)]]);
    assert_eq!(layer.flats_held(), 2);
    let bytes: u64 = r.flats.values().sum();
    assert_eq!(layer.flat_bytes_held(&r), Ok(bytes));

    layer.begin_frame(3.5);
    let (_, held) = request_placed(&mut layer, 5, 7, &mut calls);
    assert_eq!(is_held(&held), Some(FlatId(0)), "a hit");
    assert_eq!(calls, 2, "a hit calls no make");
    let (_, flats) = layer.commit_flat(&mut r).expect("commits");
    assert_eq!(r.flats.len(), 2, "no upload for a hit");
    assert_eq!(
        flats,
        CommittedFlats {
            placed: 1,
            placed_segments: n(7),
            uploaded: 0,
        }
    );
}

/// A frame at a new level misses on a path held at the old one, and its
/// commit retires the old level's flats, tagged as rasters are:
/// `release_due_flat` releases nothing before the tag completes, then
/// the unrequested rasters and the old flats, counting both.
///
/// Mutations caught: the flat map keyed by path alone (a hit at the new
/// level); old flats released at once rather than retired; retired
/// flats never released, or released before their tag completes; the
/// count leaving out the flats.
#[test]
#[ignore = "g6"]
fn level_change_retires_flats() {
    let mut r = Stub::default();
    let mut layer = layer_at_four(&mut r);
    let old: BTreeSet<FlatId> = r.flats.keys().copied().collect();
    layer.issued(TimelineValue::new(5));
    assert_eq!(layer.begin_frame(5.0).to_bits(), 8f64.to_bits());
    let mut calls = 0;
    let (_, got) = request_placed(&mut layer, 9, 7, &mut calls);
    assert!(is_pending(&got, 0), "a miss at the new level");
    assert_eq!(calls, 1);
    layer.commit_flat(&mut r).expect("commits");
    assert_eq!(layer.level(), Some(8.0));
    assert_eq!(layer.flats_held(), 1);
    r.completed = 4;
    assert_eq!(layer.release_due_flat(&mut r), Ok(0), "tag 5 not complete");
    r.completed = 5;
    // Keys 1 to 4's rasters and the two old flats.
    assert_eq!(layer.release_due_flat(&mut r), Ok(6));
    for f in &old {
        assert!(!r.flats.contains_key(f), "{f:?} not released");
    }
    assert_eq!(r.flats.len(), 1);
}

/// `commit_flat` failing at its second upload, at `rasterize_all` and at
/// `rasterize_placed_all` leaves everything as before the frame: the
/// renderer's held ids (what this commit obtained released), `level()`,
/// `flats_held`, `take_retired` (one raster retired by an earlier
/// frame), and the flat map (the next frame hits the old paths without
/// `make`).
///
/// Mutations caught: the first upload not released on a later failure;
/// the rasters of `rasterize_all` not released when
/// `rasterize_placed_all` fails; the pending level made current before
/// the calls; `Pending` uploads kept in the flat map; the retirees
/// replaced or dropped.
#[test]
#[ignore = "g6"]
fn failed_commit_flat_unwinds() {
    for point in ["upload", "rasterize_all", "rasterize_placed_all"] {
        let mut r = Stub::default();
        let mut layer = layer_at_four(&mut r);
        // A frame that retires key 4's raster.
        let mut calls = 0;
        layer.begin_frame(3.0);
        request_placed(&mut layer, 1, 7, &mut calls);
        request_placed(&mut layer, 2, 7, &mut calls);
        request_placed(&mut layer, 3, 8, &mut calls);
        layer.commit_flat(&mut r).expect("commits");
        let before = r.held();
        let flats = layer.flats_held();

        match point {
            "upload" => r.fail_upload = Some(r.uploads + 1),
            "rasterize_all" => r.fail_rasterize_all = true,
            _ => r.fail_placed_all = true,
        }
        assert_eq!(layer.begin_frame(20.0).to_bits(), 32f64.to_bits());
        request_placed(&mut layer, 11, 21, &mut calls);
        request_placed(&mut layer, 12, 22, &mut calls);
        request_prepared(&mut layer, 13);
        assert!(
            layer.commit_flat(&mut r).is_err(),
            "{point}: the stub fails"
        );
        assert_eq!(r.held(), before, "{point}: the renderer's ids");
        assert_eq!(layer.level(), Some(4.0), "{point}: the level");
        assert_eq!(layer.flats_held(), flats, "{point}: flats held");
        assert_eq!(layer.take_retired().len(), 1, "{point}: the retirees");
        r.fail_upload = None;
        r.fail_rasterize_all = false;
        r.fail_placed_all = false;
        let calls_before = calls;
        layer.begin_frame(3.0);
        let (_, got) = request_placed(&mut layer, 14, 7, &mut calls);
        assert!(is_held(&got).is_some(), "{point}: the old path is held");
        assert_eq!(calls, calls_before, "{point}: no make for a held path");
        layer.abandon();
    }
}

/// `take_all_flats` returns the held flats then the retired ones and
/// sets the level to `None`; `forget_all` forgets flats, flat retirees
/// and the level; `flats_held` and `flat_bytes_held` follow.
///
/// Mutations caught: `take_all_flats` leaving out the retired flats, or
/// keeping the level; `forget_all` keeping flats or the level;
/// `flat_bytes_held` counting retired flats.
#[test]
#[ignore = "g6"]
fn take_all_flats_and_forget_all() {
    let mut r = Stub::default();
    let mut layer = layer_at_four(&mut r);
    let old: BTreeSet<FlatId> = r.flats.keys().copied().collect();
    layer.begin_frame(20.0);
    let mut calls = 0;
    request_placed(&mut layer, 9, 30, &mut calls);
    layer.commit_flat(&mut r).expect("commits");
    let held: BTreeSet<FlatId> = r
        .flats
        .keys()
        .copied()
        .filter(|f| !old.contains(f))
        .collect();
    assert_eq!(layer.flats_held(), 1);
    assert_eq!(
        layer.flat_bytes_held(&r),
        Ok(r.flats[held.first().unwrap()])
    );
    let all = layer.take_all_flats();
    assert_eq!(all.len(), 3);
    assert_eq!(
        all[..1].iter().copied().collect::<BTreeSet<_>>(),
        held,
        "held first"
    );
    assert_eq!(
        all[1..].iter().copied().collect::<BTreeSet<_>>(),
        old,
        "then retired"
    );
    assert_eq!(layer.level(), None);
    assert_eq!(layer.flats_held(), 0);

    let mut r = Stub::default();
    let mut layer = layer_at_four(&mut r);
    layer.forget_all();
    assert_eq!(layer.level(), None);
    assert_eq!(layer.flats_held(), 0);
    assert!(layer.take_all_flats().is_empty());
}
