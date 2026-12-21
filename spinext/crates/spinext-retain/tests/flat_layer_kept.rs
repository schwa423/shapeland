// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! design/018 step h1, the kept level (section 2 (a), "Keep the level
//! left behind"), against a `FlatRenderer` stub that logs every
//! `release_flat` and fails on demand ([`Stub`]).
//!
//! The rule: with current level ℓ, kept level ℓ' and fresh level f (the
//! smallest power of two at least the norm), `begin_frame` gives ℓ if ℓ
//! fits (norm in (ℓ/4, ℓ]); else ℓ' if ℓ' fits and ℓ' is f, 2ℓ or ℓ/2;
//! else f. A commit to ℓ' swaps the two and retires nothing; a commit to
//! a third level retires the kept level's flats (tagged with the issued
//! value) and keeps ℓ.
//!
//! Every frame here requests paths 7 and 8 (unless named) under fresh
//! keys, so that each frame asks the flat map; "held levels" are the
//! levels of the flats the stub holds once every retiree is released:
//! the current level and the kept one.
//!
//! - `rule_at_band_ends`: four layers (ℓ, ℓ') = (4, 2), (2, 4), (2, 8),
//!   (8, 2), probed at both ends of each band; a probe abandoned leaves
//!   the level and the held flats.
//! - `sequence_down_then_up`: 6, 1.9, 2.1, 1.9, 2.1 gives 8, 2, 4, 4, 4,
//!   kept none, 8, 2, 2, 2.
//! - `sequence_up_then_wobble`: 0.6, 2.1, 1.9, 2.1 gives 1, 4, 4, 4,
//!   kept none, 1, 1, 1.
//! - `swap_two_apart_and_back`: 1.5, 3, 0.9, 2.1 gives 2, 4, 2, 4; the
//!   last two frames hit the held flats, upload and release nothing.
//! - `bench_pair_four_apart_swaps`: 1.065, 4.26, 1.065, 4.26 gives 2, 8,
//!   2, 8, the last two swaps (ℓ' = f each way).
//! - `third_level_retires_the_kept_one_by_its_tag`: the kept level's
//!   flats released only once the issued value completes, in its map's
//!   order (by path).
//! - `going_to_one_retires_the_kept_level`, `going_to_two_with_none_kept`,
//!   `set_levels_kept_panics`.
//! - `counts_and_take_all_flats_order`, `forget_all_drops_both_levels`,
//!   `failed_commits_keep_both_levels`.
//! - `levels_kept_1_is_today` (not ignored: today's behaviour): every
//!   sequence above on a layer that never calls `set_levels_kept` and on
//!   one that calls `set_levels_kept(1)`, equal in levels, refs, counts
//!   and release order, the levels design/017's rule.
//!
//! Every case but the last is ignored until step h1
//! (`#[ignore = "h1"]`).

use std::collections::{BTreeMap, BTreeSet};
use std::panic::{AssertUnwindSafe, catch_unwind};

use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Error, FillRule, FlatPath, Frame, Intermediates, Path, Placed, PreparedFill, RasterBytes,
    RasterId, RasterValue, Renderer, Target, TileSize, TimelineValue, flatten,
};
use spinext_retain::{CommittedFlats, FlatRef, Layer, Make};

