// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Step rl1-t of design/015 ("Testing plan", item "Model (rl1-t)"): the
//! retention layer's seeded model tests, without a GPU.
//!
//! - [`Fake`]: a renderer implementing `Renderer` and `Intermediates`. Ids
//!   are never reused (a successor renderer starts above its
//!   predecessor's ids), a release of an unknown id is an error, fills
//!   equal to a scripted one are refused (`rasterize_all` then retains
//!   none), each render issues the next value, completions arrive in any
//!   order and `completed` advances only over a prefix, and `bytes` is
//!   scripted per raster (a bound until the raster's value completes).
//! - [`Subject`]: the layer's calls behind a trait of this file's own,
//!   implemented by `spinext_retain::Layer` and by [`ModelLayer`], this
//!   file's plain model of the contract (a `BTreeMap`), which stands in
//!   for the layer until step rl1 lands and carries the design's four
//!   mutations.
//! - [`run`]: 200 seeded operations (request, hit or miss, the closure
//!   failing on a scripted key; duplicate request; commit, accepted or
//!   refused; abandon; issued; completions; `release_due`;
//!   `take_retired`; `take_all`; `forget_all`) on a subject, compared
//!   after every operation with [`Shadow`], written from design/015's
//!   text, by invariants L1 to L7, plus: the closure's `Preparer` gives
//!   what the one-shot `prepare` gives, and each seed run twice releases
//!   the same rasters in the same order.
//!
//! Seeds: [`SEEDS`] (10,000 in release builds, 1,000 in debug builds).
//!
//! Every test that drives `Layer` is ignored until step rl1 implements
//! it (`#[ignore = "rl1"]`); the fake, the harness on [`ModelLayer`] and
//! the four mutations run now.
//!
//! Readings of the design where its text leaves the layer's behaviour
//! open are named `READING` in comments where a check depends on them.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::hash::{BuildHasher, RandomState};
use std::panic::{AssertUnwindSafe, catch_unwind};

use std::cell::{Cell, RefCell};

use spinext_core::{
    Color, Error, Fill, FillRule, Frame, Instance, Intermediates, Path, Point, PreparedFill,
    Preparer, RasterBytes, RasterId, RasterValue, Rect, Renderer, SurfaceSize, Target, TileSize,
    TimelineValue, Transform, prepare, validate_prepared_fill, validate_render,
};
use spinext_retain::{Committed, Layer, Want, WordBuild};

/// Seeds per harness run: design/015 asks 10,000, as design/014's model
/// tests; debug builds run a tenth.
const SEEDS: u64 = if cfg!(debug_assertions) {
    1_000
} else {
    10_000
};

/// Operations per seed.
const OPS: usize = 200;

/// Keys are drawn from `0..KEYS`, few enough that frames hit often.
const KEYS: u8 = 12;

/// The caller's key.
type Key = u8;

/// The caller's per-raster value: a serial number of the closure call
/// that made the raster, so a hit can be checked to return its maker's.
type Val = u32;

/// The closure's error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MakeError(Key);

// ---------------------------------------------------------------------
// Seeded randomness.

/// SplitMix64: a fixed, seeded sequence.
#[derive(Clone)]
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in [0, n).
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    /// True `p` times in 100.
    fn percent(&mut self, p: u64) -> bool {
        self.below(100) < p
    }
}

// ---------------------------------------------------------------------
// Fills.

/// The fill a key describes: distinct keys give distinct prepared fills
/// (checked by `fills_of_distinct_keys_differ`), with a curve so that
/// the `Preparer` flattens.
fn fill_of(key: Key) -> Fill {
    let k = f64::from(key);
    let mut path = Path::new();
    path.move_to(1.0 + k * 0.5, 1.0);
    path.line_to(9.0 + k, 2.0 + k * 0.25);
    path.quad_to(Point::new(12.0, 6.0 + k), Point::new(5.0 + k * 0.75, 11.0));
    for i in 0..u32::from(key % 3) {
        path.line_to(2.0 + f64::from(i), 8.0 - f64::from(i) * 0.5);
    }
    path.close();
    Fill {
        path,
        rule: if key.is_multiple_of(2) {
            FillRule::NonZero
        } else {
            FillRule::EvenOdd
        },
        transform: Transform::new(1.0 + k / 16.0, k / 32.0, 0.0, 1.0),
    }
}

/// The one-shot preparation of a key's fill.
fn prepared_of(key: Key) -> PreparedFill {
    prepare(&fill_of(key)).expect("the test fills are valid")
}

// ---------------------------------------------------------------------
// The fake renderer.

/// A raster the fake holds.
#[derive(Clone, Debug)]
struct FakeRaster {
    fill: PreparedFill,
    /// The value of the render that flushed its fill; `None` while
    /// queued.
    ready_at: Option<TimelineValue>,
}

/// The fake's timeline: issued per render, completions in any order.
#[derive(Clone, Debug, Default)]
struct FakeTimeline {
    issued: TimelineValue,
    completed: TimelineValue,
    /// Values completed above `completed` (out of order).
    done: BTreeSet<u64>,
}

impl FakeTimeline {
    fn complete(&mut self, v: u64) {
        assert!(
            v > self.completed.get() && v <= self.issued.get(),
            "fake: completing {v}, which is not in flight"
        );
        assert!(self.done.insert(v), "fake: {v} completed twice");
        self.complete_prefix();
    }
}

/// The error the fake gives for a refused fill: the trait allows only
/// `TooManySegments` and `PreparedVertexOutOfRange`; this one carries
/// the fill's segment count so it is recognisable.
fn refusal(fill: &PreparedFill) -> Error {
    Error::PreparedVertexOutOfRange {
        x: fill.segments.len() as i64,
        y: -7,
    }
}

/// A renderer that keeps each raster's fill and draws nothing.
struct Fake {
    /// The next id issued; ids are never reused.
    next: u32,
    held: BTreeMap<RasterId, FakeRaster>,
    /// The scripted refusal: a fill equal to this one is refused.
    refuse: Option<PreparedFill>,
    timeline: RefCell<FakeTimeline>,
    /// Each `rasterize_all` call's fills, refused calls included.
    batches: Vec<Vec<PreparedFill>>,
    /// Every release, in order.
    releases: Vec<RasterId>,
    /// `wait_until` calls.
    waits: Cell<usize>,
}

impl Fake {
    fn new() -> Self {
        Self::starting_at(0, TimelineValue::ZERO)
    }

    fn starting_at(next: u32, value: TimelineValue) -> Self {
        Self {
            next,
            held: BTreeMap::new(),
            refuse: None,
            timeline: RefCell::new(FakeTimeline {
                issued: value,
                completed: value,
                done: BTreeSet::new(),
            }),
            batches: Vec::new(),
            releases: Vec::new(),
            waits: Cell::new(0),
        }
    }

