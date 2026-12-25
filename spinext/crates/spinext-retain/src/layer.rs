// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The layer: its map, the frame being built, the retirees.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, Hash};
use std::mem;
use std::ops::Index;

use spinext_core::flat::{CheckedFlat, CheckedPlaced, FlatFigures};
use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Error, FillRule, FlatPath, Intermediates, Path, Placed, PreparedFill, Preparer, RasterBytes,
    RasterId, Renderer, TimelineValue, validate_prepared_fill,
};

use crate::WordBuild;
use crate::flat_map::FlatMap;

/// A request's result: the index of its key in the frame's list of
/// distinct keys, resolved to a [`RasterId`] at [`Layer::commit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Want(u32);

/// design/017: a flat path a frame uses: one the layer holds, or the
/// frame's i-th pending upload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlatRef {
    /// A path the layer holds.
    Held(FlatId),
    /// The frame's i-th upload.
    Pending(u32),
}

/// design/017: what a miss closure of [`Layer::request_with`] makes.
pub enum Make {
    /// A fill prepared by R19 (or by `transform_flat` on the CPU).
    Prepared(PreparedFill),
    /// A flat path under a placement.
    Placed(FlatRef, Placed),
    /// design/018 section 3: a flat path under a placement
    /// [`CheckedPlaced::new`] validated.
    PlacedChecked(FlatRef, CheckedPlaced),
}

/// design/027: the shared flats a layer holds, keyed by the path alone.
/// The figures keep the level of the path's first flattening.
type SharedMap = FlatMap<u64>;

/// design/032 section 5: the default cap in bytes on the shared flats.
const SHARED_CAP: u64 = 16_000_000;

/// design/032 section 3: the fewest bits of a [`SharedBits`] that has any
/// (128 KB, room for 65,536 paths), so that a view that shares more paths
/// than the last seldom makes the table anew.
const SHARED_BITS_MIN: usize = 1 << 20;

/// design/032 section 3: one bit per path, by a hash, set for every path
/// of a [`SharedMap`], so that a request of a path whose bit is clear does
/// not search that map. It only orders the searches: a bit set for a path
/// not shared costs one that fails.
#[derive(Default)]
struct SharedBits {
    /// A power of two of words; none while nothing is shared.
    words: Vec<u64>,
    /// 64 less the log2 of the number of bits.
    shift: u32,
    /// The paths walked over in the shared map to make the table.
    #[cfg(test)]
    walked: usize,
}

impl SharedBits {
    /// The table of `shared`'s paths, at least 16 bits a path.
    fn of(shared: &SharedMap) -> Self {
        Self::with_room(shared, shared.len())
    }

    /// The table of `shared`'s paths, sized for `paths` of them, those
    /// still to be set counted.
    fn with_room(shared: &SharedMap, paths: usize) -> Self {
        if paths == 0 {
            return Self::default();
        }
        let bits = (16 * paths).next_power_of_two().max(SHARED_BITS_MIN);
        let mut table = Self {
            words: vec![0; bits / 64],
            shift: 64 - bits.trailing_zeros(),
            #[cfg(test)]
            walked: shared.len(),
        };
        for &path in shared.keys() {
            table.set(path);
        }
        table
    }

    /// Whether the table has 16 bits for each of `paths` paths.
    fn fits(&self, paths: usize) -> bool {
        paths <= 4 * self.words.len()
    }

    /// The word and the mask of `path`'s bit: the high bits of the product,
    /// since its low bits keep the pattern of ids that share a factor. The
    /// multiplier is 2^64 over the golden ratio, made odd.
    fn bit(&self, path: u64) -> (usize, u64) {
        let i = path.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> self.shift;
        ((i / 64) as usize, 1 << (i % 64))
    }

    /// Sets `path`'s bit, in a table that has any.
    fn set(&mut self, path: u64) {
        if !self.words.is_empty() {
            let (word, mask) = self.bit(path);
            self.words[word] |= mask;
        }
    }

    /// False only for a path that is certainly not shared.
    fn may_hold(&self, path: u64) -> bool {
        if self.words.is_empty() {
            return false;
        }
        let (word, mask) = self.bit(path);
        self.words[word] & mask != 0
    }
}

/// design/017: the layer's flat map and the frame's pending uploads,
/// lent to a miss closure of [`Layer::request_with`].
pub struct Flats<'a> {
    /// The flats the layer holds at the frame's level: the kept level's
    /// map when the frame returns to it, else the current level's.
    held: &'a mut FlatMap,
    /// The frame's pending uploads in request order, each the validated
    /// path with its figures; and the caller's path of each.
    uploads: &'a mut Vec<CheckedFlat>,
    upload_paths: &'a mut Vec<u64>,
    /// The frame's map from path to its pending upload's index.
    upload_index: &'a mut HashMap<u64, u32, WordBuild>,
    /// The frame's level; `None` in a frame without `begin_frame`.
    level: Option<f64>,
    /// The last [`FlatRef`] `request_flat` gave and its n, so that
    /// [`Layer::request_with`] finds a placed miss's n without a search.
    given: Option<(FlatRef, u32)>,
    /// Whether the setting is on ([`Layer::set_shared_levels`]).
    sharing: bool,
    /// design/027: the shared flats the layer holds, and their bits.
    shared: &'a mut SharedMap,
    shared_bits: &'a SharedBits,
}

impl Flats<'_> {
    /// The frame's level. Panics in a frame without
    /// [`Layer::begin_frame`].
    pub fn level(&self) -> f64 {
        self.level
            .expect("a flat path requested in a frame without begin_frame")
    }

    /// design/032 section 2: the flat of `source`, whose id is `path`, at
    /// the frame's level: [`Flats::request_flat_checked`] of
    /// [`CheckedFlat::flatten`], called on a miss. With
    /// [`Layer::set_shared_levels`] on, a path without curves is held once
    /// for every level.
    ///
    /// The contract on ids: an id names one content until
    /// [`Layer::take_all_flats`] or [`Layer::forget_all`]. A changed path
    /// under an old id draws the old outline, with no error: it needs a new
    /// id, or every flat taken. Turning the setting off and on frees the
    /// shared flats only. Panics in a frame without [`Layer::begin_frame`].
    // Inline, since it is not generic: otherwise it is compiled in this
    // crate alone, a call its caller elsewhere cannot do without. See
    // `request_flat_checked`.
    #[inline]
    pub fn request_path(
        &mut self,
        path: u64,
        source: &Path,
        rule: FillRule,
    ) -> Result<(FlatRef, FlatFigures), Error> {
        self.request_flat_checked(path, |level| CheckedFlat::flatten(source, rule, level))
    }

    /// The flat path `path` at the frame's level: a hit returns
    /// [`FlatRef::Held`] and its figures; a miss calls `make(level)`,
    /// runs `validate_flat` (by [`CheckedFlat::new`], its `Error` becoming
    /// `E`) and keeps the path as the frame's next pending upload, returning
    /// [`FlatRef::Pending`]. A path requested twice in a frame is one
    /// upload, and its second request calls no closure. Panics in a frame
    /// without [`Layer::begin_frame`].
    ///
    /// The path is held for the frame's level alone, even one without
    /// curves; [`Flats::request_path`] holds those once for every level.
    pub fn request_flat<E: From<Error>>(
        &mut self,
        path: u64,
        make: impl FnOnce(f64) -> Result<FlatPath, E>,
    ) -> Result<(FlatRef, FlatFigures), E> {
        if let Some(found) = self.find(path) {
            return Ok(found);
        }
        let checked = CheckedFlat::new(make(self.level())?)?;
        Ok(self.push(path, checked))
    }

    /// design/018 section 3: [`Flats::request_flat`] whose `make` returns
    /// a [`CheckedFlat`], kept as is (no second `validate_flat`). A
    /// witness whose `figures().level` is not the frame's level, bit for
    /// bit, is refused with [`Error::InvalidFlatPath`] and nothing is
    /// held. Panics in a frame without [`Layer::begin_frame`].
    ///
    /// design/032 section 2: with [`Layer::set_shared_levels`] on, a marked
    /// witness ([`CheckedFlat::every_level`]) is accepted at any level and
    /// held once for every level, under [`Flats::request_path`]'s contract
    /// on ids. [`CheckedFlat::flatten`] marks one; [`CheckedFlat::new`]
    /// never does. The figures returned carry the frame's level always.
    // Only the hit is here, small enough to inline: every placed miss of a
    // zoom is one. With the miss in the same function the compiler keeps
    // it a call, which saves and restores, for each path, the registers
    // that only the flattening of a path not held needs.
    #[inline]
    pub fn request_flat_checked<E: From<Error>>(
        &mut self,
        path: u64,
        make: impl FnOnce(f64) -> Result<CheckedFlat, E>,
    ) -> Result<(FlatRef, FlatFigures), E> {
        match self.find(path) {
            Some(found) => Ok(found),
            None => self.make_flat(path, make),
        }
    }

    /// The miss of [`Flats::request_flat_checked`]: `make`'s witness, if it
    /// may be held, as the frame's next pending upload. Never inlined, so
    /// that the hit stays small.
    #[inline(never)]
    fn make_flat<E: From<Error>>(
        &mut self,
        path: u64,
        make: impl FnOnce(f64) -> Result<CheckedFlat, E>,
    ) -> Result<(FlatRef, FlatFigures), E> {
        let level = self.level();
        let checked = make(level)?;
        let any_level = self.sharing && checked.every_level();
        if !any_level && checked.figures().level.to_bits() != level.to_bits() {
            return Err(Error::InvalidFlatPath.into());
        }
        Ok(self.push(path, checked))
    }

    /// A hit on `path`, shared, held at the frame's level or pending, given.
    /// Panics in a frame without [`Layer::begin_frame`].
    fn find(&mut self, path: u64) -> Option<(FlatRef, FlatFigures)> {
        let level = self.level();
        if self.shared_bits.may_hold(path)
            && let Some((id, figures)) = self.shared.find(path)
        {
            return Some(self.give(FlatRef::Held(id), figures));
        }
        if let Some((id, figures)) = self.held.find((path, level.to_bits())) {
            return Some(self.give(FlatRef::Held(id), figures));
        }
        if let Some(&i) = self.upload_index.get(&path) {
            let figures = *self.uploads[i as usize].figures();
            return Some(self.give(FlatRef::Pending(i), figures));
        }
        None
    }

    /// Keeps `checked` as the frame's next pending upload of `path`,
    /// given.
    fn push(&mut self, path: u64, checked: CheckedFlat) -> (FlatRef, FlatFigures) {
        let figures = *checked.figures();
        let i = u32::try_from(self.uploads.len()).expect("fewer than 2³² uploads in a frame");
        self.uploads.push(checked);
        self.upload_paths.push(path);
        self.upload_index.insert(path, i);
        self.give(FlatRef::Pending(i), figures)
    }

    /// Records `flat` and its n as the last given, and returns them with
    /// the frame's level, which a flat for every level was not always made
    /// at.
    fn give(&mut self, flat: FlatRef, mut figures: FlatFigures) -> (FlatRef, FlatFigures) {
        figures.level = self.level();
        self.given = Some((flat, figures.segments));
        (flat, figures)
    }
}

