// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/018 step h2-t, the layer (h2): section 3 ("Validation done
//! twice"), `Flats::request_flat_checked`, `Make::PlacedChecked` and
//! `commit_flat`'s two batch calls, against a renderer that records
//! every call ([`Rec`]) and rasterizes nothing.
//!
//! - `all_checked_frame_makes_one_checked_call`: a frame whose placed
//!   misses are all `Make::PlacedChecked` makes one
//!   `rasterize_checked_all`, in request order, and no
//!   `rasterize_placed_all`.
//! - `mixed_frame_makes_one_placed_call`: a frame mixing both kinds makes
//!   one `rasterize_placed_all` in request order, the checked ones
//!   unwrapped by `placed()`, and no `rasterize_checked_all`.
//! - `unchecked_frame_makes_todays_call`: a frame of `Make::Placed`
//!   misses makes one `rasterize_placed_all`, as before h2.
//! - `uploads_go_through_upload_checked`: every pending upload, from
//!   `request_flat` or `request_flat_checked`, is one `upload_checked` of
//!   the path and the figures `validate_flat` gives it; no `upload_flat`.
//! - `witness_at_another_level_is_refused`: a witness whose level differs
//!   from the frame's (by one bit either way, or by a factor of two) is
//!   `Error::InvalidFlatPath`, and nothing is held: the frame's next
//!   request of the path is upload 0, the commit uploads only it, and
//!   after a frame of refusals alone the layer holds nothing and the
//!   next frame misses.
//! - `kept_level_return_refuses_another_level`: at levels kept 2, on a
//!   return to the kept level, a witness at the current level or one bit
//!   off the kept level is refused, nothing held.
//!
//! Which call a frame without placed misses makes is not asserted
//! (section 3 does not say).
//!
//! Every test needs h2's code and is ignored until then
//! (`#[ignore = "h2"]`).
//!
//! Each test's comment names the mutation it is meant to catch.

use std::collections::{BTreeMap, BTreeSet};

use spinext_core::flat::{CheckedFlat, CheckedPlaced, FlatFigures, place_figures, validate_flat};
use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Error, FillRule, FlatPath, Frame, Intermediates, Path, Placed, PreparedFill, RasterBytes,
    RasterId, RasterValue, Renderer, Segment, Target, TileSize, TimelineValue, Transform, flatten,
};
use spinext_retain::{FlatRef, Layer, Make, Want};

/// One call [`Rec`] received.
#[derive(Clone, Debug, PartialEq)]
enum Call {
    /// `upload_flat` of this path.
    Upload(FlatPath),
    /// `upload_checked` of this path, with the witness's figures.
    UploadChecked(FlatPath, FlatFigures),
    /// `rasterize_all` of this many fills.
    RasterizeAll(usize),
    /// `rasterize_placed_all` of these pairs.
    PlacedAll(Vec<(FlatId, Placed)>),
    /// `rasterize_checked_all` of these pairs.
    CheckedAll(Vec<(FlatId, CheckedPlaced)>),
}

/// A renderer that issues ids 0, 1, 2, ... of each kind, holds them,
/// checks every release and records every call but releases. Neither
/// default body of the checked methods runs: both are overridden to
/// record themselves.
#[derive(Default)]
struct Rec {
    calls: Vec<Call>,
    next_raster: u32,
    rasters: BTreeSet<RasterId>,
    next_flat: u32,
    /// Each held flat's `flat_bytes`.
    flats: BTreeMap<FlatId, u64>,
}

impl Rec {
    fn new_raster(&mut self) -> RasterId {
        let id = RasterId(self.next_raster);
        self.next_raster += 1;
        self.rasters.insert(id);
        id
    }

    fn new_flat(&mut self, f: &FlatPath) -> FlatId {
        let id = FlatId(self.next_flat);
        self.next_flat += 1;
        self.flats.insert(id, 8 * f.segment_count() as u64);
        id
    }