    /// The renderer that replaces this one after it is dropped: its ids
    /// start above every id this one issued, so a stale id is never
    /// mistaken for a live one, and its timeline continues from this
    /// one's last issued value, all of it complete.
    fn successor(&self) -> Self {
        let issued = self.timeline.borrow().issued;
        Self::starting_at(self.next + (1 << 20), issued)
    }

    fn held_ids(&self) -> BTreeSet<RasterId> {
        self.held.keys().copied().collect()
    }

    fn issued(&self) -> TimelineValue {
        self.timeline.borrow().issued
    }

    /// The values issued and not completed.
    fn in_flight(&self) -> Vec<u64> {
        let t = self.timeline.borrow();
        (t.completed.get() + 1..=t.issued.get())
            .filter(|v| !t.done.contains(v))
            .collect()
    }

    fn complete(&mut self, v: u64) {
        self.timeline.borrow_mut().complete(v);
    }

    fn check(&self, fill: &PreparedFill) -> Result<(), Error> {
        validate_prepared_fill(fill)?;
        if self.refuse.as_ref() == Some(fill) {
            return Err(refusal(fill));
        }
        Ok(())
    }

    fn unknown(raster: RasterId) -> Error {
        Error::UnknownRaster {
            raster,
            instance: None,
        }
    }
}

impl Renderer for Fake {
    fn name(&self) -> &str {
        "fake"
    }

    fn rasterize(&mut self, fill: &PreparedFill) -> Result<RasterId, Error> {
        self.check(fill)?;
        let id = RasterId(self.next);
        self.next += 1;
        self.held.insert(
            id,
            FakeRaster {
                fill: fill.clone(),
                ready_at: None,
            },
        );
        Ok(id)
    }

    fn rasterize_all(&mut self, fills: &[PreparedFill]) -> Result<Vec<RasterId>, Error> {
        self.batches.push(fills.to_vec());
        for fill in fills {
            self.check(fill)?;
        }
        fills.iter().map(|f| self.rasterize(f)).collect()
    }

    fn release(&mut self, raster: RasterId) -> Result<(), Error> {
        self.held.remove(&raster).ok_or(Self::unknown(raster))?;
        self.releases.push(raster);
        Ok(())
    }

    fn raster_value(&mut self, raster: RasterId) -> Result<RasterValue, Error> {
        self.held
            .get(&raster)
            .map(|_| RasterValue::new())
            .ok_or(Self::unknown(raster))
    }

    /// Validates the frame against the rasters held, then issues the
    /// next value, which flushes every queued fill.
    fn render(&mut self, frame: &Frame, _tile: TileSize, target: &mut Target) -> Result<(), Error> {
        validate_render(frame, target, |id| self.held.contains_key(&id))?;
        let v = {
            let mut t = self.timeline.borrow_mut();
            t.issued = t.issued.next();
            t.issued
        };
        for r in self.held.values_mut() {
            r.ready_at.get_or_insert(v);
        }
        Ok(())
    }
}

impl Intermediates for Fake {
    fn completed(&self) -> TimelineValue {
        self.timeline.borrow().completed
    }

    fn ready_at(&self, raster: RasterId) -> Result<Option<TimelineValue>, Error> {
        self.held
            .get(&raster)
            .map(|r| r.ready_at)
            .ok_or(Self::unknown(raster))
    }

    /// Completes every value up to `value` at once (a fake cannot block)
    /// and counts the wait.
    fn wait_until(&self, value: TimelineValue) {
        let mut t = self.timeline.borrow_mut();
        assert!(value <= t.issued, "fake: wait_until above issued");
        self.waits.set(self.waits.get() + 1);
        while t.completed < value {
            let v = t.completed.get() + 1;
            if !t.done.contains(&v) {
                t.done.insert(v);
            }
            t.complete_prefix();
        }
    }

    /// Scripted: the canonical size of the raster's segment count as
    /// entries over `1 + id % 4` rows, exact once its value completed,
    /// else that plus 64 as a bound.
    fn bytes(&self, raster: RasterId) -> Result<RasterBytes, Error> {
        let r = self.held.get(&raster).ok_or(Self::unknown(raster))?;
        let size = RasterBytes::size(r.fill.segments.len() as u64, 2 + u64::from(raster.0 % 4));
        let exact = r.ready_at.is_some_and(|v| v <= self.completed());
        Ok(RasterBytes {
            bytes: if exact { size } else { size + 64 },
            exact,
        })
    }
}

impl FakeTimeline {
    fn complete_prefix(&mut self) {
        while self.done.remove(&(self.completed.get() + 1)) {
            self.completed = self.completed.next();
        }
    }
}

// ---------------------------------------------------------------------
// The subject: the layer's calls behind a trait.

/// The layer's calls, so one harness drives `Layer` and [`ModelLayer`].
trait Subject {
    /// The want a request returns.
    type W: Copy + Eq + Debug;

    fn request<E>(
        &mut self,
        key: Key,
        make: impl FnOnce(&mut Preparer) -> Result<(PreparedFill, Val), E>,
    ) -> Result<Self::W, E>;
    fn commit(&mut self, r: &mut Fake) -> Result<Committed<Val>, Error>;
    fn abandon(&mut self);
    fn issued(&mut self, value: TimelineValue);
    fn take_retired(&mut self) -> Vec<RasterId>;
    fn release_due(&mut self, r: &mut Fake) -> Result<usize, Error>;
    fn take_all(&mut self) -> Vec<RasterId>;
    fn forget_all(&mut self);
    fn len(&self) -> usize;
    fn bytes_held(&self, r: &Fake) -> Result<RasterBytes, Error>;
}

impl<S: BuildHasher + Default> Subject for Layer<Key, Val, S> {
    type W = Want;

    fn request<E>(
        &mut self,
        key: Key,
        make: impl FnOnce(&mut Preparer) -> Result<(PreparedFill, Val), E>,
    ) -> Result<Want, E> {
        Layer::request(self, key, make)
    }
    fn commit(&mut self, r: &mut Fake) -> Result<Committed<Val>, Error> {
        Layer::commit(self, r)
    }
    fn abandon(&mut self) {
        Layer::abandon(self)
    }
    fn issued(&mut self, value: TimelineValue) {
        Layer::issued(self, value)
    }
    fn take_retired(&mut self) -> Vec<RasterId> {
        Layer::take_retired(self)
    }
    fn release_due(&mut self, r: &mut Fake) -> Result<usize, Error> {
        Layer::release_due(self, r)
    }
    fn take_all(&mut self) -> Vec<RasterId> {
        Layer::take_all(self)
    }
    fn forget_all(&mut self) {
        Layer::forget_all(self)
    }
    fn len(&self) -> usize {
        Layer::len(self)
    }
    fn bytes_held(&self, r: &Fake) -> Result<RasterBytes, Error> {
        Layer::bytes_held(self, r)
    }
}