/// design/017: what [`Layer::commit_flat`] returns beside [`Committed`],
/// which counts prepared misses only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CommittedFlats {
    /// Placed misses rasterized.
    pub placed: usize,
    /// Their Σ n.
    pub placed_segments: usize,
    /// Paths uploaded by this commit.
    pub uploaded: usize,
}

/// What [`Layer::commit`] returns for the frame it ends.
pub struct Committed<V> {
    /// Each want's raster and the caller's value, in want order.
    pub rasters: Vec<(RasterId, V)>,
    /// Misses prepared and rasterized; their segments.
    pub prepared: usize,
    /// The segments of the fills prepared for the misses.
    pub segments: usize,
}

/// A want's raster and value: `committed[want]`. The want is one this
/// commit's frame returned; another frame's want gives another raster
/// or panics.
impl<V> Index<Want> for Committed<V> {
    type Output = (RasterId, V);

    fn index(&self, want: Want) -> &(RasterId, V) {
        &self.rasters[want.0 as usize]
    }
}

/// A placed miss's placement: as the closure gave it, or with its
/// witness.
#[derive(Clone, Copy, Debug)]
enum Placement {
    /// From [`Make::Placed`].
    Plain(Placed),
    /// From [`Make::PlacedChecked`].
    Checked(CheckedPlaced),
}

impl Placement {
    /// The placement, unwrapped.
    fn placed(&self) -> Placed {
        match self {
            Placement::Plain(p) => *p,
            Placement::Checked(c) => c.placed(),
        }
    }
}

/// Where a want's raster comes from at commit.
#[derive(Clone, Copy, Debug)]
enum Source<V> {
    /// A hit: the raster held for the key and its value.
    Held(RasterId, V),
    /// A prepared miss: its index in the frame's misses.
    Miss(usize),
    /// A placed miss: its index in the frame's placed misses.
    Placed(usize),
}

/// The retention layer: a map from the caller's key `K` to a held raster
/// and the caller's per-raster value `V`, hashed by `S`; the frame being
/// built (its distinct keys and its misses); the retirees with their
/// tags; and the [`Preparer`] lent to miss closures.
///
/// The frame's buffers and the `Preparer` keep their capacity from frame
/// to frame, so a request that hits allocates nothing once earlier frames
/// have grown them. The map of held rasters is built anew at each commit,
/// with capacity for the frame's wants and inserted in want order, and
/// the retirees are the previous map's keys the frame did not request,
/// in that map's iteration order.
///
/// design/017: the layer also holds flat paths, keyed by (path, level),
/// all at its current level; a frame's level is pending from
/// [`Layer::begin_frame`] until a commit succeeds, which then retires
/// the old level's flats, tagged as rasters are.
///
/// design/018 section 2 (a): at levels kept 2 ([`Layer::set_levels_kept`])
/// the layer also holds the kept level, the one the last level change
/// left, in a map of its own. A commit to the kept level swaps the two
/// and retires nothing; a commit to a third level retires the kept
/// level's flats and keeps the one it leaves.
///
/// design/027 section 2: with the setting on ([`Layer::set_shared_levels`],
/// the default) the layer also holds shared flats, those uploaded with a
/// marked witness ([`CheckedFlat::every_level`]), in a map keyed by the
/// path alone. No level owns them: a level change retires
/// one only when they are over the setting's cap and the commit's placed
/// misses do not name it.
pub struct Layer<K, V = (), S = WordBuild> {
    /// The rasters held: those of the last frame committed.
    held: HashMap<K, (RasterId, V), S>,
    /// The frame's distinct keys, to their wants.
    index: HashMap<K, u32, S>,
    /// The frame's wants in request order: each key and its source.
    wants: Vec<(K, Source<V>)>,
    /// The frame's misses in request order: the prepared fills, and the
    /// caller's value of each.
    misses: Vec<PreparedFill>,
    miss_values: Vec<V>,
    /// The frame's placed misses in request order, the caller's value of
    /// each, and their Σ n.
    placed: Vec<(FlatRef, Placement)>,
    placed_values: Vec<V>,
    placed_segments: usize,
    /// How many of the frame's placed misses are [`Placement::Checked`].
    placed_checked: usize,
    /// The frame's pending uploads, the path of each and the map from path
    /// to upload. The paths are apart so that an upload is 256 bytes, two
    /// cache lines of an Apple CPU: the commit goes over them several times.
    uploads: Vec<CheckedFlat>,
    upload_paths: Vec<u64>,
    upload_index: HashMap<u64, u32, WordBuild>,
    /// The frame's level, from `begin_frame`; `None` without one.
    pending_level: Option<f64>,
    /// Rasters retired and not yet released or taken, each with its tag,
    /// in retirement order.
    retirees: Vec<(RasterId, TimelineValue)>,
    /// The flats held at `level`.
    flats: FlatMap,
    /// The flats held at `kept_level`; empty when there is none.
    kept_flats: FlatMap,
    /// Each held flat's n by handle, over both levels.
    flat_segments: BTreeMap<FlatId, u32>,
    /// Σ `flat_bytes` over `flats`, each term the renderer's value when
    /// the flat became held (a held flat's `flat_bytes` does not change),
    /// or the first error one of those calls returned.
    flat_bytes: Result<u64, Error>,
    /// The same over `kept_flats`.
    kept_bytes: Result<u64, Error>,
    /// The kept level: the level the last level change left, at levels
    /// kept 2; always `None` at levels kept 1.
    kept_level: Option<f64>,
    /// Levels kept, 1 or 2.
    levels_kept: u8,
    /// Flats retired and not yet released or taken, each with its tag,
    /// in retirement order.
    flat_retirees: Vec<(FlatId, TimelineValue)>,
    /// The current level; `None` until a commit makes one current.
    level: Option<f64>,
    /// The last value given to [`Layer::issued`]; the default before any.
    issued: TimelineValue,
    /// design/027: the cap in bytes on the shared flats; `None` when the
    /// setting is off.
    shared_cap: Option<u64>,
    /// The shared flats held, owned by no level.
    shared_flats: SharedMap,
    /// The bits of `shared_flats`' paths; between frames each is set.
    shared_bits: SharedBits,
    /// Each shared flat's n and its `flat_bytes`, the renderer's value
    /// when it became held, by handle.
    shared_segments: BTreeMap<FlatId, (u32, u64)>,
    /// Σ `flat_bytes` over `shared_flats`, as `flat_bytes` over `flats`;
    /// an error stays until the shared flats are all dropped at once.
    shared_bytes: Result<u64, Error>,
    /// Lent to every miss closure.
    preparer: Preparer,
}