/// A renderer that issues ids, holds sets of them, logs each flat
/// release, and fails one call on demand. It rasterizes nothing.
#[derive(Default)]
struct Stub {
    next_raster: u32,
    rasters: BTreeSet<RasterId>,
    next_flat: u32,
    /// Each held flat's `flat_bytes`, 8·n + 4·subpaths.
    flats: BTreeMap<FlatId, u64>,
    /// Every `release_flat` that succeeded, in call order.
    flat_releases: Vec<FlatId>,
    fail_upload: bool,
    fail_placed_all: bool,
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
        if self.fail_upload {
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
            .map(|_| self.flat_releases.push(flat))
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

type L = Layer<u32>;

/// The next float above `x`.
fn up(x: f64) -> f64 {
    f64::from_bits(x.to_bits() + 1)
}

/// What one frame gave.
#[derive(Clone, Debug, PartialEq)]
struct Out {
    level: f64,
    /// The `FlatRef` given for each path, in request order.
    refs: Vec<FlatRef>,
    /// `make` calls.
    calls: usize,
    flats: CommittedFlats,
}

/// A layer, its stub, the next key, and the level each flat id was
/// uploaded at.
struct World {
    layer: L,
    r: Stub,
    key: u32,
    level_of: BTreeMap<FlatId, f64>,
}

impl World {
    /// A layer that never calls `set_levels_kept`.
    fn new() -> World {
        World {
            layer: L::new(),
            r: Stub::default(),
            key: 0,
            level_of: BTreeMap::new(),
        }
    }

    /// A layer at levels kept `n`.
    fn kept(n: u8) -> World {
        let mut w = World::new();
        w.layer.set_levels_kept(n);
        assert_eq!(w.layer.levels_kept(), n, "levels_kept after set");
        w
    }

    /// A frame at `norm` requesting `paths` under fresh keys, committed.
    fn frame(&mut self, norm: f64, paths: &[u64]) -> Out {
        let level = self.layer.begin_frame(norm);
        let first = self.r.next_flat;
        let mut refs = Vec::new();
        let mut calls = 0;
        for &path in paths {
            self.key += 1;
            let mut got = None;
            self.layer
                .request_with(self.key, |_, flats| {
                    let (r, _) = flats.request_flat(path, |level| {
                        calls += 1;
                        flatten(&path_of(path), FillRule::NonZero, level)
                    })?;
                    got = Some(r);
                    Ok::<_, Error>((Make::Placed(r, UNIT), ()))
                })
                .expect("the request succeeds");
            refs.push(got.expect("a FlatRef"));
        }
        let (_, flats) = self.layer.commit_flat(&mut self.r).expect("commits");
        for id in first..self.r.next_flat {
            self.level_of.insert(FlatId(id), level);
        }
        Out {
            level,
            refs,
            calls,
            flats,
        }
    }

    /// Releases every retiree (rasters and flats): `release_due_flat`'s
    /// count and the flats released, in order.
    fn settle(&mut self) -> (usize, Vec<FlatId>) {
        let before = self.r.flat_releases.len();
        self.r.completed = u64::MAX;
        let n = self.layer.release_due_flat(&mut self.r).expect("releases");
        (n, self.r.flat_releases[before..].to_vec())
    }

    /// The levels of the flats the stub holds, ascending.
    fn held_levels(&self) -> Vec<f64> {
        let set: BTreeSet<u64> = self
            .r
            .flats
            .keys()
            .map(|id| self.level_of[id].to_bits())
            .collect();
        set.into_iter().map(f64::from_bits).collect()
    }

    /// The flat ids the stub holds that were uploaded at `level`.
    fn ids_at(&self, level: f64) -> BTreeSet<FlatId> {
        self.r
            .flats
            .keys()
            .copied()
            .filter(|id| self.level_of[id] == level)
            .collect()
    }

    /// `begin_frame(norm)`, then `abandon`; the level and the held flats
    /// are unchanged by it.
    fn probe(&mut self, norm: f64) -> f64 {
        let level = self.layer.level();
        let held = self.r.held();
        let got = self.layer.begin_frame(norm);
        self.layer.abandon();
        assert_eq!(self.layer.level(), level, "probe {norm}: the level");
        assert_eq!(self.r.held(), held, "probe {norm}: the renderer's ids");
        got
    }

    /// The layer's counts against the stub, once every retiree is
    /// released: `flats_held` its flats, `flat_bytes_held` their Σ.
    fn counts_match(&self, what: &str) {
        assert_eq!(
            self.layer.flats_held(),
            self.r.flats.len(),
            "{what}: flats_held"
        );
        assert_eq!(
            self.layer.flat_bytes_held(&self.r),
            Ok(self.r.flats.values().sum()),
            "{what}: flat_bytes_held"
        );
    }
}

/// One frame per norm on `w`, each settled: the level, the uploads, the
/// flats released, and the held levels after it.
fn run(w: &mut World, norms: &[f64]) -> Vec<(f64, usize, usize, Vec<f64>)> {
    norms
        .iter()
        .map(|&norm| {
            let out = w.frame(norm, &[7, 8]);
            let (_, released) = w.settle();
            w.counts_match(&format!("norm {norm}"));
            (
                out.level,
                out.flats.uploaded,
                released.len(),
                w.held_levels(),
            )
        })
        .collect()
}

/// A probe case: its name, the set-up norms, (ℓ, ℓ'), and (norm,
/// level) probes.
type Case<'a> = (&'a str, &'a [f64], [f64; 2], &'a [(f64, f64)]);

/// (ℓ, ℓ') = (4, 2) from 1.5, 3; (2, 4) by 0.9 from there; (2, 8) from
/// 1.5, 6, 1.5; (8, 2) from 1.5, 6. At each band's ends:
///
/// - (4, 2): 4 → 4 and 1⁺ → 4 (ℓ fits); 1 → 2 (ℓ' fits, = ℓ/2, f = 1);
///   0.5⁺ → 2; 0.5 → 0.5 (ℓ' does not fit); 4⁺ → 8.
/// - (2, 4): 2 → 2, 0.5⁺ → 2 (ℓ fits); 2⁺ → 4 and 4 → 4 (ℓ' = 2ℓ fits);
///   4⁺ → 8; 0.5 → 0.5.
/// - (2, 8): 2⁺ → 4 (8 fits but is neither f = 4 nor 2ℓ nor ℓ/2); 4 →
///   4; 4⁺ → 8 and 8 → 8 (ℓ' = f); 8⁺ → 16; 0.5⁺ → 2; 0.5 → 0.5.
/// - (8, 2): 2 → 2 and 1⁺ → 2 (ℓ' = f = 2); 1 → 1 (2 fits but f = 1,
///   and 2 is neither 16 nor 4); 0.5⁺ → 1; 0.5 → 0.5; 2⁺ → 8, 8 → 8 (ℓ
///   fits); 8⁺ → 16.
///
/// Mutations caught: the rule's conditions dropped (ℓ' taken
/// whenever it fits: (2, 8) at 2⁺ gives 8, (8, 2) at 1 gives 2; ℓ' never
/// taken: (4, 2) at 1 gives 1; the neighbour test dropped: (4, 2) at 1
/// gives 1; the fit test of ℓ' dropped: (4, 2) at 0.5 gives 2); < for ≤
/// or ≥ for > at either end of ℓ''s band.
#[test]
#[ignore = "h1"]
fn rule_at_band_ends() {
    let cases: [Case<'_>; 4] = [
        (
            "(4, 2)",
            &[1.5, 3.0],
            [4.0, 2.0],
            &[
                (4.0, 4.0),
                (up(1.0), 4.0),
                (2.0, 4.0),
                (1.0, 2.0),
                (up(0.5), 2.0),
                (0.5, 0.5),
                (0.25, 0.25),
                (up(4.0), 8.0),
            ],
        ),
        (
            "(2, 4)",
            &[1.5, 3.0, 0.9],
            [2.0, 4.0],
            &[
                (2.0, 2.0),
                (1.0, 2.0),
                (up(0.5), 2.0),
                (0.5, 0.5),
                (up(2.0), 4.0),
                (4.0, 4.0),
                (up(4.0), 8.0),
            ],
        ),
        (
            "(2, 8)",
            &[1.5, 6.0, 1.5],
            [2.0, 8.0],
            &[
                (up(2.0), 4.0),
                (4.0, 4.0),
                (up(4.0), 8.0),
                (8.0, 8.0),
                (up(8.0), 16.0),
                (up(0.5), 2.0),
                (0.5, 0.5),
            ],
        ),
        (
            "(8, 2)",
            &[1.5, 6.0],
            [8.0, 2.0],
            &[
                (2.0, 2.0),
                (up(1.0), 2.0),
                (1.0, 1.0),
                (up(0.5), 1.0),
                (0.5, 0.5),
                (up(2.0), 8.0),
                (8.0, 8.0),
                (up(8.0), 16.0),
            ],
        ),
    ];
    for (what, setup, [l, kept], probes) in cases {
        let mut w = World::kept(2);
        run(&mut w, setup);
        assert_eq!(w.layer.level(), Some(l), "{what}: ℓ");
        let mut want_held = vec![l, kept];
        want_held.sort_by(f64::total_cmp);
        assert_eq!(w.held_levels(), want_held, "{what}: ℓ and ℓ' held");
        for &(norm, want) in probes {
            let got = w.probe(norm);
            assert_eq!(
                got.to_bits(),
                want.to_bits(),
                "{what}: norm {norm} gave {got}, want {want}"
            );
        }
        assert_eq!(w.held_levels(), want_held, "{what}: after the probes");
    }
}

/// 6, 1.9, 2.1, 1.9, 2.1: 8; 2 (cold, kept 8); 4 (cold: 8 is neither f
/// = 4 nor a neighbour of 2; 8 retired, kept 2); then 4, 4. Uploads 2,
/// 2, 2, 0, 0; flats released 0, 0, 2, 0, 0.
///
/// Mutations caught: ℓ' taken whenever it fits (8 at the third frame);
/// a cold crossing not keeping the level it leaves (held levels {2} after
/// the second frame); the third level not retiring the kept one.
#[test]
#[ignore = "h1"]
fn sequence_down_then_up() {
    let mut w = World::kept(2);
    let got = run(&mut w, &[6.0, 1.9, 2.1, 1.9, 2.1]);
    let want: Vec<(f64, usize, usize, Vec<f64>)> = vec![
        (8.0, 2, 0, vec![8.0]),
        (2.0, 2, 0, vec![2.0, 8.0]),
        (4.0, 2, 2, vec![2.0, 4.0]),
        (4.0, 0, 0, vec![2.0, 4.0]),
        (4.0, 0, 0, vec![2.0, 4.0]),
    ];
    assert_eq!(got, want);
}

/// 0.6, 2.1, 1.9, 2.1: 1; 4 (cold, kept 1); 4; 4.
///
/// Mutations caught: as `sequence_down_then_up`, upward.
#[test]
#[ignore = "h1"]
fn sequence_up_then_wobble() {
    let mut w = World::kept(2);
    let got = run(&mut w, &[0.6, 2.1, 1.9, 2.1]);
    let want: Vec<(f64, usize, usize, Vec<f64>)> = vec![
        (1.0, 2, 0, vec![1.0]),
        (4.0, 2, 0, vec![1.0, 4.0]),
        (4.0, 0, 0, vec![1.0, 4.0]),
        (4.0, 0, 0, vec![1.0, 4.0]),
    ];
    assert_eq!(got, want);
}

/// 1.5, 3, 0.9, 2.1: 2; 4 (kept 2); 2 (a reversal: ℓ' = ℓ/2 fits); 4
/// (back: ℓ' = 2ℓ fits). The two reversals hit the flats held at the
/// level returned to (`Held` with the ids uploaded there, no `make`),
/// upload nothing and release no flat; the retired rasters are the only
/// releases.
///
/// Mutations caught: a swap retiring the level it leaves; a reversal
/// searching the wrong level's map (`Pending`, or the other level's ids);
/// the kept level's flats re-uploaded.
#[test]
#[ignore = "h1"]
fn swap_two_apart_and_back() {
    let mut w = World::kept(2);
    run(&mut w, &[1.5, 3.0]);
    let at_2 = w.ids_at(2.0);
    let at_4 = w.ids_at(4.0);
    assert_eq!((at_2.len(), at_4.len()), (2, 2));
    for (norm, level, ids) in [(0.9, 2.0, &at_2), (2.1, 4.0, &at_4)] {
        let flats_before = w.r.flats.clone();
        let out = w.frame(norm, &[7, 8]);
        assert_eq!(out.level, level, "norm {norm}");
        assert_eq!(out.calls, 0, "norm {norm}: no make");
        assert_eq!(out.flats.uploaded, 0, "norm {norm}: no upload");
        let held: BTreeSet<FlatId> = out
            .refs
            .iter()
            .map(|r| match r {
                FlatRef::Held(id) => *id,
                FlatRef::Pending(i) => panic!("norm {norm}: Pending({i})"),
            })
            .collect();
        assert_eq!(&held, ids, "norm {norm}: the ids held at {level}");
        let (n, flats) = w.settle();
        assert!(flats.is_empty(), "norm {norm}: flats released {flats:?}");
        assert_eq!(n, 2, "norm {norm}: the last frame's two rasters only");
        assert_eq!(w.r.flats, flats_before, "norm {norm}: flats held");
        assert_eq!(w.held_levels(), vec![2.0, 4.0], "norm {norm}");
        w.counts_match(&format!("norm {norm}"));
    }
}

/// The bench's pair (design/018 section 2 (a)): 1.065 gives f = 2, 4.26
/// gives f = 8 (4.26 = 4·1.065); 2 and 8 are four apart, neither a
/// neighbour, yet they swap because ℓ' = f each way: 2, 8, 2, 8, the
/// last two uploading and releasing no flat.
///
/// Mutations caught: a swap retiring the level it leaves (the fourth
/// frame uploading 2). Dropping the ℓ' = f condition from the rule is
/// not caught, here or anywhere: when ℓ' = f the rule's last branch
/// gives f, the same level, and the commit to it swaps.
#[test]
#[ignore = "h1"]
fn bench_pair_four_apart_swaps() {
    let mut w = World::kept(2);
    let got = run(&mut w, &[1.065, 4.26, 1.065, 4.26]);
    let want: Vec<(f64, usize, usize, Vec<f64>)> = vec![
        (2.0, 2, 0, vec![2.0]),
        (8.0, 2, 0, vec![2.0, 8.0]),
        (2.0, 0, 0, vec![2.0, 8.0]),
        (8.0, 0, 0, vec![2.0, 8.0]),
    ];
    assert_eq!(got, want);
}

/// ℓ = 4 (paths 7, 8, 9), ℓ' = 2 (paths 8 then 7, so that their ids run
/// against the paths' order); with issued value 5, a frame at 12 goes to
/// 16, a third level: the kept level 2's flats are retired with tag 5,
/// 4 becomes kept. `release_due_flat` at completed 4 releases nothing; at
/// 5 it releases the last frame's three rasters and level 2's two
/// flats, in the map's order (path 7's id, then path 8's), and nothing
/// of level 4 or 16.
///
/// Mutations caught: the kept level released at once, or tagged with
/// another value; level 4 retired instead of 2; the kept level's flats
/// in id order rather than its map's.
#[test]
#[ignore = "h1"]
fn third_level_retires_the_kept_one_by_its_tag() {
    let mut w = World::kept(2);
    let two = w.frame(1.5, &[8, 7]);
    assert_eq!(two.level, 2.0);
    let (id8, id7) = match two.refs[..] {
        [FlatRef::Pending(0), FlatRef::Pending(1)] => (FlatId(0), FlatId(1)),
        ref other => panic!("{other:?}"),
    };
    w.settle();
    assert_eq!(w.frame(3.0, &[7, 8, 9]).level, 4.0);
    w.settle();
    let at_4 = w.ids_at(4.0);
    w.layer.issued(TimelineValue::new(5));
    w.r.completed = 4;
    let out = w.frame(12.0, &[7]);
    assert_eq!(out.level, 16.0);
    assert_eq!(out.flats.uploaded, 1);
    assert_eq!(w.layer.flats_held(), 3 + 1, "level 4's three and 16's one");
    assert_eq!(w.layer.release_due_flat(&mut w.r), Ok(0), "tag 5 not due");
    w.r.completed = 5;
    let before = w.r.flat_releases.len();
    assert_eq!(w.layer.release_due_flat(&mut w.r), Ok(3 + 2));
    assert_eq!(w.r.flat_releases[before..], [id7, id8], "map order");
    assert_eq!(w.ids_at(4.0), at_4, "level 4 kept");
    assert_eq!(w.held_levels(), vec![4.0, 16.0]);
    w.counts_match("after the third level");
}

/// ℓ = 4, ℓ' = 2 (two flats each); with issued value 7,
/// `set_levels_kept(1)` retires level 2's flats: `flats_held` falls to
/// 2 at once; `release_due_flat` releases nothing at completed 6 and the
/// two (in the map's order) at 7. Afterwards the rule is design/017's:
/// 0.9 from 4 gives 1, not 2.
///
/// Mutations caught: `set_levels_kept(1)` keeping the level, or
/// releasing it at once, or forgetting it without releasing (a leak).
#[test]
#[ignore = "h1"]
fn going_to_one_retires_the_kept_level() {
    let mut w = World::kept(2);
    run(&mut w, &[1.5, 3.0]);
    let mut at_2: Vec<FlatId> = w.ids_at(2.0).into_iter().collect();
    // Path 7 was requested first at level 2 and is first in the map.
    at_2.sort();
    w.layer.issued(TimelineValue::new(7));
    w.r.completed = 6;
    w.layer.set_levels_kept(1);
    assert_eq!(w.layer.levels_kept(), 1);
    assert_eq!(w.layer.flats_held(), 2, "level 4's only");
    assert_eq!(w.layer.level(), Some(4.0));
    assert_eq!(w.layer.release_due_flat(&mut w.r), Ok(0), "tag 7 not due");
    w.r.completed = 7;
    let before = w.r.flat_releases.len();
    assert_eq!(w.layer.release_due_flat(&mut w.r), Ok(2));
    assert_eq!(w.r.flat_releases[before..], at_2[..]);
    assert_eq!(w.held_levels(), vec![4.0]);
    w.counts_match("after set_levels_kept(1)");
    assert_eq!(w.probe(0.9), 1.0, "no kept level any more");
}

/// `set_levels_kept(2)` on a layer at 1 (level 4 current, level 2's
/// flats released when it left) changes nothing held: the renderer's
/// ids, `flats_held`, `flat_bytes_held`, the level, and
/// `release_due_flat` releases nothing; 0.9 then gives 1 (no kept
/// level). On a new layer it changes nothing either.
///
/// Mutations caught: going to 2 inventing a kept level from the last
/// one released.
#[test]
#[ignore = "h1"]
fn going_to_two_with_none_kept() {
    let mut w = World::new();
    run(&mut w, &[1.5, 3.0]);
    let held = w.r.held();
    let (flats, bytes) = (w.layer.flats_held(), w.layer.flat_bytes_held(&w.r));
    w.layer.set_levels_kept(2);
    assert_eq!(w.layer.levels_kept(), 2);
    assert_eq!(w.r.held(), held);
    assert_eq!(w.layer.flats_held(), flats);
    assert_eq!(w.layer.flat_bytes_held(&w.r), bytes);
    assert_eq!(w.layer.level(), Some(4.0));
    assert_eq!(w.layer.release_due_flat(&mut w.r), Ok(0));
    assert_eq!(w.probe(0.9), 1.0);

    let mut fresh = L::new();
    fresh.set_levels_kept(2);
    assert_eq!(
        (fresh.levels_kept(), fresh.level(), fresh.flats_held()),
        (2, None, 0)
    );
}

/// `set_levels_kept` takes 1 and 2 between frames (the default 1);
/// panics for any other value, and for 1 or 2 inside a frame (after
/// `begin_frame`, before its commit or `abandon`).
///
/// Mutations caught: the value check missing; the frame check missing.
#[test]
#[ignore = "h1"]
fn set_levels_kept_panics() {
    let mut layer = L::new();
    assert_eq!(layer.levels_kept(), 1, "default");
    layer.set_levels_kept(2);
    assert_eq!(layer.levels_kept(), 2);
    layer.set_levels_kept(1);
    assert_eq!(layer.levels_kept(), 1);
    for n in [0u8, 3, 4, u8::MAX] {
        let mut layer = L::new();
        let r = catch_unwind(AssertUnwindSafe(|| layer.set_levels_kept(n)));
        assert!(r.is_err(), "set_levels_kept({n}) returned");
    }
    for n in [1u8, 2] {
        let mut layer = L::new();
        layer.begin_frame(3.0);
        let r = catch_unwind(AssertUnwindSafe(|| layer.set_levels_kept(n)));
        assert!(r.is_err(), "set_levels_kept({n}) inside a frame returned");
    }
    let mut layer = L::new();
    layer.begin_frame(3.0);
    layer.abandon();
    layer.set_levels_kept(2);
    assert_eq!(layer.levels_kept(), 2, "after abandon");
}

/// Level 2 (paths 8, 7: ids 0, 1), level 4 (paths 9, 7: ids 2, 3), level
/// 16 (path 7: id 4), nothing released: current 16, kept 4, retirees
/// level 2's. `flats_held` 3 and `flat_bytes_held` the Σ over ids 2, 3,
/// 4 (both levels, no retiree); `take_all_flats` gives the current
/// level's (4), the kept level's in its map's order (path 7's id 3, path
/// 9's id 2), then the retirees in retirement order (path 7's id 1, path
/// 8's id 0). After it: level `None`, nothing held, levels kept still 2,
/// and a frame at the old kept level's norm uploads its paths again.
///
/// Mutations caught: `flats_held` or `flat_bytes_held` counting one
/// level, or the retirees; `take_all_flats` leaving out the kept level,
/// or taking it after the retirees, or resetting the setting.
#[test]
#[ignore = "h1"]
fn counts_and_take_all_flats_order() {
    let mut w = World::kept(2);
    w.frame(1.5, &[8, 7]);
    w.frame(3.0, &[9, 7]);
    w.frame(12.0, &[7]);
    assert_eq!(w.layer.level(), Some(16.0));
    assert_eq!(w.layer.flats_held(), 3);
    let bytes: u64 = [2, 3, 4].iter().map(|&i| w.r.flats[&FlatId(i)]).sum();
    assert_eq!(w.layer.flat_bytes_held(&w.r), Ok(bytes));
    let all = w.layer.take_all_flats();
    assert_eq!(all, [FlatId(4), FlatId(3), FlatId(2), FlatId(1), FlatId(0)]);
    assert_eq!(w.layer.level(), None);
    assert_eq!(w.layer.flats_held(), 0);
    assert_eq!(w.layer.flat_bytes_held(&w.r), Ok(0));
    assert_eq!(w.layer.levels_kept(), 2, "the setting stays");
    assert!(w.layer.take_all_flats().is_empty());
    let out = w.frame(3.0, &[9, 7]);
    assert_eq!(out.level, 4.0);
    assert_eq!(out.flats.uploaded, 2, "nothing of level 4 held");
}

/// `forget_all` on a layer holding a current and a kept level forgets
/// both: level `None`, `flats_held` 0, `take_all_flats` empty, levels
/// kept still 2; a frame at the kept level's norm then uploads.
///
/// Mutations caught: `forget_all` keeping the kept level's map, or
/// resetting the setting.
#[test]
#[ignore = "h1"]
fn forget_all_drops_both_levels() {
    let mut w = World::kept(2);
    run(&mut w, &[1.5, 3.0]);
    assert_eq!(w.layer.flats_held(), 4);
    w.layer.forget_all();
    assert_eq!(w.layer.level(), None);
    assert_eq!(w.layer.flats_held(), 0);
    assert_eq!(w.layer.flat_bytes_held(&w.r), Ok(0));
    assert!(w.layer.take_all_flats().is_empty());
    assert_eq!(w.layer.levels_kept(), 2, "the setting stays");
    let out = w.frame(1.5, &[7, 8]);
    assert_eq!(out.level, 2.0);
    assert_eq!(out.flats.uploaded, 2, "level 2's flats forgotten");
}

/// With ℓ = 4, ℓ' = 2: a commit to a third level (16) failing at its
/// upload, and a reversal (0.9 → 2) failing at `rasterize_placed_all`,
/// each leave the renderer's ids, the level, `flats_held` and both
/// levels as before: afterwards 0.9 still returns to 2 and hits its
/// flats with no upload.
///
/// Mutations caught: the swap or the retirement done before the calls
/// succeed.
#[test]
#[ignore = "h1"]
fn failed_commits_keep_both_levels() {
    for point in ["third level, upload", "reversal, rasterize_placed_all"] {
        let mut w = World::kept(2);
        run(&mut w, &[1.5, 3.0]);
        let held = w.r.held();
        let flats = w.layer.flats_held();
        let norm = if point.starts_with("third") {
            w.r.fail_upload = true;
            12.0
        } else {
            w.r.fail_placed_all = true;
            0.9
        };
        w.layer.begin_frame(norm);
        w.key += 1;
        w.layer
            .request_with(w.key, |_, f| {
                let (r, _) =
                    f.request_flat(7, |level| flatten(&path_of(7), FillRule::NonZero, level))?;
                Ok::<_, Error>((Make::Placed(r, UNIT), ()))
            })
            .expect("requests");
        assert!(w.layer.commit_flat(&mut w.r).is_err(), "{point}");
        assert_eq!(w.r.held(), held, "{point}: the renderer's ids");
        assert_eq!(w.layer.level(), Some(4.0), "{point}: the level");
        assert_eq!(w.layer.flats_held(), flats, "{point}: flats_held");
        w.r.fail_upload = false;
        w.r.fail_placed_all = false;
        let out = w.frame(0.9, &[7, 8]);
        assert_eq!(out.level, 2.0, "{point}: the kept level");
        assert_eq!(out.flats.uploaded, 0, "{point}: no upload");
        assert_eq!(w.held_levels(), vec![2.0, 4.0], "{point}");
    }
}

/// design/017's rule: ℓ if the norm is in (ℓ/4, ℓ], else the smallest
/// power of two at least the norm.
fn today(level: Option<f64>, norm: f64) -> f64 {
    match level {
        Some(l) if norm <= l && norm > l / 4.0 => l,
        _ => {
            let mut p = 1.0f64;
            while p < norm {
                p *= 2.0;
            }
            while p / 2.0 >= norm {
                p /= 2.0;
            }
            p
        }
    }
}

/// Every sequence of this file, and the probes of `rule_at_band_ends`,
/// at levels kept 1: a layer that never calls `set_levels_kept` and one
/// that calls `set_levels_kept(1)` give equal levels, `FlatRef`s, `make`
/// calls, `CommittedFlats`, release counts and release order, flats held
/// and bytes, every level design/017's rule, and never more than one
/// level held.
///
/// Mutations caught: the kept level's rule or maps active at levels kept
/// 1; `set_levels_kept(1)` changing anything on a layer with no kept
/// level.
#[test]
fn levels_kept_1_is_today() {
    let sequences: [&[f64]; 6] = [
        &[6.0, 1.9, 2.1, 1.9, 2.1],
        &[0.6, 2.1, 1.9, 2.1],
        &[1.5, 3.0, 0.9, 2.1],
        &[1.065, 4.26, 1.065, 4.26],
        &[1.5, 3.0, 12.0, 3.0, 1.5],
        &[1.5, 6.0, 1.5, 6.0, 1.0],
    ];
    for seq in sequences {
        let mut never = World::new();
        let mut set = World::new();
        set.layer.set_levels_kept(1);
        assert_eq!(set.layer.levels_kept(), 1);
        assert_eq!(never.layer.levels_kept(), 1);
        for &norm in seq {
            let what = format!("{seq:?} at {norm}");
            let want = today(never.layer.level(), norm);
            for probe in [up(norm), norm / 2.0, norm * 2.0] {
                let want = today(never.layer.level(), probe);
                assert_eq!(never.probe(probe), want, "{what}: probe {probe}");
                assert_eq!(set.probe(probe), want, "{what}: probe {probe}");
            }
            let a = never.frame(norm, &[7, 8]);
            let b = set.frame(norm, &[7, 8]);
            assert_eq!(a.level, want, "{what}: today's rule");
            assert_eq!(a, b, "{what}: the frame");
            let (ra, la) = never.settle();
            let (rb, lb) = set.settle();
            assert_eq!((ra, &la), (rb, &lb), "{what}: releases");
            assert!(never.held_levels().len() <= 1, "{what}: one level");
            assert_eq!(never.r.held(), set.r.held(), "{what}: held ids");
            never.counts_match(&what);
            set.counts_match(&what);
        }
    }
}