/// The design's four mutations (design/015, "Testing plan"), applied to
/// [`ModelLayer`] to show the harness catches each.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mutation {
    None,
    /// Commit also retires the frame's first hit.
    RetireRequested,
    /// `release_due` releases every retiree, due or not.
    ReleaseIgnoresTag,
    /// A refused commit keeps the frame's requests and misses.
    KeepMissesOnRefusal,
    /// A hit calls the closure too (its result discarded).
    MakeOnHit,
}

/// This file's plain model of the layer's contract, run as the subject.
struct ModelLayer {
    map: BTreeMap<Key, (RasterId, Val)>,
    /// The frame's distinct keys in request order.
    frame: Vec<Key>,
    /// The frame's misses in request order.
    misses: Vec<(Key, PreparedFill, Val)>,
    /// Retirees in retirement order, with their tags.
    retirees: Vec<(RasterId, TimelineValue)>,
    last_issued: TimelineValue,
    preparer: Preparer,
    mutation: Mutation,
}

/// [`ModelLayer`]'s want: the index in the frame's distinct keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ModelWant(usize);

impl ModelLayer {
    fn new(mutation: Mutation) -> Self {
        Self {
            map: BTreeMap::new(),
            frame: Vec::new(),
            misses: Vec::new(),
            retirees: Vec::new(),
            last_issued: TimelineValue::default(),
            preparer: Preparer::new(),
            mutation,
        }
    }

    fn drop_frame(&mut self) {
        self.frame.clear();
        self.misses.clear();
    }
}

impl Subject for ModelLayer {
    type W = ModelWant;

    fn request<E>(
        &mut self,
        key: Key,
        make: impl FnOnce(&mut Preparer) -> Result<(PreparedFill, Val), E>,
    ) -> Result<ModelWant, E> {
        if let Some(i) = self.frame.iter().position(|&k| k == key) {
            return Ok(ModelWant(i));
        }
        if self.map.contains_key(&key) {
            if self.mutation == Mutation::MakeOnHit {
                let _ = make(&mut self.preparer);
            }
        } else {
            match make(&mut self.preparer) {
                Ok((fill, v)) => self.misses.push((key, fill, v)),
                Err(e) => {
                    self.drop_frame();
                    return Err(e);
                }
            }
        }
        self.frame.push(key);
        Ok(ModelWant(self.frame.len() - 1))
    }

    fn commit(&mut self, r: &mut Fake) -> Result<Committed<Val>, Error> {
        let fills: Vec<PreparedFill> = self.misses.iter().map(|m| m.1.clone()).collect();
        let ids = if fills.is_empty() {
            Vec::new()
        } else {
            match r.rasterize_all(&fills) {
                Ok(ids) => ids,
                Err(e) => {
                    if self.mutation != Mutation::KeepMissesOnRefusal {
                        self.drop_frame();
                    }
                    return Err(e);
                }
            }
        };
        let first_hit = self
            .frame
            .iter()
            .copied()
            .find(|k| self.map.contains_key(k));
        let segments = fills.iter().map(|f| f.segments.len()).sum();
        for ((key, _, v), id) in self.misses.iter().zip(ids) {
            self.map.insert(*key, (id, *v));
        }
        let rasters = self.frame.iter().map(|k| self.map[k]).collect();
        let requested: BTreeSet<Key> = self.frame.iter().copied().collect();
        let mut retire: Vec<Key> = self
            .map
            .keys()
            .copied()
            .filter(|k| !requested.contains(k))
            .collect();
        if self.mutation == Mutation::RetireRequested {
            retire.extend(first_hit);
        }
        for k in retire {
            let (id, _) = self.map.remove(&k).unwrap();
            self.retirees.push((id, self.last_issued));
        }
        let prepared = self.misses.len();
        self.drop_frame();
        Ok(Committed {
            rasters,
            prepared,
            segments,
        })
    }

    fn abandon(&mut self) {
        self.drop_frame();
    }

    fn issued(&mut self, value: TimelineValue) {
        self.last_issued = value;
    }

    fn take_retired(&mut self) -> Vec<RasterId> {
        self.retirees.drain(..).map(|(id, _)| id).collect()
    }

    fn release_due(&mut self, r: &mut Fake) -> Result<usize, Error> {
        let completed = r.completed();
        let ignore = self.mutation == Mutation::ReleaseIgnoresTag;
        let (due, keep): (Vec<_>, Vec<_>) = self
            .retirees
            .iter()
            .partition(|(_, tag)| ignore || *tag <= completed);
        self.retirees = keep;
        for (id, _) in &due {
            r.release(*id)?;
        }
        Ok(due.len())
    }

    fn take_all(&mut self) -> Vec<RasterId> {
        let mut out: Vec<RasterId> = self.map.values().map(|(id, _)| *id).collect();
        out.extend(self.retirees.iter().map(|(id, _)| *id));
        self.map.clear();
        self.retirees.clear();
        self.drop_frame();
        out
    }

    fn forget_all(&mut self) {
        self.map.clear();
        self.retirees.clear();
        self.drop_frame();
    }

    fn len(&self) -> usize {
        self.map.len()
    }

    fn bytes_held(&self, r: &Fake) -> Result<RasterBytes, Error> {
        let mut sum = RasterBytes {
            bytes: 0,
            exact: true,
        };
        for (id, _) in self.map.values() {
            let b = r.bytes(*id)?;
            sum.bytes += b.bytes;
            sum.exact &= b.exact;
        }
        Ok(sum)
    }
}

// ---------------------------------------------------------------------
// The shadow and the harness.

/// A raster the shadow says the layer holds: the fill it was made from
/// (the design's `BTreeMap` from key to fill), the caller's value, and
/// the id learned at the commit that made it.
#[derive(Clone, Debug, PartialEq)]
struct Made {
    fill: PreparedFill,
    v: Val,
    id: RasterId,
}