#[allow(clippy::new_without_default, clippy::len_without_is_empty)]
impl<K: Copy + Eq + Hash, V: Copy, S: BuildHasher + Default> Layer<K, V, S> {
    /// An empty layer. It allocates nothing.
    pub fn new() -> Self {
        Self {
            held: HashMap::with_hasher(S::default()),
            index: HashMap::with_hasher(S::default()),
            wants: Vec::new(),
            misses: Vec::new(),
            miss_values: Vec::new(),
            placed: Vec::new(),
            placed_values: Vec::new(),
            placed_segments: 0,
            placed_checked: 0,
            uploads: Vec::new(),
            upload_paths: Vec::new(),
            upload_index: HashMap::with_hasher(WordBuild),
            pending_level: None,
            retirees: Vec::new(),
            flats: FlatMap::default(),
            kept_flats: FlatMap::default(),
            flat_segments: BTreeMap::new(),
            flat_bytes: Ok(0),
            kept_bytes: Ok(0),
            kept_level: None,
            levels_kept: 1,
            flat_retirees: Vec::new(),
            level: None,
            issued: TimelineValue::default(),
            preparer: Preparer::new(),
            shared_cap: Some(SHARED_CAP),
            shared_flats: SharedMap::default(),
            shared_bits: SharedBits::default(),
            shared_segments: BTreeMap::new(),
            shared_bytes: Ok(0),
        }
    }

    /// A hit returns its want without calling `make`; a miss calls it
    /// once, with the layer's [`Preparer`]. A key requested twice in a
    /// frame is one want, and its second request calls no closure
    /// whether the first hit or missed. On `Err` every request of the
    /// frame is dropped and the error returned; the renderer is not
    /// touched, since misses are rasterized only at commit.
    pub fn request<E>(
        &mut self,
        key: K,
        make: impl FnOnce(&mut Preparer) -> Result<(PreparedFill, V), E>,
    ) -> Result<Want, E> {
        let want = u32::try_from(self.wants.len()).expect("fewer than 2³² wants in a frame");
        match self.index.entry(key) {
            Entry::Occupied(e) => return Ok(Want(*e.get())),
            Entry::Vacant(e) => {
                let source = match self.held.get(&key) {
                    Some(&(id, v)) => Source::Held(id, v),
                    None => match make(&mut self.preparer) {
                        Ok((fill, v)) => {
                            self.misses.push(fill);
                            self.miss_values.push(v);
                            Source::Miss(self.misses.len() - 1)
                        }
                        Err(err) => {
                            self.abandon();
                            return Err(err);
                        }
                    },
                };
                e.insert(want);
                self.wants.push((key, source));
            }
        }
        Ok(Want(want))
    }

    /// One `rasterize_all` of the misses in request order (made also
    /// when there is none), then every held key not requested is
    /// retired, tagged with the last value given to `issued`, in the
    /// held map's iteration order. A commit with no request since the
    /// last one retires every held key. On `Err` (the renderer refused
    /// the batch, retaining none of it) nothing is rasterized, retired
    /// or kept: the layer is as before the frame's first request, and
    /// the frame's requests are dropped.
    ///
    /// design/017: on success the frame's pending level becomes current
    /// and the old level's flats are retired. Panics on a frame holding a
    /// placed miss or a pending upload: those take
    /// [`Layer::commit_flat`].
    pub fn commit<R: Renderer + ?Sized>(&mut self, r: &mut R) -> Result<Committed<V>, Error> {
        assert!(
            self.placed.is_empty() && self.uploads.is_empty(),
            "commit of a frame holding a placed miss or a pending upload; use commit_flat"
        );
        let ids = match r.rasterize_all(&self.misses) {
            Ok(ids) => ids,
            Err(e) => {
                self.abandon();
                return Err(e);
            }
        };
        assert_eq!(
            ids.len(),
            self.misses.len(),
            "rasterize_all returned one id per fill"
        );
        let prepared = self.misses.len();
        let segments = self.misses.iter().map(|f| f.segments.len()).sum();
        let rasters = self.finish(&ids, &[], &[]);
        Ok(Committed {
            rasters,
            prepared,
            segments,
        })
    }

    /// The end of a successful commit: the held map rebuilt from the
    /// wants (`ids` the prepared misses' rasters, `placed_ids` the placed
    /// misses'), the unrequested keys retired; the pending level made
    /// current, the old level's flats retired at levels kept 1, swapped
    /// with the kept level's or kept (retiring the kept level's) at 2;
    /// the frame's uploads
    /// (`uploaded`, their handles) held; the frame's state dropped.
    /// Returns each want's raster and value.
    fn finish(
        &mut self,
        ids: &[RasterId],
        placed_ids: &[RasterId],
        uploaded: &[FlatId],
    ) -> Vec<(RasterId, V)> {
        let mut kept: HashMap<K, (RasterId, V), S> =
            HashMap::with_capacity_and_hasher(self.wants.len(), S::default());
        let mut rasters = Vec::with_capacity(self.wants.len());
        for &(key, source) in &self.wants {
            let held = match source {
                Source::Held(id, v) => (id, v),
                Source::Miss(i) => (ids[i], self.miss_values[i]),
                Source::Placed(i) => (placed_ids[i], self.placed_values[i]),
            };
            kept.insert(key, held);
            rasters.push(held);
        }
        let old = mem::replace(&mut self.held, kept);
        let (held, tag) = (&self.held, self.issued);
        self.retirees.extend(
            old.into_iter()
                .filter(|(k, _)| !held.contains_key(k))
                .map(|(_, (id, _))| (id, tag)),
        );
        if let Some(level) = self.pending_level
            && self.level != Some(level)
        {
            if self.kept_level == Some(level) {
                // Back to the kept level: the two swap.
                mem::swap(&mut self.flats, &mut self.kept_flats);
                mem::swap(&mut self.flat_bytes, &mut self.kept_bytes);
                self.kept_level = self.level;
            } else if self.levels_kept == 2 {
                // A third level: the kept level is retired and the level
                // left becomes kept.
                self.retire_kept();
                self.kept_flats = mem::take(&mut self.flats);
                self.kept_bytes = mem::replace(&mut self.flat_bytes, Ok(0));
                self.kept_level = self.level;
            } else {
                self.flat_retirees
                    .extend(mem::take(&mut self.flats).into_ids().map(|id| (id, tag)));
                self.flat_segments.clear();
                self.flat_bytes = Ok(0);
            }
            // After the frame's own shared uploads are held.
            if self.shared_over_cap() {
                self.thin_shared(uploaded);
            }
            self.level = Some(level);
        }
        if !self.shared_bits.fits(self.shared_flats.len()) {
            self.shared_bits = SharedBits::of(&self.shared_flats);
        }
        if let Some(level) = self.pending_level {
            let sharing = self.shared_cap.is_some();
            self.flats.reserve(uploaded.len());
            for ((path, checked), &id) in self.upload_paths.iter().zip(&self.uploads).zip(uploaded)
            {
                let (path, figures) = (*path, *checked.figures());
                if sharing && checked.every_level() {
                    // Held by `hold_shared`.
                    continue;
                }
                self.flats.insert((path, level.to_bits()), (id, figures));
                self.flat_segments.insert(id, figures.segments);
            }
        }
        self.abandon();
        rasters
    }

    /// Retires the kept level's flats (in its map's order), tagged with
    /// the last issued value, and leaves no kept level.
    fn retire_kept(&mut self) {
        let tag = self.issued;
        for id in mem::take(&mut self.kept_flats).into_ids() {
            self.flat_segments.remove(&id);
            self.flat_retirees.push((id, tag));
        }
        self.kept_bytes = Ok(0);
        self.kept_level = None;
    }

    /// design/027: holds the frame's marked uploads as shared (`uploaded`,
    /// the handles of all its uploads; `marked`, how many are), each with
    /// its n and the renderer's `flat_bytes`. Called once every call of the
    /// commit has succeeded.
    fn hold_shared<R: FlatRenderer + ?Sized>(&mut self, r: &R, uploaded: &[FlatId], marked: usize) {
        // An outgrown table is made anew before the inserts, which reach
        // the same nodes, and not after them over the grown map.
        let paths = self.shared_flats.len() + marked;
        if !self.shared_bits.fits(paths) {
            self.shared_bits = SharedBits::with_room(&self.shared_flats, paths);
        }
        self.shared_flats.reserve(marked);
        for ((path, checked), &id) in self.upload_paths.iter().zip(&self.uploads).zip(uploaded) {
            if !checked.every_level() {
                continue;
            }
            let figures = *checked.figures();
            let bytes = r.flat_bytes(id);
            self.shared_flats.insert(*path, (id, figures));
            self.shared_bits.set(*path);
            self.shared_segments
                .insert(id, (figures.segments, bytes.unwrap_or(0)));
            self.shared_bytes = self.shared_bytes.and_then(|sum| bytes.map(|b| sum + b));
        }
    }

    /// design/027: whether the setting is on and the shared flats held
    /// exceed its cap; a sum that is an error counts as over it.
    fn shared_over_cap(&self) -> bool {
        match (self.shared_cap, self.shared_bytes) {
            (Some(cap), Ok(bytes)) => bytes > cap,
            (Some(_), Err(_)) => true,
            (None, _) => false,
        }
    }

    /// design/027: retires the shared flats that none of the frame's
    /// placed misses names (in the shared map's order), tagged with the
    /// last issued value. `uploaded` are the handles of the frame's
    /// uploads. It empties the bit table, which `finish` then makes anew.
    fn thin_shared(&mut self, uploaded: &[FlatId]) {
        let mut named: Vec<FlatId> = self
            .placed
            .iter()
            .map(|&(flat, _)| match flat {
                FlatRef::Held(id) => id,
                FlatRef::Pending(i) => uploaded[i as usize],
            })
            .collect();
        named.sort_unstable();
        let tag = self.issued;
        let mut gone = 0;
        self.shared_flats.retain(|id| {
            let keep = named.binary_search(&id).is_ok();
            if !keep {
                let (_, bytes) = self
                    .shared_segments
                    .remove(&id)
                    .expect("each shared flat has its n and bytes");
                gone += bytes;
                self.flat_retirees.push((id, tag));
            }
            keep
        });
        self.shared_bits = SharedBits::default();
        self.shared_bytes = self.shared_bytes.map(|sum| sum - gone);
    }