    fn rasters_for(&mut self, flats: &[FlatId]) -> Result<Vec<RasterId>, Error> {
        if let Some(&f) = flats.iter().find(|f| !self.flats.contains_key(f)) {
            return Err(Error::UnknownFlat(f));
        }
        Ok(flats.iter().map(|_| self.new_raster()).collect())
    }

    /// The calls but uploads and `rasterize_all`: the placed batches.
    fn batches(&self) -> Vec<&Call> {
        self.calls
            .iter()
            .filter(|c| matches!(c, Call::PlacedAll(_) | Call::CheckedAll(_)))
            .collect()
    }

    /// The upload calls.
    fn uploads(&self) -> Vec<&Call> {
        self.calls
            .iter()
            .filter(|c| matches!(c, Call::Upload(_) | Call::UploadChecked(..)))
            .collect()
    }
}

impl Renderer for Rec {
    fn name(&self) -> &str {
        "recording stub"
    }

    fn rasterize(&mut self, _fill: &PreparedFill) -> Result<RasterId, Error> {
        Ok(self.new_raster())
    }

    fn rasterize_all(&mut self, fills: &[PreparedFill]) -> Result<Vec<RasterId>, Error> {
        self.calls.push(Call::RasterizeAll(fills.len()));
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

impl Intermediates for Rec {
    fn completed(&self) -> TimelineValue {
        TimelineValue::ZERO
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

impl FlatRenderer for Rec {
    fn upload_flat(&mut self, flat: &FlatPath) -> Result<FlatId, Error> {
        self.calls.push(Call::Upload(flat.clone()));
        Ok(self.new_flat(flat))
    }

    fn rasterize_placed(&mut self, _flat: FlatId, _placed: &Placed) -> Result<RasterId, Error> {
        panic!("the layer rasterizes placed misses in batches")
    }

    fn rasterize_placed_all(&mut self, fills: &[(FlatId, Placed)]) -> Result<Vec<RasterId>, Error> {
        self.calls.push(Call::PlacedAll(fills.to_vec()));
        let flats: Vec<FlatId> = fills.iter().map(|f| f.0).collect();
        self.rasters_for(&flats)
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

    fn upload_checked(&mut self, flat: &CheckedFlat) -> Result<FlatId, Error> {
        self.calls
            .push(Call::UploadChecked(flat.path().clone(), *flat.figures()));
        Ok(self.new_flat(flat.path()))
    }

    fn rasterize_checked_all(
        &mut self,
        fills: &[(FlatId, CheckedPlaced)],
    ) -> Result<Vec<RasterId>, Error> {
        self.calls.push(Call::CheckedAll(fills.to_vec()));
        let flats: Vec<FlatId> = fills.iter().map(|f| f.0).collect();
        self.rasters_for(&flats)
    }
}

/// A = 2^39·I, C = 0. The layer does not look at a `Placed`; `Rec`
/// records it.
const UNIT: Placed = Placed {
    a: [1 << 39, 0, 0, 1 << 39],
    c: [0, 0],
};

/// An unchecked placement told apart by `j`: UNIT with C_x = j.
fn unchecked(j: i64) -> Placed {
    Placed {
        a: UNIT.a,
        c: [j, 0],
    }
}

/// Path `k`: a closed polygon of k + 3 vertices on a circle of radius
/// 2 + k, lines only, so its n is k + 3 at every level.
fn path_of(k: u64) -> Path {
    let r = 2.0 + k as f64;
    let v = k + 3;
    let mut p = Path::new();
    for i in 0..v {
        let a = std::f64::consts::TAU * i as f64 / v as f64;
        let (x, y) = (r * a.cos(), r * a.sin());
        if i == 0 {
            p.move_to(x, y);
        } else {
            p.line_to(x, y);
        }
    }
    p.close();
    p
}

/// Path `k` flattened at `level`.
fn flat_at(k: u64, level: f64) -> FlatPath {
    flatten(&path_of(k), FillRule::NonZero, level).expect("flattens")
}

/// The witness of path `k` at `level`.
fn checked_at(k: u64, level: f64) -> CheckedFlat {
    CheckedFlat::new(flat_at(k, level)).expect("valid")
}

/// The witness of `fig` placed at M = I, t = (j, 1/4): in range for
/// every path here.
fn witness(fig: &FlatFigures, j: u32) -> CheckedPlaced {
    let p = place_figures(fig, Transform::IDENTITY, [f64::from(j), 0.25]).expect("places");
    CheckedPlaced::new(fig, p).expect("in range")
}

/// A prepared fill `Rec` accepts.
fn good() -> PreparedFill {
    PreparedFill {
        segments: vec![Segment::new(0, 0, 32, 32)],
        rule: FillRule::NonZero,
    }
}

/// The next f64 up and down.
fn up(v: f64) -> f64 {
    f64::from_bits(v.to_bits() + 1)
}
fn down(v: f64) -> f64 {
    f64::from_bits(v.to_bits() - 1)
}

type L = Layer<u8>;

/// How a request gets its flat path.
#[derive(Clone, Copy)]
enum Via {
    /// `request_flat`, flattening at the frame's level.
    Plain,
    /// `request_flat_checked`, the witness at the frame's level.
    Checked,
}

/// How a request places it.
#[derive(Clone, Copy)]
enum As {
    /// `Make::Placed(r, unchecked(j))`.
    Placed(i64),
    /// `Make::PlacedChecked(r, witness(fig, j))`.
    Checked(u32),
}

/// Requests `key` as a placed miss of path `path`, counting `make`'s
/// calls in `makes`: the want, the `FlatRef` given, and the placement
/// made (the witness's `placed()` for `As::Checked`).
fn request(
    layer: &mut L,
    key: u8,
    path: u64,
    via: Via,
    how: As,
    makes: &mut usize,
) -> (Want, FlatRef, Placed) {
    let mut got = None;
    let want = layer
        .request_with(key, |_, flats| {
            let (r, fig) = match via {
                Via::Plain => flats.request_flat(path, |level| {
                    *makes += 1;
                    flatten(&path_of(path), FillRule::NonZero, level)
                })?,
                Via::Checked => flats.request_flat_checked(path, |level| {
                    *makes += 1;
                    CheckedFlat::new(flat_at(path, level))
                })?,
            };
            let make = match how {
                As::Placed(j) => Make::Placed(r, unchecked(j)),
                As::Checked(j) => Make::PlacedChecked(r, witness(&fig, j)),
            };
            let placed = match &make {
                Make::Placed(_, p) => *p,
                Make::PlacedChecked(_, c) => c.placed(),
                Make::Prepared(_) => unreachable!(),
            };
            got = Some((r, placed));
            Ok::<_, Error>((make, ()))
        })
        .expect("the request succeeds");
    let (r, placed) = got.expect("a miss");
    (want, r, placed)
}

/// Requests `key` as a prepared miss.
fn request_prepared(layer: &mut L, key: u8) -> Want {
    layer
        .request_with(key, |_, _| Ok::<_, Error>((Make::Prepared(good()), ())))
        .expect("the request succeeds")
}

/// A frame at level 4 (norm 3) whose placed misses are all
/// `Make::PlacedChecked`: keys 1 to 4 on paths 7 (checked), 8 (plain),
/// 7 again and 9 (checked), placed at t_x = 1 to 4, and a prepared miss
/// first. The commit makes one `rasterize_all` of the prepared miss and
/// then one `rasterize_checked_all` of the four pairs in request order,
/// (F0, w1), (F1, w2), (F0, w3), (F2, w4), each witness the one the
/// closure made; no `rasterize_placed_all`. Each want gets its raster in
/// that order (R0 the prepared miss's, R1 to R4 the placed ones');
/// `CommittedFlats` counts 4 placed of Σ n = 10 + 11 + 10 + 12 = 43
/// segments and 3 uploads.
///
/// Mutations caught: the checked frame sent to `rasterize_placed_all`
/// (the witnesses dropped); one call per pair; the pairs reordered (by
/// handle); a witness replaced by one made again; `placed_segments`
/// without the checked misses.
#[test]
#[ignore = "h2"]
fn all_checked_frame_makes_one_checked_call() {
    let mut r = Rec::default();
    let mut layer = L::new();
    assert_eq!(layer.begin_frame(3.0).to_bits(), 4f64.to_bits());
    let mut makes = 0;
    let prepared = request_prepared(&mut layer, 0);
    let mut wants = Vec::new();
    let mut witnesses = Vec::new();
    for (key, path, via) in [
        (1, 7, Via::Checked),
        (2, 8, Via::Plain),
        (3, 7, Via::Checked),
        (4, 9, Via::Checked),
    ] {
        let fig = validate_flat(&flat_at(path, 4.0)).expect("valid");
        let (want, _, placed) = request(
            &mut layer,
            key,
            path,
            via,
            As::Checked(u32::from(key)),
            &mut makes,
        );
        let w = witness(&fig, u32::from(key));
        assert_eq!(placed, w.placed(), "key {key}");
        wants.push(want);
        witnesses.push(w);
    }
    assert_eq!(makes, 3, "paths 7, 8 and 9 made once each");
    let (committed, flats) = layer.commit_flat(&mut r).expect("commits");
    let ids = [FlatId(0), FlatId(1), FlatId(0), FlatId(2)];
    let want_pairs: Vec<(FlatId, CheckedPlaced)> = ids.into_iter().zip(witnesses).collect();
    assert_eq!(
        r.batches(),
        vec![&Call::CheckedAll(want_pairs)],
        "one rasterize_checked_all, nothing else"
    );
    assert!(
        r.calls.contains(&Call::RasterizeAll(1)),
        "the prepared miss: {:?}",
        r.calls
    );
    assert_eq!(committed[prepared].0, RasterId(0));
    for (k, want) in wants.iter().enumerate() {
        assert_eq!(committed[*want].0, RasterId(k as u32 + 1), "key {}", k + 1);
    }
    assert_eq!(flats.placed, 4);
    assert_eq!(flats.placed_segments, 43);
    assert_eq!(flats.uploaded, 3);
    assert_eq!(layer.flats_held(), 3);
}

/// A mixed frame at level 4: keys 1 to 4 on paths 7, 8, 7, 9, placed
/// checked (t_x = 1), unchecked (C_x = 2), checked (t_x = 3), unchecked
/// (C_x = 4), the first two paths plain, the others checked. The commit
/// makes one `rasterize_placed_all` of (F0, w1.placed()), (F1,
/// unchecked(2)), (F0, w3.placed()), (F2, unchecked(4)) in request order
/// and no `rasterize_checked_all`; `CommittedFlats` counts 4 placed of
/// 43 segments.
///
/// Mutations caught: a mixed frame sent to `rasterize_checked_all`
/// (whole, or its checked part); two calls, one per kind (the order
/// lost); a checked pair dropped from the batch or unwrapped to another
/// placement.
#[test]
#[ignore = "h2"]
fn mixed_frame_makes_one_placed_call() {
    let mut r = Rec::default();
    let mut layer = L::new();
    assert_eq!(layer.begin_frame(3.0).to_bits(), 4f64.to_bits());
    let mut makes = 0;
    let mut want_pairs = Vec::new();
    let mut wants = Vec::new();
    for (key, path, via, how, id) in [
        (1, 7, Via::Plain, As::Checked(1), FlatId(0)),
        (2, 8, Via::Plain, As::Placed(2), FlatId(1)),
        (3, 7, Via::Checked, As::Checked(3), FlatId(0)),
        (4, 9, Via::Checked, As::Placed(4), FlatId(2)),
    ] {
        let (want, _, placed) = request(&mut layer, key, path, via, how, &mut makes);
        want_pairs.push((id, placed));
        wants.push(want);
    }
    let fig7 = validate_flat(&flat_at(7, 4.0)).expect("valid");
    assert_eq!(want_pairs[0].1, witness(&fig7, 1).placed());
    assert_eq!(want_pairs[1].1, unchecked(2));
    assert_eq!(want_pairs[2].1, witness(&fig7, 3).placed());
    assert_eq!(want_pairs[3].1, unchecked(4));
    let (committed, flats) = layer.commit_flat(&mut r).expect("commits");
    assert_eq!(
        r.batches(),
        vec![&Call::PlacedAll(want_pairs)],
        "one rasterize_placed_all, nothing else"
    );
    for (k, want) in wants.iter().enumerate() {
        assert_eq!(committed[*want].0, RasterId(k as u32), "key {}", k + 1);
    }
    assert_eq!(flats.placed, 4);
    assert_eq!(flats.placed_segments, 43);
}

/// A frame of `Make::Placed` misses (paths 7, 8, 7 plain, C_x = 1, 2,
/// 3) makes one `rasterize_placed_all` of (F0, C_x 1), (F1, C_x 2), (F0,
/// C_x 3) and no `rasterize_checked_all`, with UNIT's A, which
/// `validate_placed` would refuse for these paths at level 4: the layer
/// validates no placement.
///
/// Mutations caught: an unchecked frame sent to `rasterize_checked_all`
/// (an empty set of checked misses taken as "all checked" once there is
/// a placed miss); the layer validating unchecked placements.
#[test]
#[ignore = "h2"]
fn unchecked_frame_makes_todays_call() {
    let mut r = Rec::default();
    let mut layer = L::new();
    layer.begin_frame(3.0);
    let mut makes = 0;
    for (key, path) in [(1, 7), (2, 8), (3, 7)] {
        request(
            &mut layer,
            key,
            path,
            Via::Plain,
            As::Placed(i64::from(key)),
            &mut makes,
        );
    }
    let fig = validate_flat(&flat_at(7, 4.0)).expect("valid");
    assert!(
        CheckedPlaced::new(&fig, unchecked(1)).is_err(),
        "UNIT puts path 7's stored points past 2^20"
    );
    layer.commit_flat(&mut r).expect("commits");
    assert_eq!(
        r.batches(),
        vec![&Call::PlacedAll(vec![
            (FlatId(0), unchecked(1)),
            (FlatId(1), unchecked(2)),
            (FlatId(0), unchecked(3)),
        ])],
    );
}

/// Pending uploads, from `request_flat` (paths 7 and 9) and from
/// `request_flat_checked` (path 8), are `upload_checked` calls in upload
/// order, each of the path flattened at the frame's level and the
/// figures `validate_flat` gives it; no `upload_flat`. A later frame at
/// the same level uploads nothing for them.
///
/// Mutations caught: `commit_flat` calling `upload_flat` (validating
/// again); `request_flat` keeping figures of its own beside the witness
/// (another level's); uploads reordered.
#[test]
#[ignore = "h2"]
fn uploads_go_through_upload_checked() {
    let mut r = Rec::default();
    let mut layer = L::new();
    layer.begin_frame(3.0);
    let mut makes = 0;
    request(&mut layer, 1, 7, Via::Plain, As::Placed(1), &mut makes);
    request(&mut layer, 2, 8, Via::Checked, As::Checked(2), &mut makes);
    request(&mut layer, 3, 9, Via::Plain, As::Checked(3), &mut makes);
    layer.commit_flat(&mut r).expect("commits");
    let want: Vec<Call> = [7, 8, 9]
        .into_iter()
        .map(|k| {
            let f = flat_at(k, 4.0);
            let fig = validate_flat(&f).expect("valid");
            Call::UploadChecked(f, fig)
        })
        .collect();
    assert_eq!(r.uploads(), want.iter().collect::<Vec<_>>());
    let n = r.calls.len();
    layer.begin_frame(3.0);
    for (key, path, via) in [
        (4, 7, Via::Plain),
        (5, 8, Via::Checked),
        (6, 9, Via::Checked),
    ] {
        let (_, got, _) = request(&mut layer, key, path, via, As::Placed(1), &mut makes);
        assert!(matches!(got, FlatRef::Held(_)), "path {path}: {got:?}");
    }
    assert_eq!(makes, 3, "held paths are not made again");
    layer.commit_flat(&mut r).expect("commits");
    assert!(
        r.calls[n..]
            .iter()
            .all(|c| !matches!(c, Call::Upload(_) | Call::UploadChecked(..))),
        "no upload for held paths: {:?}",
        &r.calls[n..]
    );
}

/// `request_flat_checked` of path `path` in a request of `key` whose
/// closure makes a witness at `level` whatever the frame's level: the
/// error it returns (the request then falls back to a prepared miss), or
/// the `FlatRef` and figures it gives (the request is then a placed miss
/// under UNIT).
fn request_at(
    layer: &mut L,
    key: u8,
    path: u64,
    level: f64,
    makes: &mut usize,
) -> Result<(FlatRef, FlatFigures), Error> {
    let mut out = None;
    layer
        .request_with(key, |_, flats| {
            let got = flats.request_flat_checked(path, |_| {
                *makes += 1;
                Ok::<_, Error>(checked_at(path, level))
            });
            out = Some(got);
            Ok::<_, Error>(match got {
                Ok((r, _)) => (Make::Placed(r, UNIT), ()),
                Err(_) => (Make::Prepared(good()), ()),
            })
        })
        .expect("the request succeeds");
    out.expect("a miss")
}

/// At level 4: witnesses of path 7 at 4 + 1 ulp, 4 − 1 ulp, 8 and 2 are
/// each `Error::InvalidFlatPath` (each made once: nothing is held, so
/// the next request makes again); the frame's next request of path 7 at
/// level 4 is `Pending(0)` with the witness's figures, and the commit
/// uploads that one path only, at level 4's bits. Then a frame of
/// refusals alone commits with no upload and nothing held, and the
/// following frame's request of path 9 at level 4 misses (made, upload
/// 0 of that frame).
///
/// Mutations caught: `request_flat_checked` not comparing the level (a
/// refused witness held, uploaded and later hit); comparing with a
/// tolerance or by `==` on values that differ in the last bit; holding
/// the refused path as a pending upload; comparing against the current
/// level instead of the frame's.
#[test]
#[ignore = "h2"]
fn witness_at_another_level_is_refused() {
    let mut r = Rec::default();
    let mut layer = L::new();
    assert_eq!(layer.begin_frame(3.0).to_bits(), 4f64.to_bits());
    let mut makes = 0;
    let wrong = [up(4.0), down(4.0), 8.0, 2.0];
    for (k, &level) in wrong.iter().enumerate() {
        let got = request_at(&mut layer, k as u8, 7, level, &mut makes);
        assert_eq!(got, Err(Error::InvalidFlatPath), "level {level:e}");
        assert_eq!(makes, k + 1, "level {level:e}: made, nothing held");
    }
    let good_level = request_at(&mut layer, 10, 7, 4.0, &mut makes);
    let fig = validate_flat(&flat_at(7, 4.0)).expect("valid");
    assert_eq!(good_level, Ok((FlatRef::Pending(0), fig)));
    let (_, flats) = layer.commit_flat(&mut r).expect("commits");
    assert_eq!(flats.uploaded, 1);
    assert_eq!(
        r.uploads(),
        vec![&Call::UploadChecked(flat_at(7, 4.0), fig)]
    );
    assert_eq!(layer.flats_held(), 1);

    // A frame of refusals alone holds nothing.
    let uploads = r.uploads().len();
    layer.begin_frame(3.0);
    for (k, &level) in wrong.iter().enumerate() {
        let got = request_at(&mut layer, 20 + k as u8, 9, level, &mut makes);
        assert_eq!(got, Err(Error::InvalidFlatPath), "path 9 at {level:e}");
    }
    let (_, flats) = layer.commit_flat(&mut r).expect("commits");
    assert_eq!(flats.uploaded, 0);
    assert_eq!(r.uploads().len(), uploads, "no upload");
    assert_eq!(layer.flats_held(), 1, "path 7 only");
    layer.begin_frame(3.0);
    let before = makes;
    let got = request_at(&mut layer, 30, 9, 4.0, &mut makes);
    let fig9 = validate_flat(&flat_at(9, 4.0)).expect("valid");
    assert_eq!(got, Ok((FlatRef::Pending(0), fig9)), "path 9 misses");
    assert_eq!(makes, before + 1);
    layer.commit_flat(&mut r).expect("commits");
    assert_eq!(layer.flats_held(), 2);
}

/// At levels kept 2: frame A at level 4 holds path 7; frame B at 16
/// holds path 7 there (4 kept); frame C returns to 4 (norm 3: 16 does
/// not fit it, the kept 4 does and is the fresh level). In C, witnesses
/// of path 8 at 16 (the current level, not the frame's) and at 4 + 1 ulp
/// are refused; path 7 hits the kept level's F0 without a make; C
/// commits with no upload, 2 flats held. Frame D (again 4) requests path
/// 8 at 4: a miss, made, upload 0 of D, `upload_checked` at level 4; 3
/// flats held.
///
/// Mutations caught: on a return, the level compared against the
/// current level (16) rather than the frame's; the kept level's map not
/// consulted before `make`.
#[test]
#[ignore = "h2"]
fn kept_level_return_refuses_another_level() {
    let mut r = Rec::default();
    let mut layer = L::new();
    layer.set_levels_kept(2);
    let mut makes = 0;
    assert_eq!(layer.begin_frame(3.0).to_bits(), 4f64.to_bits());
    assert_eq!(
        request_at(&mut layer, 1, 7, 4.0, &mut makes).map(|x| x.0),
        Ok(FlatRef::Pending(0))
    );
    layer.commit_flat(&mut r).expect("A commits");
    assert_eq!(layer.begin_frame(12.0).to_bits(), 16f64.to_bits());
    assert_eq!(
        request_at(&mut layer, 2, 7, 16.0, &mut makes).map(|x| x.0),
        Ok(FlatRef::Pending(0))
    );
    layer.commit_flat(&mut r).expect("B commits");
    assert_eq!(layer.flats_held(), 2, "4 kept, 16 current");
    let uploads = r.uploads().len();

    assert_eq!(
        layer.begin_frame(3.0).to_bits(),
        4f64.to_bits(),
        "C returns"
    );
    for (k, level) in [16.0, up(4.0)].into_iter().enumerate() {
        let got = request_at(&mut layer, 10 + k as u8, 8, level, &mut makes);
        assert_eq!(got, Err(Error::InvalidFlatPath), "path 8 at {level:e}");
    }
    let before = makes;
    let got = request_at(&mut layer, 12, 7, 4.0, &mut makes);
    assert_eq!(
        got.map(|x| x.0),
        Ok(FlatRef::Held(FlatId(0))),
        "the kept F0"
    );
    assert_eq!(makes, before, "a hit makes nothing");
    layer.commit_flat(&mut r).expect("C commits");
    assert_eq!(layer.level(), Some(4.0));
    assert_eq!(r.uploads().len(), uploads, "C uploads nothing");
    assert_eq!(layer.flats_held(), 2);

    assert_eq!(layer.begin_frame(3.0).to_bits(), 4f64.to_bits());
    let got = request_at(&mut layer, 13, 8, 4.0, &mut makes);
    assert_eq!(got.map(|x| x.0), Ok(FlatRef::Pending(0)), "path 8 misses");
    assert_eq!(makes, before + 1);
    layer.commit_flat(&mut r).expect("D commits");
    let fig8 = validate_flat(&flat_at(8, 4.0)).expect("valid");
    assert_eq!(
        r.uploads()[uploads..],
        [&Call::UploadChecked(flat_at(8, 4.0), fig8)]
    );
    assert_eq!(layer.flats_held(), 3);
}