/// The shadow: design/015's contract as plain data.
#[derive(Clone, Debug, Default)]
struct Shadow {
    held: BTreeMap<Key, Made>,
    /// The keys of the last frame committed (emptied by `take_all` and
    /// `forget_all`).
    last_frame: BTreeSet<Key>,
    /// Retirees and their tags.
    retirees: BTreeMap<RasterId, TimelineValue>,
    /// The last value given to `issued`.
    /// READING: before any `issued`, retirees are tagged
    /// `TimelineValue::default()` (due at once); `take_all` keeps the
    /// value, since it empties the layer's rasters, not the renderer's
    /// timeline.
    last_issued: TimelineValue,
}

/// The frame being built, as the harness saw it.
struct OpenFrame<W> {
    keys: Vec<Key>,
    wants: Vec<W>,
    misses: Vec<(Key, PreparedFill, Val)>,
    /// The key whose closure fails in this frame (scripted).
    failing: Option<Key>,
    /// The shadow's held map and the fake's rasters at the frame's first
    /// request, for L4.
    start_held: BTreeMap<Key, Made>,
    start_renderer: BTreeSet<RasterId>,
    /// Releases made since the frame's first request.
    released_since: BTreeSet<RasterId>,
}

/// What a run records: every release or hand-back of a raster by the
/// layer, in order (for the determinism check), and coverage counts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Outcome {
    releases: Vec<(&'static str, Vec<RasterId>)>,
    stats: Stats,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Stats {
    hits: usize,
    misses: usize,
    duplicates: usize,
    make_failures: usize,
    commits: usize,
    refusals: usize,
    abandons: usize,
    issued: usize,
    completions: usize,
    release_due: usize,
    /// `release_due` calls that left a retiree whose tag was not
    /// complete.
    held_back: usize,
    released_by_due: usize,
    take_retired: usize,
    take_all: usize,
    forget_all: usize,
}

impl Stats {
    fn add(&mut self, o: &Stats) {
        self.hits += o.hits;
        self.misses += o.misses;
        self.duplicates += o.duplicates;
        self.make_failures += o.make_failures;
        self.commits += o.commits;
        self.refusals += o.refusals;
        self.abandons += o.abandons;
        self.issued += o.issued;
        self.completions += o.completions;
        self.release_due += o.release_due;
        self.held_back += o.held_back;
        self.released_by_due += o.released_by_due;
        self.take_retired += o.take_retired;
        self.take_all += o.take_all;
        self.forget_all += o.forget_all;
    }
}

/// One seeded run of [`OPS`] operations on `layer`, checking every
/// invariant after each.
fn run<L: Subject>(seed: u64, mut layer: L) -> Outcome {
    let mut h = Harness {
        rng: Rng(seed),
        r: Fake::new(),
        shadow: Shadow::default(),
        frame: None,
        next_val: 0,
        out: Outcome::default(),
    };
    for op in 0..OPS {
        h.step(&mut layer, seed, op);
        h.check(&layer, seed, op);
    }
    h.out
}

struct Harness<W> {
    rng: Rng,
    r: Fake,
    shadow: Shadow,
    frame: Option<OpenFrame<W>>,
    next_val: Val,
    out: Outcome,
}

impl<W: Copy + Eq + Debug> Harness<W> {
    fn step<L: Subject<W = W>>(&mut self, layer: &mut L, seed: u64, op: usize) {
        let open = self.frame.is_some();
        match self.rng.below(100) {
            0..40 => self.request(layer, seed, op),
            40..55 | 96..100 => self.commit(layer, seed, op),
            55..58 => {
                layer.abandon();
                self.frame = None;
                self.out.stats.abandons += 1;
            }
            // READING: `issued` is "the value of the render that names the
            // frame just committed", so the harness calls it only between
            // frames; mid-frame `issued` is left undefined.
            58..68 if !open => self.issued(layer, seed, op),
            58..68 => self.request(layer, seed, op),
            68..80 => {
                let flight = self.r.in_flight();
                if !flight.is_empty() {
                    let v = flight[self.rng.below(flight.len() as u64) as usize];
                    self.r.complete(v);
                    self.out.stats.completions += 1;
                }
            }
            80..88 => self.release_due(layer, seed, op),
            88..92 => self.take_retired(layer, seed, op),
            // READING: `take_all` and `forget_all` mid-frame (with requests
            // not yet committed) are left undefined; the harness calls
            // them only between frames.
            92..94 if !open => self.take_all(layer, seed, op),
            94..96 if !open => {
                layer.forget_all();
                self.r = self.r.successor();
                // READING: whether `forget_all` keeps the last issued value
                // is open; the successor's timeline continues complete
                // from the old one's issued value, so both readings tag
                // and release alike, and the shadow keeps it.
                self.shadow.held.clear();
                self.shadow.retirees.clear();
                self.shadow.last_frame.clear();
                self.out.stats.forget_all += 1;
            }
            _ => self.request(layer, seed, op),
        }
    }

    fn released(&mut self, ids: &[RasterId]) {
        if let Some(f) = &mut self.frame {
            f.released_since.extend(ids.iter().copied());
        }
    }

    fn request<L: Subject<W = W>>(&mut self, layer: &mut L, seed: u64, op: usize) {
        if self.frame.is_none() {
            let failing = self
                .rng
                .percent(15)
                .then(|| self.rng.below(u64::from(KEYS)) as Key);
            self.frame = Some(OpenFrame {
                keys: Vec::new(),
                wants: Vec::new(),
                misses: Vec::new(),
                failing,
                start_held: self.shadow.held.clone(),
                start_renderer: self.r.held_ids(),
                released_since: BTreeSet::new(),
            });
        }
        let f = self.frame.as_ref().unwrap();
        let key = if !f.keys.is_empty() && self.rng.percent(15) {
            f.keys[self.rng.below(f.keys.len() as u64) as usize]
        } else {
            self.rng.below(u64::from(KEYS)) as Key
        };
        let dup = f.keys.iter().position(|&k| k == key);
        let hit = self.shadow.held.contains_key(&key);
        // READING: a duplicate request of a key that missed earlier in the
        // frame does not call the closure again ("a miss calls it once";
        // "a key requested twice in a frame is one want").
        let expect_call = dup.is_none() && !hit;
        let fails = f.failing == Some(key);
        let v_new = self.next_val;
        let mut calls = 0;
        let mut made = None;
        let res = layer.request(key, |p: &mut Preparer| {
            calls += 1;
            let fill = fill_of(key);
            let a = p.prepare(&fill);
            assert_eq!(
                a,
                prepare(&fill),
                "seed {seed} op {op}: the closure's Preparer differs from the one-shot prepare"
            );
            let a = a.expect("the test fills are valid");
            made = Some(a.clone());
            if fails {
                Err(MakeError(key))
            } else {
                Ok((a, v_new))
            }
        });
        assert!(
            calls == usize::from(expect_call),
            "L2: seed {seed} op {op}: key {key} called the closure {calls} times; the shadow \
             expects {} (held {hit}, earlier in frame {})",
            usize::from(expect_call),
            dup.is_some()
        );
        match res {
            Err(e) => {
                assert!(
                    expect_call && fails && e == MakeError(key),
                    "L4: seed {seed} op {op}: key {key} failed with {e:?} unexpectedly"
                );
                self.out.stats.make_failures += 1;
                self.frame_failed(layer, seed, op, "a failed request");
            }
            Ok(w) => {
                assert!(
                    !(expect_call && fails),
                    "L4: seed {seed} op {op}: the closure failed but the request succeeded"
                );
                let f = self.frame.as_mut().unwrap();
                if let Some(i) = dup {
                    assert_eq!(
                        w, f.wants[i],
                        "L3: seed {seed} op {op}: key {key} requested twice gave two wants"
                    );
                    self.out.stats.duplicates += 1;
                } else {
                    assert!(
                        !f.wants.contains(&w),
                        "L3: seed {seed} op {op}: key {key} shares a want with another key"
                    );
                    f.keys.push(key);
                    f.wants.push(w);
                    if expect_call {
                        f.misses.push((key, made.unwrap(), v_new));
                        self.next_val += 1;
                        self.out.stats.misses += 1;
                    } else {
                        self.out.stats.hits += 1;
                    }
                }
            }
        }
    }

    /// L4 after a failed request or commit: the layer and the renderer
    /// are as at the frame's first request (less the releases made
    /// since, which are not the frame's).
    fn frame_failed<L: Subject<W = W>>(&mut self, layer: &L, seed: u64, op: usize, what: &str) {
        let f = self.frame.take().expect("a frame was open");
        assert_eq!(
            self.shadow.held, f.start_held,
            "L4: seed {seed} op {op}: shadow changed within a frame"
        );
        assert_eq!(
            layer.len(),
            f.start_held.len(),
            "L4: seed {seed} op {op}: after {what}, the layer holds a different count than \
             before the frame"
        );
        let expect: BTreeSet<RasterId> = f
            .start_renderer
            .difference(&f.released_since)
            .copied()
            .collect();
        assert_eq!(
            self.r.held_ids(),
            expect,
            "L4: seed {seed} op {op}: after {what}, the renderer holds other rasters than before \
             the frame"
        );
    }

    fn commit<L: Subject<W = W>>(&mut self, layer: &mut L, seed: u64, op: usize) {
        let empty = OpenFrame {
            keys: Vec::new(),
            wants: Vec::new(),
            misses: Vec::new(),
            failing: None,
            start_held: self.shadow.held.clone(),
            start_renderer: self.r.held_ids(),
            released_since: BTreeSet::new(),
        };
        // READING: a commit with no request since the last commit is a
        // frame that requested nothing, so it retires every held key.
        let f = self.frame.take().unwrap_or(empty);
        // The scripted refusal: one of the misses (a refused commit), or
        // now and then a fill no miss has (an accepted one).
        self.r.refuse = if !f.misses.is_empty() && self.rng.percent(25) {
            Some(
                f.misses[self.rng.below(f.misses.len() as u64) as usize]
                    .1
                    .clone(),
            )
        } else if self.rng.percent(5) {
            Some(prepared_of(self.rng.below(u64::from(KEYS)) as Key))
        } else {
            None
        };
        let refused = self
            .r
            .refuse
            .as_ref()
            .filter(|r| f.misses.iter().any(|m| &m.1 == *r))
            .cloned();
        let before = self.r.held_ids();
        let batches = self.r.batches.len();
        let res = layer.commit(&mut self.r);
        self.r.refuse = None;
        let fills: Vec<PreparedFill> = f.misses.iter().map(|m| m.1.clone()).collect();
        if let Some(bad) = refused {
            let e = res.err().unwrap_or_else(|| {
                panic!("L4: seed {seed} op {op}: commit succeeded though a miss was refused")
            });
            assert_eq!(
                e,
                refusal(&bad),
                "L4: seed {seed} op {op}: commit's error is not the renderer's"
            );
            assert_eq!(
                self.r.held_ids(),
                before,
                "L4: seed {seed} op {op}: a refused commit changed the renderer"
            );
            self.out.stats.refusals += 1;
            self.frame = Some(f);
            self.frame_failed(layer, seed, op, "a refused commit");
            return;
        }
        let c = res.unwrap_or_else(|e| panic!("L3: seed {seed} op {op}: commit failed: {e:?}"));
        self.out.stats.commits += 1;
        // One `rasterize_all` of the misses in request order.
        // READING: with no miss, whether `rasterize_all` is called with an
        // empty slice is open; at most one call is required.
        let new_batches = &self.r.batches[batches..];
        if fills.is_empty() {
            assert!(
                new_batches.len() <= 1 && new_batches.iter().all(|b| b.is_empty()),
                "L3: seed {seed} op {op}: a commit with no miss rasterized"
            );
        } else {
            assert!(
                new_batches.len() == 1 && new_batches[0] == fills,
                "L3: seed {seed} op {op}: the misses were not one rasterize_all in request order"
            );
        }
        assert_eq!(
            c.rasters.len(),
            f.keys.len(),
            "L3: seed {seed} op {op}: one raster per want"
        );
        assert_eq!(c.prepared, fills.len(), "L3: seed {seed} op {op}: prepared");
        assert_eq!(
            c.segments,
            fills.iter().map(|f| f.segments.len()).sum::<usize>(),
            "L3: seed {seed} op {op}: segments"
        );
        let mut held = BTreeMap::new();
        let mut seen = BTreeSet::new();
        for (i, &key) in f.keys.iter().enumerate() {
            let (id, v) = c.rasters[i];
            assert!(
                seen.insert(id),
                "L3: seed {seed} op {op}: two wants resolve to one raster {id:?}"
            );
            let raster = self.r.held.get(&id).unwrap_or_else(|| {
                panic!("L1: seed {seed} op {op}: want {i} resolves to {id:?}, not held")
            });
            let made = if let Some(m) = self.shadow.held.get(&key) {
                assert!(
                    id == m.id && v == m.v,
                    "L3: seed {seed} op {op}: hit on key {key} gave {id:?}/{v}, held {:?}/{}",
                    m.id,
                    m.v
                );
                m.clone()
            } else {
                let (_, fill, mv) = f.misses.iter().find(|m| m.0 == key).unwrap();
                assert!(
                    !before.contains(&id) && v == *mv,
                    "L3: seed {seed} op {op}: miss on key {key} gave {id:?}/{v}, not a new raster \
                     with value {mv}"
                );
                Made {
                    fill: fill.clone(),
                    v,
                    id,
                }
            };
            assert_eq!(
                raster.fill,
                prepared_of(key),
                "L3: seed {seed} op {op}: want {i} resolves to a raster not made from key {key}"
            );
            held.insert(key, made);
        }
        let old = std::mem::replace(&mut self.shadow.held, held);
        for (key, m) in old {
            if !self.shadow.held.contains_key(&key) {
                self.shadow.retirees.insert(m.id, self.shadow.last_issued);
            }
        }
        self.shadow.last_frame = f.keys.iter().copied().collect();
    }

    fn issued<L: Subject<W = W>>(&mut self, layer: &mut L, seed: u64, op: usize) {
        let size = SurfaceSize::new(16, 16);
        let mut frame = Frame::new(size, Color::WHITE);
        for m in self.shadow.held.values() {
            frame.instances.push(Instance {
                raster: m.id,
                dx: 0,
                dy: 0,
                color: Color::WHITE,
                opacity: 255,
                clip: Rect::of_surface(size),
                group: 0,
            });
        }
        let mut target = Target::new(size);
        self.r
            .render(&frame, TileSize::T4, &mut target)
            .unwrap_or_else(|e| {
                panic!("L1: seed {seed} op {op}: rendering the held rasters failed: {e:?}")
            });
        let v = self.r.issued();
        layer.issued(v);
        self.shadow.last_issued = v;
        self.out.stats.issued += 1;
    }

    fn release_due<L: Subject<W = W>>(&mut self, layer: &mut L, seed: u64, op: usize) {
        let completed = self.r.completed();
        let due: BTreeSet<RasterId> = self
            .shadow
            .retirees
            .iter()
            .filter(|(_, tag)| **tag <= completed)
            .map(|(id, _)| *id)
            .collect();
        let waits = self.r.waits.get();
        let first = self.r.releases.len();
        let n = layer
            .release_due(&mut self.r)
            .unwrap_or_else(|e| panic!("L5: seed {seed} op {op}: release_due failed: {e:?}"));
        let released = self.r.releases[first..].to_vec();
        let set: BTreeSet<RasterId> = released.iter().copied().collect();
        assert!(
            set == due && released.len() == due.len(),
            "L5: seed {seed} op {op}: release_due released {released:?}; due (tag ≤ completed \
             {completed:?}) are {due:?} of {:?}",
            self.shadow.retirees
        );
        assert_eq!(
            n,
            released.len(),
            "L5: seed {seed} op {op}: release_due's count"
        );
        assert_eq!(
            self.r.waits.get(),
            waits,
            "L5: seed {seed} op {op}: release_due waited"
        );
        if due.len() < self.shadow.retirees.len() {
            self.out.stats.held_back += 1;
        }
        self.shadow.retirees.retain(|id, _| !due.contains(id));
        self.out.stats.release_due += 1;
        self.out.stats.released_by_due += released.len();
        self.released(&released);
        self.out.releases.push(("release_due", released));
    }

    /// Releases rasters the layer handed back, as a caller would.
    fn release_handed_back(&mut self, ids: &[RasterId], seed: u64, op: usize, what: &str) {
        for &id in ids {
            self.r.release(id).unwrap_or_else(|e| {
                panic!(
                    "L1: seed {seed} op {op}: {what} gave {id:?}, which the renderer refuses: {e:?}"
                )
            });
        }
        self.released(ids);
    }

    fn take_retired<L: Subject<W = W>>(&mut self, layer: &mut L, seed: u64, op: usize) {
        let ids = layer.take_retired();
        let set: BTreeSet<RasterId> = ids.iter().copied().collect();
        let expect: BTreeSet<RasterId> = self.shadow.retirees.keys().copied().collect();
        assert!(
            set == expect && ids.len() == expect.len(),
            "L5: seed {seed} op {op}: take_retired gave {ids:?}, retirees are {expect:?}"
        );
        self.release_handed_back(&ids, seed, op, "take_retired");
        self.shadow.retirees.clear();
        self.out.stats.take_retired += 1;
        self.out.releases.push(("take_retired", ids));
    }

    fn take_all<L: Subject<W = W>>(&mut self, layer: &mut L, seed: u64, op: usize) {
        let ids = layer.take_all();
        let set: BTreeSet<RasterId> = ids.iter().copied().collect();
        let mut expect: BTreeSet<RasterId> = self.shadow.retirees.keys().copied().collect();
        expect.extend(self.shadow.held.values().map(|m| m.id));
        assert!(
            set == expect && ids.len() == expect.len(),
            "L1: seed {seed} op {op}: take_all gave {ids:?}, held and retired are {expect:?}"
        );
        self.release_handed_back(&ids, seed, op, "take_all");
        self.shadow.held.clear();
        self.shadow.retirees.clear();
        // READING: after `take_all` the layer holds nothing, so L6 is
        // taken as "the keys of the last frame committed since the layer
        // was last emptied".
        self.shadow.last_frame.clear();
        self.out.stats.take_all += 1;
        self.out.releases.push(("take_all", ids));
    }

    /// L1, L6 and L7, after every operation.
    fn check<L: Subject<W = W>>(&self, layer: &L, seed: u64, op: usize) {
        let mut ours: BTreeSet<RasterId> = self.shadow.retirees.keys().copied().collect();
        ours.extend(self.shadow.held.values().map(|m| m.id));
        assert_eq!(
            self.r.held_ids(),
            ours,
            "L1: seed {seed} op {op}: the renderer's rasters are not those the layer holds or \
             retires"
        );
        assert!(
            self.shadow
                .held
                .keys()
                .copied()
                .eq(self.shadow.last_frame.iter().copied()),
            "L6: seed {seed} op {op}: shadow held keys differ from the last frame's"
        );
        // READING: `len` counts the rasters held, not the retirees.
        assert_eq!(
            layer.len(),
            self.shadow.held.len(),
            "L6: seed {seed} op {op}: the layer holds {} keys; the last frame committed had {}",
            layer.len(),
            self.shadow.held.len()
        );
        // READING: an empty layer's `bytes_held` is 0 bytes, exact (the
        // sum over no rasters; "whether exact" as "every term exact").
        let mut expect = RasterBytes {
            bytes: 0,
            exact: true,
        };
        for m in self.shadow.held.values() {
            let b = self.r.bytes(m.id).expect("held by L1");
            expect.bytes += b.bytes;
            expect.exact &= b.exact;
        }
        let got = layer
            .bytes_held(&self.r)
            .unwrap_or_else(|e| panic!("L7: seed {seed} op {op}: bytes_held failed: {e:?}"));
        assert_eq!(
            got, expect,
            "L7: seed {seed} op {op}: bytes_held is not the sum of the renderer's bytes"
        );
    }
}

/// Runs every seed on a fresh subject, twice when `twice`, and compares
/// each seed's two release sequences. Returns the summed stats.
fn run_seeds<L: Subject>(seeds: u64, twice: bool, mut new: impl FnMut() -> L) -> Stats {
    let mut stats = Stats::default();
    for seed in 0..seeds {
        let a = run(seed, new());
        if twice {
            let b = run(seed, new());
            assert_eq!(
                a.releases, b.releases,
                "determinism: seed {seed}: the two runs released differently"
            );
        }
        stats.add(&a.stats);
    }
    stats
}

/// Every operation kind and case the design names occurred.
fn assert_coverage(s: &Stats) {
    let cases = [
        ("hits", s.hits),
        ("misses", s.misses),
        ("duplicates", s.duplicates),
        ("make failures", s.make_failures),
        ("commits", s.commits),
        ("refusals", s.refusals),
        ("abandons", s.abandons),
        ("issued", s.issued),
        ("completions", s.completions),
        ("release_due", s.release_due),
        ("release_due holding back", s.held_back),
        ("released by release_due", s.released_by_due),
        ("take_retired", s.take_retired),
        ("take_all", s.take_all),
        ("forget_all", s.forget_all),
    ];
    for (name, n) in cases {
        assert!(n > 0, "the generator never produced {name}: {s:?}");
    }
}

// ---------------------------------------------------------------------
// The fake against its own contract (not ignored).

#[test]
fn fake_ids_are_never_reused_and_unknown_release_fails() {
    let mut r = Fake::new();
    let a = r.rasterize(&prepared_of(0)).unwrap();
    let b = r.rasterize(&prepared_of(0)).unwrap();
    assert_ne!(a, b);
    r.release(a).unwrap();
    assert_eq!(r.release(a), Err(Fake::unknown(a)));
    assert_eq!(r.release(RasterId(999)), Err(Fake::unknown(RasterId(999))));
    let ids = r.rasterize_all(&[prepared_of(1), prepared_of(1)]).unwrap();
    assert_eq!(ids.len(), 2);
    assert!(ids.iter().all(|id| *id != a && *id != b) && ids[0] != ids[1]);
    let s = r.successor();
    assert!(
        s.next > r.next,
        "a successor's ids start above its predecessor's"
    );
    assert_eq!(s.completed(), r.issued());
}

#[test]
fn fake_refusal_retains_nothing() {
    let mut r = Fake::new();
    let kept = r.rasterize(&prepared_of(2)).unwrap();
    r.refuse = Some(prepared_of(4));
    let fills = [prepared_of(3), prepared_of(4), prepared_of(5)];
    assert_eq!(r.rasterize_all(&fills), Err(refusal(&prepared_of(4))));
    assert_eq!(r.held_ids(), BTreeSet::from([kept]));
    assert_eq!(r.rasterize(&prepared_of(4)), Err(refusal(&prepared_of(4))));
    // A batch without the refused fill is accepted.
    assert_eq!(r.rasterize_all(&fills[..1]).unwrap().len(), 1);
    // An invalid fill is refused as the trait documents.
    let mut bad = prepared_of(3);
    bad.segments[0].x0 = (1 << 20) * 2;
    assert!(r.rasterize_all(&[bad]).is_err());
    assert_eq!(r.held.len(), 2);
}

#[test]
fn fake_completed_advances_over_a_prefix() {
    let mut r = Fake::new();
    let size = SurfaceSize::new(4, 4);
    let frame = Frame::new(size, Color::WHITE);
    let mut t = Target::new(size);
    let id = r.rasterize(&prepared_of(1)).unwrap();
    assert_eq!(r.ready_at(id), Ok(None));
    for _ in 0..4 {
        r.render(&frame, TileSize::T4, &mut t).unwrap();
    }
    assert_eq!(r.issued(), TimelineValue::new(4));
    assert_eq!(r.ready_at(id), Ok(Some(TimelineValue::new(1))));
    assert!(!r.bytes(id).unwrap().exact);
    r.complete(3);
    r.complete(2);
    assert_eq!(r.completed(), TimelineValue::ZERO);
    assert_eq!(r.in_flight(), vec![1, 4]);
    r.complete(1);
    assert_eq!(r.completed(), TimelineValue::new(3));
    let b = r.bytes(id).unwrap();
    assert!(b.exact);
    assert_eq!(
        b.bytes,
        RasterBytes::size(prepared_of(1).segments.len() as u64, 2) // id 0: 2 + 0 % 4 row starts
    );
    r.wait_until(TimelineValue::new(4));
    assert_eq!(r.completed(), TimelineValue::new(4));
    assert_eq!(r.waits.get(), 1);
    assert!(catch_unwind(AssertUnwindSafe(|| r.wait_until(TimelineValue::new(5)))).is_err());
}

#[test]
fn fake_render_checks_the_rasters_are_held() {
    let mut r = Fake::new();
    let size = SurfaceSize::new(4, 4);
    let mut frame = Frame::new(size, Color::WHITE);
    let id = r.rasterize(&prepared_of(1)).unwrap();
    frame.instances.push(Instance {
        raster: id,
        dx: 0,
        dy: 0,
        color: Color::WHITE,
        opacity: 255,
        clip: Rect::of_surface(size),
        group: 0,
    });
    let mut t = Target::new(size);
    r.render(&frame, TileSize::T4, &mut t).unwrap();
    r.release(id).unwrap();
    assert!(r.render(&frame, TileSize::T4, &mut t).is_err());
    assert_eq!(r.issued(), TimelineValue::new(1));
}

#[test]
fn fills_of_distinct_keys_differ() {
    let fills: Vec<PreparedFill> = (0..KEYS).map(prepared_of).collect();
    for (i, a) in fills.iter().enumerate() {
        assert!(!a.segments.is_empty());
        for b in &fills[i + 1..] {
            assert_ne!(a, b);
        }
    }
}

// ---------------------------------------------------------------------
// The harness on the model (not ignored).

#[test]
fn model_layer_passes_the_harness() {
    let stats = run_seeds(SEEDS, true, || ModelLayer::new(Mutation::None));
    assert_coverage(&stats);
}

/// Runs seeds on a mutated model until one fails; returns its message.
fn first_failure(mutation: Mutation) -> String {
    for seed in 0..SEEDS {
        let r = catch_unwind(AssertUnwindSafe(|| run(seed, ModelLayer::new(mutation))));
        if let Err(p) = r {
            let m = p
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()))
                .unwrap_or_default();
            eprintln!("{mutation:?} caught: {m}");
            return m;
        }
    }
    panic!("{mutation:?} survived {SEEDS} seeds");
}