    /// design/018 section 2 (a): sets levels kept, 1 or 2 (the default
    /// 1), between frames. Going to 1 while a kept level is held retires
    /// its flats, tagged with the last issued value, for
    /// [`Layer::release_due_flat`]; going to 2 changes nothing held. A
    /// setting, not held state: [`Layer::forget_all`] and
    /// [`Layer::take_all_flats`] leave it. Panics on any other value, and
    /// inside a frame (after [`Layer::begin_frame`], before its commit or
    /// [`Layer::abandon`]).
    pub fn set_levels_kept(&mut self, n: u8) {
        assert!(n == 1 || n == 2, "set_levels_kept: {n} levels kept; 1 or 2");
        assert!(
            self.pending_level.is_none(),
            "set_levels_kept inside a frame"
        );
        if n == 1 {
            self.retire_kept();
        }
        self.levels_kept = n;
    }

    /// design/018 section 2 (a): levels kept, 1 or 2.
    pub fn levels_kept(&self) -> u8 {
        self.levels_kept
    }

    /// design/027 section 2: sets, between frames, whether paths without
    /// curves are held once for every level ([`Flats::request_path`]):
    /// `Some(cap)` is on, with a cap in bytes on the shared flats, and the
    /// default, with 16 MB; `None` is off, for a caller whose path ids do
    /// not name one content until [`Layer::take_all_flats`].
    ///
    /// Going off retires every shared flat, tagged with the last issued
    /// value, for [`Layer::release_due_flat`]. Going on, or changing the
    /// cap, changes nothing held. The cap acts at a successful commit
    /// that changes the level, a return to the kept level included: if
    /// the bytes of the shared flats, that commit's uploads counted,
    /// exceed it, the shared flats that none of the commit's placed
    /// misses names are retired. A setting, not held state:
    /// [`Layer::forget_all`] and [`Layer::take_all_flats`] leave it.
    /// Panics inside a frame (after [`Layer::begin_frame`], before its
    /// commit or [`Layer::abandon`]).
    pub fn set_shared_levels(&mut self, cap: Option<u64>) {
        assert!(
            self.pending_level.is_none(),
            "set_shared_levels inside a frame"
        );
        if cap.is_none() {
            let tag = self.issued;
            self.flat_retirees.extend(
                mem::take(&mut self.shared_flats)
                    .into_ids()
                    .map(|id| (id, tag)),
            );
            self.shared_bits = SharedBits::default();
            self.shared_segments.clear();
            self.shared_bytes = Ok(0);
        }
        self.shared_cap = cap;
    }

    /// design/027: the cap in bytes when the setting is on, else `None`.
    pub fn shared_levels(&self) -> Option<u64> {
        self.shared_cap
    }

    /// design/027: the shared flats held (not counting retirees), which
    /// [`Layer::flats_held`] includes.
    pub fn flats_shared(&self) -> usize {
        self.shared_flats.len()
    }

    /// design/017: the current level; `None` until a commit makes one
    /// current.
    pub fn level(&self) -> Option<f64> {
        self.level
    }

    /// design/017 "Levels in the layer": the frame's level from the
    /// largest ‖M‖_F its requests will use, held as pending until the
    /// frame's commit succeeds. A level l fits when `max_norm` is in
    /// (l/4, l]; the fresh level f is the smallest power of two at least
    /// `max_norm`. With current level ℓ: ℓ if it fits; else (design/018
    /// section 2 (a)) the kept level ℓ' if it fits and is f, 2ℓ or ℓ/2;
    /// else f. With no current level, f. Call it before the frame's first
    /// request. Panics on a `max_norm` not finite and positive, or above
    /// the largest finite power of two.
    pub fn begin_frame(&mut self, max_norm: f64) -> f64 {
        assert!(
            max_norm.is_finite() && max_norm > 0.0,
            "begin_frame: the largest norm {max_norm} is not finite and positive"
        );
        let fits = |l: f64| max_norm <= l && max_norm > l / 4.0;
        let level = match (self.level, self.kept_level) {
            (Some(l), _) if fits(l) => l,
            (Some(l), Some(k)) if fits(k) => {
                let f = pow2_at_least(max_norm);
                if k == f || k == 2.0 * l || k == l / 2.0 {
                    k
                } else {
                    f
                }
            }
            _ => pow2_at_least(max_norm),
        };
        self.pending_level = Some(level);
        level
    }

    /// design/017: [`Layer::request`] whose miss closure may also use
    /// flat paths (through [`Flats`], at the frame's level) and return a
    /// placed fill. A hit, a key requested twice and an `Err` behave as
    /// for [`Layer::request`]. Panics if the closure returns a
    /// [`FlatRef`] this frame's [`Flats`] did not give.
    pub fn request_with<E>(
        &mut self,
        key: K,
        make: impl FnOnce(&mut Preparer, &mut Flats<'_>) -> Result<(Make, V), E>,
    ) -> Result<Want, E> {
        let want = u32::try_from(self.wants.len()).expect("fewer than 2³² wants in a frame");
        match self.index.entry(key) {
            Entry::Occupied(e) => return Ok(Want(*e.get())),
            Entry::Vacant(e) => {
                let source = match self.held.get(&key) {
                    Some(&(id, v)) => Source::Held(id, v),
                    None => {
                        let held = match self.kept_level {
                            Some(k) if self.pending_level == Some(k) => &mut self.kept_flats,
                            _ => &mut self.flats,
                        };
                        let mut flats = Flats {
                            held,
                            uploads: &mut self.uploads,
                            upload_paths: &mut self.upload_paths,
                            upload_index: &mut self.upload_index,
                            level: self.pending_level,
                            given: None,
                            sharing: self.shared_cap.is_some(),
                            shared: &mut self.shared_flats,
                            shared_bits: &self.shared_bits,
                        };
                        let made = make(&mut self.preparer, &mut flats);
                        let given = flats.given;
                        'source: {
                            let (flat, placement, v) = match made {
                                Ok((Make::Prepared(fill), v)) => {
                                    self.misses.push(fill);
                                    self.miss_values.push(v);
                                    break 'source Source::Miss(self.misses.len() - 1);
                                }
                                Ok((Make::Placed(flat, p), v)) => (flat, Placement::Plain(p), v),
                                Ok((Make::PlacedChecked(flat, c), v)) => {
                                    self.placed_checked += 1;
                                    (flat, Placement::Checked(c), v)
                                }
                                Err(err) => {
                                    self.abandon();
                                    return Err(err);
                                }
                            };
                            let n = match (flat, given) {
                                // The ref `request_flat` gave last: its
                                // n is at hand.
                                (_, Some((g, n))) if g == flat => n,
                                (FlatRef::Held(id), _) => *self
                                    .flat_segments
                                    .get(&id)
                                    .or_else(|| self.shared_segments.get(&id).map(|(n, _)| n))
                                    .expect("a FlatRef::Held of a flat the layer holds"),
                                (FlatRef::Pending(i), _) => {
                                    self.uploads
                                        .get(i as usize)
                                        .expect("a FlatRef::Pending of this frame's uploads")
                                        .figures()
                                        .segments
                                }
                            };
                            self.placed.push((flat, placement));
                            self.placed_values.push(v);
                            self.placed_segments += n as usize;
                            Source::Placed(self.placed.len() - 1)
                        }
                    }
                };
                e.insert(want);
                self.wants.push((key, source));
            }
        }
        Ok(Want(want))
    }

    /// design/017: `validate_prepared_fill` on every prepared miss before
    /// any renderer call; then `upload_checked` for each pending path in
    /// order; one `rasterize_all` of the prepared misses; one batch of
    /// the placed misses in request order, each `Pending(i)` resolved to
    /// the frame's i-th upload: `rasterize_checked_all` when every placed
    /// miss is [`Make::PlacedChecked`], else `rasterize_placed_all` with
    /// the checked ones unwrapped (design/018 section 3). On success it ends the frame
    /// as [`Layer::commit`] does and holds the uploads at the frame's
    /// level. On any error it releases the rasters and flats it obtained
    /// (neither call waits) and returns the error, with every state as
    /// before the frame's first request and the frame's requests dropped.
    /// A release failing during that unwinding panics, naming both
    /// errors.
    ///
    /// design/027: with the setting on, the uploads whose witness is marked
    /// are held as shared flats, at no level; then, if the commit changes the
    /// level, the cap of [`Layer::set_shared_levels`] acts.
    pub fn commit_flat<R: FlatRenderer + ?Sized>(
        &mut self,
        r: &mut R,
    ) -> Result<(Committed<V>, CommittedFlats), Error> {
        if let Some(e) = self
            .misses
            .iter()
            .find_map(|f| validate_prepared_fill(f).err())
        {
            self.abandon();
            return Err(e);
        }
        let mut uploaded = Vec::with_capacity(self.uploads.len());
        let mut marked = 0;
        for checked in &self.uploads {
            marked += usize::from(checked.every_level());
            match r.upload_checked(checked) {
                Ok(id) => uploaded.push(id),
                Err(e) => {
                    unwind(r, &[], &uploaded, &e);
                    self.abandon();
                    return Err(e);
                }
            }
        }
        let ids = match r.rasterize_all(&self.misses) {
            Ok(ids) => ids,
            Err(e) => {
                unwind(r, &[], &uploaded, &e);
                self.abandon();
                return Err(e);
            }
        };
        assert_eq!(
            ids.len(),
            self.misses.len(),
            "rasterize_all returned one id per fill"
        );
        let id_of = |flat: FlatRef| match flat {
            FlatRef::Held(id) => id,
            FlatRef::Pending(i) => uploaded[i as usize],
        };
        // Every placed miss checked: one `rasterize_checked_all`; else
        // (none at all included) one `rasterize_placed_all`, the checked
        // ones unwrapped.
        let all_checked = !self.placed.is_empty() && self.placed_checked == self.placed.len();
        let placed_ids = if all_checked {
            let fills: Vec<(FlatId, CheckedPlaced)> = self
                .placed
                .iter()
                .map(|&(flat, placement)| match placement {
                    Placement::Checked(c) => (id_of(flat), c),
                    Placement::Plain(_) => unreachable!("every placed miss is checked"),
                })
                .collect();
            r.rasterize_checked_all(&fills)
        } else {
            let fills: Vec<(FlatId, Placed)> = self
                .placed
                .iter()
                .map(|&(flat, placement)| (id_of(flat), placement.placed()))
                .collect();
            r.rasterize_placed_all(&fills)
        };
        let placed_ids = match placed_ids {
            Ok(ids) => ids,
            Err(e) => {
                unwind(r, &ids, &uploaded, &e);
                self.abandon();
                return Err(e);
            }
        };
        assert_eq!(
            placed_ids.len(),
            self.placed.len(),
            "the placed batch returned one id per fill"
        );
        let prepared = self.misses.len();
        let segments = self.misses.iter().map(|f| f.segments.len()).sum();
        let flats = CommittedFlats {
            placed: self.placed.len(),
            placed_segments: self.placed_segments,
            uploaded: uploaded.len(),
        };
        // The shared uploads' bytes are in a sum of their own.
        let sharing = self.shared_cap.is_some();
        if sharing {
            self.hold_shared(r, &uploaded, marked);
        }
        let added = uploaded
            .iter()
            .zip(&self.uploads)
            .filter(|(_, checked)| !(sharing && checked.every_level()))
            .map(|(id, _)| id)
            .try_fold(0u64, |sum, &id| Ok(sum + r.flat_bytes(id)?));
        let rasters = self.finish(&ids, &placed_ids, &uploaded);
        // After `finish`, which zeroes or swaps the total when the level
        // changes.
        self.flat_bytes = self.flat_bytes.and_then(|held| added.map(|b| held + b));
        Ok((
            Committed {
                rasters,
                prepared,
                segments,
            },
            flats,
        ))
    }

    /// design/017: [`Layer::release_due`] for the rasters, then the same
    /// for the retired flats with `release_flat`; never waits. Returns
    /// how many of both it released. If a release fails, that retiree and
    /// those after it of its kind stay retired, unreleased, and the error
    /// is returned; a raster's failure releases no flat.
    pub fn release_due_flat<R: Intermediates + FlatRenderer + ?Sized>(
        &mut self,
        r: &mut R,
    ) -> Result<usize, Error> {
        let rasters = self.release_due(r)?;
        let completed = r.completed();
        let mut released = 0;
        let mut failed = None;
        self.flat_retirees.retain(|&(id, tag)| {
            if failed.is_some() || tag > completed {
                return true;
            }
            match r.release_flat(id) {
                Ok(()) => {
                    released += 1;
                    false
                }
                Err(e) => {
                    failed = Some(e);
                    true
                }
            }
        });
        match failed {
            Some(e) => Err(e),
            None => Ok(rasters + released),
        }
    }

    /// design/017: empties the held flats, the current level's then the
    /// kept level's (each in its map's order), then the retired ones (in
    /// retirement order), returning them for the caller to release; the
    /// level becomes `None` and there is no kept level. Levels kept stays
    /// as set.
    ///
    /// design/027: the shared flats come after the kept level's and before
    /// the retired ones, in their map's order; the setting stays.
    pub fn take_all_flats(&mut self) -> Vec<FlatId> {
        let mut out: Vec<FlatId> = mem::take(&mut self.flats).into_ids().collect();
        out.extend(mem::take(&mut self.kept_flats).into_ids());
        out.extend(mem::take(&mut self.shared_flats).into_ids());
        out.extend(self.flat_retirees.drain(..).map(|(id, _)| id));
        self.flat_segments.clear();
        self.flat_bytes = Ok(0);
        self.kept_bytes = Ok(0);
        self.shared_bits = SharedBits::default();
        self.shared_segments.clear();
        self.shared_bytes = Ok(0);
        self.kept_level = None;
        self.level = None;
        out
    }

    /// design/017: the flats held, at both levels (not counting
    /// retirees). design/027: and the shared flats.
    pub fn flats_held(&self) -> usize {
        self.flats.len() + self.kept_flats.len() + self.shared_flats.len()
    }

    /// design/017: Σ `flat_bytes` over the held flats, at both levels;
    /// retirees are not counted. The layer keeps the sum as flats become
    /// held and leave, from `r`'s values when each was uploaded, so this
    /// makes no renderer call. design/027: the shared flats are counted.
    pub fn flat_bytes_held<R: FlatRenderer + ?Sized>(&self, _r: &R) -> Result<u64, Error> {
        self.flat_bytes
            .and_then(|current| self.kept_bytes.map(|kept| current + kept))
            .and_then(|levels| self.shared_bytes.map(|shared| levels + shared))
    }

    /// The sum [`Layer::flat_bytes_held`] keeps, computed over the held
    /// flats on each call: the tests' reference.
    #[cfg(test)]
    fn flat_bytes_summed<R: FlatRenderer + ?Sized>(&self, r: &R) -> Result<u64, Error> {
        let mut sum = 0u64;
        for &(id, _) in self.flats.values() {
            sum += r.flat_bytes(id)?;
        }
        Ok(sum)
    }

    /// Drops the frame's requests (a frame abandoned before commit): its
    /// misses, placed misses, pending uploads and pending level. The
    /// frame's buffers keep their capacity.
    pub fn abandon(&mut self) {
        self.index.clear();
        self.wants.clear();
        self.misses.clear();
        self.miss_values.clear();
        self.placed.clear();
        self.placed_values.clear();
        self.placed_segments = 0;
        self.placed_checked = 0;
        self.uploads.clear();
        self.upload_paths.clear();
        self.upload_index.clear();
        self.pending_level = None;
    }

    /// The value of the render that names the frame just committed. The
    /// rasters and flats later commits retire are tagged with it.
    pub fn issued(&mut self, value: TimelineValue) {
        self.issued = value;
    }

    /// The retirees, for a caller that releases them itself, in
    /// retirement order; the layer keeps none of them.
    pub fn take_retired(&mut self) -> Vec<RasterId> {
        self.retirees.drain(..).map(|(id, _)| id).collect()
    }

    /// Releases every retiree whose tag is complete (at or below the
    /// renderer's `completed`), in retirement order; never waits. Returns
    /// how many it released. If a release fails, that retiree and those
    /// after it stay retired, unreleased, and the error is returned.
    pub fn release_due<R: Intermediates + ?Sized>(&mut self, r: &mut R) -> Result<usize, Error> {
        let completed = r.completed();
        let mut released = 0;
        let mut failed = None;
        self.retirees.retain(|&(id, tag)| {
            if failed.is_some() || tag > completed {
                return true;
            }
            match r.release(id) {
                Ok(()) => {
                    released += 1;
                    false
                }
                Err(e) => {
                    failed = Some(e);
                    true
                }
            }
        });
        match failed {
            Some(e) => Err(e),
            None => Ok(released),
        }
    }

    /// Empties the layer, returning every raster held (in the map's
    /// iteration order) then every retiree (in retirement order), for
    /// the caller to release. The frame's requests are dropped; the last
    /// issued value is kept.
    pub fn take_all(&mut self) -> Vec<RasterId> {
        let mut out: Vec<RasterId> = self.held.drain().map(|(_, (id, _))| id).collect();
        out.extend(self.retirees.drain(..).map(|(id, _)| id));
        self.abandon();
        out
    }

    /// Empties the layer without releasing (its renderer was dropped):
    /// rasters, flats at both levels, both kinds of retirees and the
    /// level. The frame's requests are dropped; the last issued value and
    /// levels kept are kept. design/027: the shared flats are forgotten and
    /// their setting is kept.
    pub fn forget_all(&mut self) {
        self.held.clear();
        self.retirees.clear();
        self.flats.clear();
        self.kept_flats.clear();
        self.flat_segments.clear();
        self.flat_bytes = Ok(0);
        self.kept_bytes = Ok(0);
        self.shared_flats.clear();
        self.shared_bits = SharedBits::default();
        self.shared_segments.clear();
        self.shared_bytes = Ok(0);
        self.kept_level = None;
        self.flat_retirees.clear();
        self.level = None;
        self.abandon();
    }