/// The invariant a failure names: the first `L<n>:` in its message.
fn caught_by(m: &str) -> &str {
    let b = m.as_bytes();
    (0..b.len().saturating_sub(2))
        .find(|&i| b[i] == b'L' && b[i + 1].is_ascii_digit() && b[i + 2] == b':')
        .map_or("none", |i| &m[i..i + 2])
}

/// Mutation 1: retiring a requested key. Caught by L6 (the layer holds
/// fewer keys than the frame requested).
#[test]
fn mutation_retiring_a_requested_key_is_caught() {
    let m = first_failure(Mutation::RetireRequested);
    assert_eq!(caught_by(&m), "L6", "{m}");
}

/// Mutation 2: `release_due` ignoring the tag. Caught by L5.
#[test]
fn mutation_release_due_ignoring_the_tag_is_caught() {
    let m = first_failure(Mutation::ReleaseIgnoresTag);
    assert_eq!(caught_by(&m), "L5", "{m}");
}

/// Mutation 3: commit keeping misses after a refusal. Caught by L2's
/// closure count (the next request of a kept miss is answered without
/// the closure the shadow expects) or, if the next commit comes first,
/// by L3 or L1 (it rasterizes misses no request made).
#[test]
fn mutation_commit_keeping_misses_after_a_refusal_is_caught() {
    let m = first_failure(Mutation::KeepMissesOnRefusal);
    assert!(["L1", "L2", "L3"].contains(&caught_by(&m)), "{m}");
}