    /// The number of rasters held (not counting retirees).
    pub fn len(&self) -> usize {
        self.held.len()
    }

    /// The sum of `bytes` over the rasters held, and whether every term
    /// is exact: 0 bytes, exact, when none is held. Retirees are not
    /// counted.
    pub fn bytes_held<R: Intermediates + ?Sized>(&self, r: &R) -> Result<RasterBytes, Error> {
        let mut sum = RasterBytes {
            bytes: 0,
            exact: true,
        };
        for &(id, _) in self.held.values() {
            let b = r.bytes(id)?;
            sum.bytes += b.bytes;
            sum.exact &= b.exact;
        }
        Ok(sum)
    }
}

/// Releases what a failing [`Layer::commit_flat`] obtained: `rasters`,
/// then `flats`. Neither call waits. A release failing here is the
/// renderer's internal error (the ids were just issued): it panics,
/// naming that error and the commit's.
fn unwind<R: FlatRenderer + ?Sized>(
    r: &mut R,
    rasters: &[RasterId],
    flats: &[FlatId],
    cause: &Error,
) {
    for &id in rasters {
        if let Err(e) = r.release(id) {
            panic!("internal error: releasing {id:?} after a failed commit ({cause}) failed: {e}");
        }
    }
    for &id in flats {
        if let Err(e) = r.release_flat(id) {
            panic!("internal error: releasing {id:?} after a failed commit ({cause}) failed: {e}");
        }
    }
}

/// The smallest power of two at least `x`, for `x` finite and positive.
/// Panics if that is past the largest finite `f64`.
fn pow2_at_least(x: f64) -> f64 {
    const MANTISSA: u64 = (1 << 52) - 1;
    let bits = x.to_bits();
    let exp = bits >> 52;
    let mantissa = bits & MANTISSA;
    if exp == 0 {
        // Subnormal: x = mantissa·2^-1074, and 1 << k, for k ≤ 52, is
        // the bits of 2^(k-1074).
        return f64::from_bits(1 << mantissa.next_power_of_two().trailing_zeros());
    }
    if mantissa == 0 {
        return x;
    }
    assert!(
        exp + 1 < 0x7ff,
        "begin_frame: no finite power of two is at least {x}"
    );
    f64::from_bits((exp + 1) << 52)
}

#[cfg(test)]
mod tests {
    //! Mutation, run and restored (D-19): `index` reading
    //! `self.rasters[0]` for every want: caught by
    //! `each_want_indexes_its_raster_and_value`.

    use spinext_core::{
        Error, Fill, FillRule, Frame, Path, PreparedFill, RasterId, RasterValue, Renderer, Target,
        TileSize, Transform, prepare,
    };

    use super::Layer;

    /// A renderer that hands out ids from 100 and keeps nothing else.
    struct Ids(u32);

    impl Renderer for Ids {
        fn name(&self) -> &str {
            "ids"
        }

        fn rasterize(&mut self, _: &PreparedFill) -> Result<RasterId, Error> {
            self.0 += 1;
            Ok(RasterId(self.0))
        }

        fn release(&mut self, _: RasterId) -> Result<(), Error> {
            Ok(())
        }

        fn raster_value(&mut self, _: RasterId) -> Result<RasterValue, Error> {
            Ok(RasterValue::new())
        }

        fn render(&mut self, _: &Frame, _: TileSize, _: &mut Target) -> Result<(), Error> {
            Ok(())
        }
    }

    fn fill() -> PreparedFill {
        let mut path = Path::new();
        path.move_to(1.0, 1.0);
        path.line_to(5.0, 1.0);
        path.line_to(3.0, 4.0);
        path.close();
        prepare(&Fill {
            path,
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        })
        .unwrap()
    }

    /// Two keys, one requested twice, over two frames: misses in the
    /// first, a hit and a miss in the second. Each want indexes its own
    /// raster and the value its key was made with.
    #[test]
    fn each_want_indexes_its_raster_and_value() {
        let mut r = Ids(99);
        let mut layer: Layer<u8, u32> = Layer::new();
        let make = |v: u32| move |_: &mut _| Ok::<_, ()>((fill(), v));

        let a = layer.request(1, make(10)).unwrap();
        let b = layer.request(2, make(20)).unwrap();
        let a2 = layer.request(1, make(11)).unwrap();
        assert_eq!(a, a2);
        let c = layer.commit(&mut r).unwrap();
        assert_eq!(c[a], (RasterId(100), 10));
        assert_eq!(c[b], (RasterId(101), 20));
        assert_eq!(c[a2], (RasterId(100), 10));

        // Key 2 first now, so its want comes before key 1's.
        let b = layer.request(2, make(21)).unwrap();
        let d = layer.request(3, make(30)).unwrap();
        let b2 = layer.request(2, make(22)).unwrap();
        let c = layer.commit(&mut r).unwrap();
        assert_eq!(c[b], (RasterId(101), 20));
        assert_eq!(c[b2], (RasterId(101), 20));
        assert_eq!(c[d], (RasterId(102), 30));
        assert_eq!(c.prepared, 1);
    }
}

#[cfg(test)]
mod shared_bits_tests {
    //! Mutation (D-19): a table made with every bit set, which always says
    //! "maybe", is caught by `few_bits_are_set`.

    use spinext_core::flat::CheckedFlat;
    use spinext_core::flat_renderer::FlatId;
    use spinext_core::{FillRule, Path};

    use super::{SharedBits, SharedMap};

    /// As many paths as Paris shares (design/032 section 3), with dense
    /// ids and with multiples of 3: 2^20 bits, each path's set, and under
    /// 6% of them set, so that few unshared paths search the shared map.
    #[test]
    fn few_bits_are_set() {
        let empty = CheckedFlat::flatten(&Path::new(), FillRule::NonZero, 1.0).unwrap();
        for step in [1, 3] {
            let shared: SharedMap = (0..35_876)
                .map(|i| (step * i, (FlatId(0), *empty.figures())))
                .collect();
            let table = SharedBits::of(&shared);
            assert_eq!(table.words.len(), (1 << 20) / 64);
            assert!(shared.keys().all(|&path| table.may_hold(path)));
            let set: u32 = table.words.iter().map(|w| w.count_ones()).sum();
            let share = f64::from(set) / f64::from(1 << 20);
            assert!(share < 0.06, "ids times {step}: {share} set");
        }
    }
}

#[cfg(test)]
mod flat_total_tests {
    //! The running total of `flat_bytes_held` against
    //! `flat_bytes_summed`, and a placed miss's n taken from the ref
    //! `request_flat` gave last, over a seeded sequence of frames.
    //!
    //! Mutations, each run and restored (D-19), each caught by
    //! `running_total_matches_the_sum`:
    //! - `finish` not zeroing the total when the level changes;
    //! - `take_all_flats` not zeroing it;
    //! - `forget_all` not zeroing it;
    //! - `commit_flat` adding an upload's bytes as it uploads, before
    //!   the batch succeeds (a failed commit counted);
    //! - `commit_flat` adding the frame's bytes before `finish`, so that
    //!   a level change drops them;
    //! - `request_with` taking the last given n for any ref (the guard
    //!   `g == flat` dropped).

    use std::collections::{BTreeMap, BTreeSet};

    use spinext_core::flat_renderer::{FlatId, FlatRenderer};
    use spinext_core::{
        Error, FillRule, FlatPath, Frame, Intermediates, Path, Placed, Point, PreparedFill,
        RasterBytes, RasterId, RasterValue, Renderer, Segment, Target, TileSize, TimelineValue,
        flatten,
    };

    use super::{Layer, Make};

    /// A renderer that issues ids, holds flats with a `flat_bytes` that
    /// depends on the handle too (so the total must come from the
    /// renderer, not the figures), and fails one call on demand.
    #[derive(Default)]
    struct Stub {
        next_raster: u32,
        rasters: BTreeSet<RasterId>,
        next_flat: u32,
        flats: BTreeMap<FlatId, u64>,
        fail_upload: Option<usize>,
        uploads: usize,
        fail_rasterize_all: bool,
        fail_placed_all: bool,
    }

    impl Stub {
        fn new_raster(&mut self) -> RasterId {
            let id = RasterId(self.next_raster);
            self.next_raster += 1;
            self.rasters.insert(id);
            id
        }
    }

    impl Renderer for Stub {
        fn name(&self) -> &str {
            "stub"
        }

        fn rasterize(&mut self, _: &PreparedFill) -> Result<RasterId, Error> {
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

        fn raster_value(&mut self, _: RasterId) -> Result<RasterValue, Error> {
            Ok(RasterValue::new())
        }

        fn render(&mut self, _: &Frame, _: TileSize, _: &mut Target) -> Result<(), Error> {
            Ok(())
        }
    }

    impl Intermediates for Stub {
        fn completed(&self) -> TimelineValue {
            TimelineValue::default()
        }

        fn ready_at(&self, _: RasterId) -> Result<Option<TimelineValue>, Error> {
            Ok(Some(TimelineValue::default()))
        }

        fn wait_until(&self, _: TimelineValue) {}

        fn bytes(&self, _: RasterId) -> Result<RasterBytes, Error> {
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
            let id = FlatId(self.next_flat);
            self.next_flat += 1;
            let bytes = 8 * flat.segment_count() as u64 + u64::from(id.0 % 5);
            self.flats.insert(id, bytes);
            Ok(id)
        }

        fn rasterize_placed(&mut self, flat: FlatId, _: &Placed) -> Result<RasterId, Error> {
            if !self.flats.contains_key(&flat) {
                return Err(Error::UnknownFlat(flat));
            }
            Ok(self.new_raster())
        }

        fn rasterize_placed_all(
            &mut self,
            fills: &[(FlatId, Placed)],
        ) -> Result<Vec<RasterId>, Error> {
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

    const UNIT: Placed = Placed {
        a: [1 << 39, 0, 0, 1 << 39],
        c: [0, 0],
    };

    /// Path `k`: a curved triangle of its own size, whose flattening
    /// depends on the level.
    fn path_of(k: u64) -> Path {
        let s = 2.0 + 3.0 * k as f64;
        let mut p = Path::new();
        p.move_to(0.0, 0.0)
            .line_to(s, 0.0)
            .quad_to(Point::new(s, s), Point::new(0.0, s))
            .close();
        p
    }

    fn good() -> PreparedFill {
        PreparedFill {
            segments: vec![Segment::new(0, 0, 32, 32)],
            rule: FillRule::NonZero,
        }
    }

    /// A small LCG.
    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) % n
        }
    }

    const NORMS: [f64; 7] = [0.3, 1.0, 1.5, 3.0, 5.0, 20.0, 70.0];

    /// Seeded frames with hits and misses, level changes, a closure that
    /// returns a ref other than the last it was given, prepared misses,
    /// failing uploads, `rasterize_all` and `rasterize_placed_all`, a
    /// failing `request_with`, `abandon`, plain `commit`,
    /// `release_due_flat`, `take_all_flats` and `forget_all`. After every
    /// step `flat_bytes_held` equals the sum over the held flats, and each
    /// successful commit's `placed_segments` equals the Σ n of the refs
    /// its placed misses returned.
    #[test]
    fn running_total_matches_the_sum() {
        for seed in 0..40u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
            let mut r = Stub::default();
            let mut layer: Layer<u32> = Layer::new();
            let mut key = 0u32;
            let mut checked = 0;
            for step in 0..120 {
                let what = format!("seed {seed} step {step}");
                match rng.below(20) {
                    0 => {
                        for id in layer.take_all_flats() {
                            r.release_flat(id).expect("a flat the stub holds");
                        }
                    }
                    1 => layer.forget_all(),
                    2 => {
                        layer
                            .release_due_flat(&mut r)
                            .expect("releases the due retirees");
                    }
                    3 => {
                        // Prepared misses only, committed by plain
                        // `commit`, with or without `begin_frame`.
                        if rng.below(2) == 0 {
                            layer.begin_frame(NORMS[rng.below(7) as usize]);
                        }
                        for _ in 0..rng.below(3) {
                            key += 1;
                            layer
                                .request_with(key, |_, _| {
                                    Ok::<_, Error>((Make::Prepared(good()), ()))
                                })
                                .expect("the request succeeds");
                        }
                        layer.commit(&mut r).expect("commits");
                    }
                    _ => {
                        layer.begin_frame(NORMS[rng.below(7) as usize]);
                        let mut expected_n = 0usize;
                        let fail_request = rng.below(10) == 0;
                        let mut failed = false;
                        let requests = 1 + rng.below(6);
                        for q in 0..requests {
                            // Keys repeat across frames, so some hit.
                            let k = rng.below(12) as u32;
                            let path = rng.below(8);
                            let other = rng.below(8);
                            let twice = rng.below(3) == 0;
                            let fail = fail_request && q + 1 == requests;
                            let mut n_returned = None;
                            let got = layer.request_with(k, |_, flats| {
                                let made =
                                    |level| flatten(&path_of(path), FillRule::NonZero, level);
                                let (ra, fa) = flats.request_flat(path, made)?;
                                if twice {
                                    // A second path given last; the first
                                    // is returned.
                                    flats.request_flat(other, |level| {
                                        flatten(&path_of(other), FillRule::NonZero, level)
                                    })?;
                                }
                                if fail {
                                    return Err(Error::PlacedOutOfRange);
                                }
                                n_returned = Some(fa.segments as usize);
                                Ok((Make::Placed(ra, UNIT), ()))
                            });
                            match got {
                                Ok(_) => expected_n += n_returned.unwrap_or(0),
                                Err(_) => {
                                    assert!(fail, "{what}: only the injected failure fails");
                                    failed = true;
                                    break;
                                }
                            }
                            if rng.below(4) == 0 {
                                key += 1;
                                layer
                                    .request_with(1000 + key, |_, _| {
                                        Ok::<_, Error>((Make::Prepared(good()), ()))
                                    })
                                    .expect("the request succeeds");
                            }
                        }
                        if !failed {
                            match rng.below(8) {
                                0 => layer.abandon(),
                                1 => {
                                    r.fail_upload = Some(r.uploads);
                                    // Fails at its first upload; with none
                                    // pending, it commits.
                                    if let Ok((_, flats)) = layer.commit_flat(&mut r) {
                                        assert_eq!(flats.uploaded, 0, "{what}");
                                        assert_eq!(flats.placed_segments, expected_n, "{what}");
                                    }
                                }
                                2 => {
                                    r.fail_rasterize_all = true;
                                    assert!(layer.commit_flat(&mut r).is_err(), "{what}");
                                }
                                3 => {
                                    r.fail_placed_all = true;
                                    assert!(layer.commit_flat(&mut r).is_err(), "{what}");
                                }
                                _ => {
                                    let (_, flats) = layer.commit_flat(&mut r).expect("commits");
                                    assert_eq!(flats.placed_segments, expected_n, "{what}");
                                }
                            }
                            r.fail_upload = None;
                            r.fail_rasterize_all = false;
                            r.fail_placed_all = false;
                        }
                    }
                }
                assert_eq!(
                    layer.flat_bytes_held(&r),
                    layer.flat_bytes_summed(&r),
                    "{what}"
                );
                if layer.flats_held() > 0 {
                    checked += 1;
                }
            }
            assert!(
                checked > 10,
                "seed {seed}: flats were held at {checked} steps"
            );
        }
    }
}

#[cfg(test)]
mod kept_level_tests {
    //! design/018 section 2 (a): the layer's private bookkeeping over a
    //! current and a kept level, which the tests under `tests/` see only
    //! through counts.
    //!
    //! Mutations, each run and restored (D-19), each caught by
    //! `bookkeeping_over_both_levels`:
    //! - `retire_kept` leaving the retired flats' n in `flat_segments`;
    //! - the swap in `finish` not swapping the byte totals;
    //! - `forget_all` not clearing the kept level's map;
    //! - `retire_kept` not retiring (the kept map dropped unreleased).

    use std::collections::{BTreeMap, BTreeSet};

    use spinext_core::flat::CheckedFlat;
    use spinext_core::flat_renderer::{FlatId, FlatRenderer};
    use spinext_core::{
        Error, FillRule, FlatPath, Frame, Intermediates, Path, Placed, Point, PreparedFill,
        RasterBytes, RasterId, RasterValue, Renderer, Target, TileSize, TimelineValue, flatten,
    };

    use super::{Layer, Make};

    /// A renderer that issues ids and holds flats with a `flat_bytes`
    /// that depends on the handle.
    #[derive(Default)]
    struct Stub {
        next_raster: u32,
        next_flat: u32,
        flats: BTreeMap<FlatId, u64>,
    }

    impl Renderer for Stub {
        fn name(&self) -> &str {
            "stub"
        }

        fn rasterize(&mut self, _: &PreparedFill) -> Result<RasterId, Error> {
            self.next_raster += 1;
            Ok(RasterId(self.next_raster))
        }

        fn release(&mut self, _: RasterId) -> Result<(), Error> {
            Ok(())
        }

        fn raster_value(&mut self, _: RasterId) -> Result<RasterValue, Error> {
            Ok(RasterValue::new())
        }

        fn render(&mut self, _: &Frame, _: TileSize, _: &mut Target) -> Result<(), Error> {
            Ok(())
        }
    }

    impl Intermediates for Stub {
        fn completed(&self) -> TimelineValue {
            TimelineValue::new(u64::MAX)
        }

        fn ready_at(&self, _: RasterId) -> Result<Option<TimelineValue>, Error> {
            Ok(Some(TimelineValue::default()))
        }

        fn wait_until(&self, _: TimelineValue) {}

        fn bytes(&self, _: RasterId) -> Result<RasterBytes, Error> {
            Ok(RasterBytes {
                bytes: 0,
                exact: true,
            })
        }
    }

    impl FlatRenderer for Stub {
        fn upload_flat(&mut self, flat: &FlatPath) -> Result<FlatId, Error> {
            let id = FlatId(self.next_flat);
            self.next_flat += 1;
            let bytes = 8 * flat.segment_count() as u64 + u64::from(id.0 % 7);
            self.flats.insert(id, bytes);
            Ok(id)
        }