/// Mutation 4: the closure called on a hit. Caught by L2.
#[test]
fn mutation_closure_called_on_a_hit_is_caught() {
    let m = first_failure(Mutation::MakeOnHit);
    assert_eq!(caught_by(&m), "L2", "{m}");
}

// ---------------------------------------------------------------------
// The layer (ignored until step rl1).

#[test]
#[ignore = "rl1"]
fn layer_passes_the_harness() {
    let stats = run_seeds(SEEDS, true, Layer::<Key, Val>::new);
    assert_coverage(&stats);
}

/// The layer is generic over its hasher: with the standard library's
/// randomly seeded one the release order may differ between runs, so
/// only one run per seed.
#[test]
#[ignore = "rl1"]
fn layer_passes_the_harness_with_another_hasher() {
    run_seeds(SEEDS / 10, false, Layer::<Key, Val, RandomState>::new);
}

/// A hasher builder made by `Default`, as the layer makes its own
/// (`WordBuild` may gain state in step rl1).
fn fresh<S: BuildHasher + Default>() -> S {
    S::default()
}

/// `WordBuild` hashes equal keys equally and deterministically.
#[test]
#[ignore = "rl1"]
fn word_build_is_deterministic() {
    let a = fresh::<WordBuild>().hash_one((7u8, [1u64, 2, 3]));
    let b = fresh::<WordBuild>().hash_one((7u8, [1u64, 2, 3]));
    assert_eq!(a, b);
    assert_ne!(a, fresh::<WordBuild>().hash_one((8u8, [1u64, 2, 3])));
}

/// The calls accept trait objects, as the demo's tests pass
/// `&mut dyn Renderer`.
#[test]
#[ignore = "rl1"]
fn layer_accepts_trait_objects() {
    let mut fake = Fake::new();
    let mut layer = Layer::<Key, Val>::new();
    layer
        .request(1, |p| {
            Ok::<_, MakeError>((p.prepare(&fill_of(1)).unwrap(), 5))
        })
        .unwrap();
    let r: &mut dyn Intermediates = &mut fake;
    let c = layer.commit(&mut *r).unwrap();
    assert_eq!((c.rasters.len(), c.prepared), (1, 1));
    assert!(!layer.bytes_held(&*r).unwrap().exact);
    assert_eq!(layer.release_due(&mut *r), Ok(0));
    // READING: a commit with no request retires every held key.
    let r: &mut dyn Renderer = &mut fake;
    layer.commit(r).unwrap();
    assert_eq!(layer.len(), 0);
}

/// By hand, from the design's text: two frames, a retirement tagged
/// with the issued value, released only once it completes.
#[test]
#[ignore = "rl1"]
fn layer_by_hand() {
    let mut r = Fake::new();
    let mut layer = Layer::<Key, Val>::new();
    let ok = |k: Key, v: Val| {
        move |p: &mut Preparer| Ok::<_, MakeError>((p.prepare(&fill_of(k)).unwrap(), v))
    };
    let wa = layer.request(0, ok(0, 10)).unwrap();
    let wb = layer.request(1, ok(1, 11)).unwrap();
    assert_eq!(layer.request(0, ok(0, 99)).unwrap(), wa);
    assert_ne!(wa, wb);
    let c = layer.commit(&mut r).unwrap();
    assert_eq!((c.prepared, c.rasters.len()), (2, 2));
    assert_eq!((c.rasters[0].1, c.rasters[1].1), (10, 11));
    let (a, b) = (c.rasters[0].0, c.rasters[1].0);
    let size = SurfaceSize::new(4, 4);
    r.render(
        &Frame::new(size, Color::WHITE),
        TileSize::T4,
        &mut Target::new(size),
    )
    .unwrap();
    layer.issued(r.issued());
    // Frame 2 requests key 0 only: a hit; key 1 is retired, tagged 1.
    layer
        .request(0, |_| -> Result<(PreparedFill, Val), MakeError> {
            panic!("a hit called the closure")
        })
        .unwrap();
    let c = layer.commit(&mut r).unwrap();
    assert_eq!((c.prepared, c.rasters[0]), (0, (a, 10)));
    assert_eq!(layer.len(), 1);
    assert_eq!(layer.release_due(&mut r), Ok(0));
    assert!(r.held.contains_key(&b));
    r.complete(1);
    assert_eq!(layer.release_due(&mut r), Ok(1));
    assert_eq!(r.releases, vec![b]);
    // A failing closure drops the frame; a refused commit leaves the
    // layer as it was.
    layer.request(0, ok(0, 0)).unwrap();
    assert_eq!(layer.request(2, |_| Err(MakeError(2))), Err(MakeError(2)));
    layer.request(3, ok(3, 12)).unwrap();
    r.refuse = Some(prepared_of(3));
    assert_eq!(layer.commit(&mut r).err(), Some(refusal(&prepared_of(3))));
    r.refuse = None;
    assert_eq!((layer.len(), r.held.len()), (1, 1));
    assert_eq!(layer.take_all(), vec![a]);
    assert_eq!(layer.len(), 0);
}