        fn rasterize_placed(&mut self, _: FlatId, _: &Placed) -> Result<RasterId, Error> {
            self.next_raster += 1;
            Ok(RasterId(self.next_raster))
        }

        fn rasterize_placed_all(
            &mut self,
            fills: &[(FlatId, Placed)],
        ) -> Result<Vec<RasterId>, Error> {
            if let Some(&(f, _)) = fills.iter().find(|(f, _)| !self.flats.contains_key(f)) {
                return Err(Error::UnknownFlat(f));
            }
            Ok(fills
                .iter()
                .map(|_| {
                    self.next_raster += 1;
                    RasterId(self.next_raster)
                })
                .collect())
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

    const UNIT: Placed = Placed {
        a: [1 << 39, 0, 0, 1 << 39],
        c: [0, 0],
    };

    fn path_of(k: u64) -> Path {
        let s = 2.0 + 3.0 * k as f64;
        let mut p = Path::new();
        p.move_to(0.0, 0.0)
            .line_to(s, 0.0)
            .quad_to(Point::new(s, s), Point::new(0.0, s))
            .close();
        p
    }

    /// A small LCG.
    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) % n
        }
    }

    const NORMS: [f64; 9] = [0.6, 0.9, 1.065, 1.5, 1.9, 2.1, 3.0, 4.26, 12.0];

    /// The layer's private state against what it holds: `flat_segments`
    /// has exactly the ids of both maps, each map's keys carry its level,
    /// the byte total is the renderer's Σ over both maps, at levels kept
    /// 1 there is no kept level, the kept level is not the current one,
    /// and the renderer holds exactly the held flats and the retirees.
    fn check(layer: &Layer<u32>, r: &Stub, what: &str) {
        let ids: BTreeSet<FlatId> = layer
            .flats
            .values()
            .chain(layer.kept_flats.values())
            .map(|&(id, _)| id)
            .collect();
        assert_eq!(
            layer.flat_segments.keys().copied().collect::<BTreeSet<_>>(),
            ids,
            "{what}: flat_segments"
        );
        for (map, level) in [
            (&layer.flats, layer.level),
            (&layer.kept_flats, layer.kept_level),
        ] {
            for &(_, bits) in map.keys() {
                assert_eq!(Some(bits), level.map(f64::to_bits), "{what}: a key's level");
            }
        }
        let sum: u64 = ids.iter().map(|id| r.flats[id]).sum();
        assert_eq!(layer.flat_bytes_held(r), Ok(sum), "{what}: bytes");
        if layer.levels_kept() == 1 {
            assert_eq!(layer.kept_level, None, "{what}: kept at 1");
        }
        if let (Some(k), Some(l)) = (layer.kept_level, layer.level) {
            assert_ne!(k, l, "{what}: kept is not current");
        }
        let mut owned = ids;
        owned.extend(layer.flat_retirees.iter().map(|&(id, _)| id));
        assert_eq!(
            r.flats.keys().copied().collect::<BTreeSet<_>>(),
            owned,
            "{what}: the renderer holds the held flats and the retirees"
        );
    }

    /// Seeded frames over norms whose levels swap, cross cold and return,
    /// with `set_levels_kept` toggled between frames, `release_due_flat`,
    /// `take_all_flats` and `forget_all`; [`check`] after every step.
    #[test]
    fn bookkeeping_over_both_levels() {
        let mut swaps = 0;
        for seed in 0..40u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
            let mut r = Stub::default();
            let mut layer: Layer<u32> = Layer::new();
            layer.set_levels_kept(2);
            let mut key = 0u32;
            for step in 0..100 {
                let what = format!("seed {seed} step {step}");
                match rng.below(16) {
                    0 => layer.set_levels_kept(1 + rng.below(2) as u8),
                    1 => {
                        for id in layer.take_all_flats() {
                            r.release_flat(id).expect("a flat the stub holds");
                        }
                    }
                    2 => {
                        // The stub's flats stay; it is dropped with them.
                        layer.forget_all();
                        r = Stub::default();
                    }
                    _ => {
                        let before = (layer.level, layer.kept_level);
                        let level = layer.begin_frame(NORMS[rng.below(9) as usize]);
                        if before.1 == Some(level) && before.0 != Some(level) {
                            swaps += 1;
                        }
                        for _ in 0..1 + rng.below(4) {
                            key += 1;
                            let path = rng.below(6);
                            layer
                                .request_with(key, |_, flats| {
                                    let (f, _) = flats.request_flat(path, |level| {
                                        flatten(&path_of(path), FillRule::NonZero, level)
                                    })?;
                                    Ok::<_, Error>((Make::Placed(f, UNIT), ()))
                                })
                                .expect("the request succeeds");
                        }
                        layer.commit_flat(&mut r).expect("commits");
                        layer
                            .release_due_flat(&mut r)
                            .expect("releases the due retirees");
                    }
                }
                check(&layer, &r, &what);
            }
        }
        assert!(swaps > 50, "{swaps} swaps");
    }

    /// Asks for `paths` in a frame at `norm`, each under a raster key not
    /// held, and returns the searches of the flat maps that took. The
    /// frame is left open.
    fn searches_of(layer: &mut Layer<u32>, key: &mut u32, norm: f64, paths: &[u64]) -> usize {
        let before = layer.flats.searches + layer.kept_flats.searches;
        layer.begin_frame(norm);
        for &path in paths {
            *key += 1;
            layer
                .request_with(*key, |_, flats| {
                    let (f, _) = flats.request_flat(path, |level| {
                        flatten(&path_of(path), FillRule::NonZero, level)
                    })?;
                    Ok::<_, Error>((Make::Placed(f, UNIT), ()))
                })
                .expect("the request succeeds");
        }
        layer.flats.searches + layer.kept_flats.searches - before
    }

    /// The commit goes over the uploads several times: one is two cache
    /// lines of an Apple CPU.
    #[test]
    fn an_upload_is_256_bytes() {
        assert_eq!(size_of::<CheckedFlat>(), 256);
    }

    /// design/032 section 3: a commit that outgrows the bit table walks
    /// over the paths shared before it alone, not those it uploads. Mutation
    /// (D-19): `hold_shared` not counting the marked uploads.
    #[test]
    fn an_outgrown_table_walks_over_the_old_paths_alone() {
        let mut r = Stub::default();
        let mut layer: Layer<u64> = Layer::new();
        let mut held = 0;
        // Paths uploaded, and the paths walked over to make the table the
        // commit leaves: the first has room for 65,536 paths, the second
        // for the last one.
        for (uploads, walked) in [(10, 0), (65_526, 0), (100, 65_536), (1, 65_536)] {
            layer.begin_frame(1.0);
            for path in held..held + uploads {
                layer
                    .request_with(path, |_, flats| {
                        let (f, _) = flats.request_path(path, &Path::new(), FillRule::NonZero)?;
                        Ok::<_, Error>((Make::Placed(f, UNIT), ()))
                    })
                    .expect("the request succeeds");
            }
            held += uploads;
            layer.commit_flat(&mut r).expect("commits");
            assert_eq!(layer.flats_shared() as u64, held);
            assert_eq!(layer.shared_bits.walked, walked, "{held} paths held");
            assert!((0..held).all(|path| layer.shared_bits.may_hold(path)));
        }
    }

    /// The order a level's flats were last asked for in outlasts a time as
    /// the kept level, frames whose requests all miss it included; and an
    /// abandoned frame costs the next one two searches, where it began
    /// and where the abandoned one stopped, and the one after none.
    #[test]
    fn the_order_outlasts_a_swap_and_an_abandoned_frame() {
        const PATHS: [u64; 6] = [3, 0, 5, 1, 4, 2];
        let mut r = Stub::default();
        let mut layer: Layer<u32> = Layer::new();
        layer.set_levels_kept(2);
        let mut key = 0;
        // (norm, searches): a cold level searches for every path; the
        // next frame there for its first path, which follows nothing; the
        // one after for its first path, which follows the last entry.
        for (step, (norm, want)) in [
            (1.0, 6),
            (1.0, 1),
            (1.0, 1),
            (1.0, 0),
            // A cold level, asked for in the map of the level left.
            (8.0, 6),
            (8.0, 1),
            // Back to the first level, then to the second.
            (1.0, 0),
            (1.0, 0),
            (8.0, 1),
            (8.0, 0),
        ]
        .into_iter()
        .enumerate()
        {
            let got = searches_of(&mut layer, &mut key, norm, &PATHS);
            assert_eq!(got, want, "step {step}");
            layer.commit_flat(&mut r).expect("commits");
            assert_eq!(layer.level(), Some(norm), "step {step}");
            check(&layer, &r, &format!("step {step}"));
        }
        assert_eq!(searches_of(&mut layer, &mut key, 8.0, &PATHS[..3]), 0);
        layer.abandon();
        check(&layer, &r, "abandoned");
        for want in [2, 0] {
            assert_eq!(searches_of(&mut layer, &mut key, 8.0, &PATHS), want);
            layer.commit_flat(&mut r).expect("commits");
        }
    }
}
