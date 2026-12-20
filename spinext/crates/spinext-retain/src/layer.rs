// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The layer: its map, the frame being built, the retirees.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasher, Hash};
use std::mem;
use std::ops::Index;

use spinext_core::flat::{FlatFigures, validate_flat};
use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Error, FlatPath, Intermediates, Placed, PreparedFill, Preparer, RasterBytes, RasterId,
    Renderer, TimelineValue, validate_prepared_fill,
};

use crate::WordBuild;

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
}

/// The flat paths a layer holds, keyed by (path, the level's bits).
type FlatMap = BTreeMap<(u64, u64), (FlatId, FlatFigures)>;

/// design/017: the layer's flat map and the frame's pending uploads,
/// lent to a miss closure of [`Layer::request_with`].
pub struct Flats<'a> {
    /// The flats the layer holds, all at the current level.
    held: &'a FlatMap,
    /// The frame's pending uploads in request order: the caller's path,
    /// the flattened path and its figures.
    uploads: &'a mut Vec<(u64, FlatPath, FlatFigures)>,
    /// The frame's map from path to its pending upload's index.
    upload_index: &'a mut HashMap<u64, u32, WordBuild>,
    /// The frame's level; `None` in a frame without `begin_frame`.
    level: Option<f64>,
}

impl Flats<'_> {
    /// The frame's level. Panics in a frame without
    /// [`Layer::begin_frame`].
    pub fn level(&self) -> f64 {
        self.level
            .expect("a flat path requested in a frame without begin_frame")
    }

    /// The flat path `path` at the frame's level: a hit returns
    /// [`FlatRef::Held`] and its figures; a miss calls `make(level)`,
    /// runs `validate_flat` (its `Error` becoming `E`) and keeps the path
    /// as the frame's next pending upload, returning
    /// [`FlatRef::Pending`]. A path requested twice in a frame is one
    /// upload, and its second request calls no closure. Panics in a frame
    /// without [`Layer::begin_frame`].
    pub fn request_flat<E: From<Error>>(
        &mut self,
        path: u64,
        make: impl FnOnce(f64) -> Result<FlatPath, E>,
    ) -> Result<(FlatRef, FlatFigures), E> {
        let level = self.level();
        if let Some(&(id, figures)) = self.held.get(&(path, level.to_bits())) {
            return Ok((FlatRef::Held(id), figures));
        }
        if let Some(&i) = self.upload_index.get(&path) {
            return Ok((FlatRef::Pending(i), self.uploads[i as usize].2));
        }
        let flat = make(level)?;
        let figures = validate_flat(&flat)?;
        let i = u32::try_from(self.uploads.len()).expect("fewer than 2³² uploads in a frame");
        self.uploads.push((path, flat, figures));
        self.upload_index.insert(path, i);
        Ok((FlatRef::Pending(i), figures))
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
    placed: Vec<(FlatRef, Placed)>,
    placed_values: Vec<V>,
    placed_segments: usize,
    /// The frame's pending uploads and its map from path to upload.
    uploads: Vec<(u64, FlatPath, FlatFigures)>,
    upload_index: HashMap<u64, u32, WordBuild>,
    /// The frame's level, from `begin_frame`; `None` without one.
    pending_level: Option<f64>,
    /// Rasters retired and not yet released or taken, each with its tag,
    /// in retirement order.
    retirees: Vec<(RasterId, TimelineValue)>,
    /// The flats held, all at `level`, and each one's n by handle.
    flats: FlatMap,
    flat_segments: BTreeMap<FlatId, u32>,
    /// Flats retired and not yet released or taken, each with its tag,
    /// in retirement order.
    flat_retirees: Vec<(FlatId, TimelineValue)>,
    /// The current level; `None` until a commit makes one current.
    level: Option<f64>,
    /// The last value given to [`Layer::issued`]; the default before any.
    issued: TimelineValue,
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
            uploads: Vec::new(),
            upload_index: HashMap::with_hasher(WordBuild),
            pending_level: None,
            retirees: Vec::new(),
            flats: BTreeMap::new(),
            flat_segments: BTreeMap::new(),
            flat_retirees: Vec::new(),
            level: None,
            issued: TimelineValue::default(),
            preparer: Preparer::new(),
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
    /// current, retiring the old level's flats; the frame's uploads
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
            self.flat_retirees.extend(
                mem::take(&mut self.flats)
                    .into_values()
                    .map(|(id, _)| (id, tag)),
            );
            self.flat_segments.clear();
            self.level = Some(level);
        }
        if let Some(level) = self.pending_level {
            for (&(path, _, figures), &id) in self.uploads.iter().zip(uploaded) {
                self.flats.insert((path, level.to_bits()), (id, figures));
                self.flat_segments.insert(id, figures.segments);
            }
        }
        self.abandon();
        rasters
    }

    /// design/017: the current level; `None` until a commit makes one
    /// current.
    pub fn level(&self) -> Option<f64> {
        self.level
    }

    /// design/017 "Levels in the layer": the frame's level from the
    /// largest ‖M‖_F its requests will use, held as pending until the
    /// frame's commit succeeds. With no current level ℓ, or when
    /// `max_norm` exceeds ℓ or is at most ℓ/4, it is the smallest power
    /// of two at least `max_norm`; otherwise ℓ. Call it before the
    /// frame's first request. Panics on a `max_norm` not finite and
    /// positive, or above the largest finite power of two.
    pub fn begin_frame(&mut self, max_norm: f64) -> f64 {
        assert!(
            max_norm.is_finite() && max_norm > 0.0,
            "begin_frame: the largest norm {max_norm} is not finite and positive"
        );
        let level = match self.level {
            Some(l) if max_norm <= l && max_norm > l / 4.0 => l,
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
                        let mut flats = Flats {
                            held: &self.flats,
                            uploads: &mut self.uploads,
                            upload_index: &mut self.upload_index,
                            level: self.pending_level,
                        };
                        match make(&mut self.preparer, &mut flats) {
                            Ok((Make::Prepared(fill), v)) => {
                                self.misses.push(fill);
                                self.miss_values.push(v);
                                Source::Miss(self.misses.len() - 1)
                            }
                            Ok((Make::Placed(flat, placed), v)) => {
                                let n = match flat {
                                    FlatRef::Held(id) => *self
                                        .flat_segments
                                        .get(&id)
                                        .expect("a FlatRef::Held of a flat the layer holds"),
                                    FlatRef::Pending(i) => {
                                        self.uploads
                                            .get(i as usize)
                                            .expect("a FlatRef::Pending of this frame's uploads")
                                            .2
                                            .segments
                                    }
                                };
                                self.placed.push((flat, placed));
                                self.placed_values.push(v);
                                self.placed_segments += n as usize;
                                Source::Placed(self.placed.len() - 1)
                            }
                            Err(err) => {
                                self.abandon();
                                return Err(err);
                            }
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
    /// any renderer call; then `upload_flat` for each pending path in
    /// order; one `rasterize_all` of the prepared misses; one
    /// `rasterize_placed_all` of the placed misses, each `Pending(i)`
    /// resolved to the frame's i-th upload. On success it ends the frame
    /// as [`Layer::commit`] does and holds the uploads at the frame's
    /// level. On any error it releases the rasters and flats it obtained
    /// (neither call waits) and returns the error, with every state as
    /// before the frame's first request and the frame's requests dropped.
    /// A release failing during that unwinding panics, naming both
    /// errors.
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
        for (_, path, _) in &self.uploads {
            match r.upload_flat(path) {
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
        let fills: Vec<(FlatId, Placed)> = self
            .placed
            .iter()
            .map(|&(flat, placed)| {
                let id = match flat {
                    FlatRef::Held(id) => id,
                    FlatRef::Pending(i) => uploaded[i as usize],
                };
                (id, placed)
            })
            .collect();
        let placed_ids = match r.rasterize_placed_all(&fills) {
            Ok(ids) => ids,
            Err(e) => {
                unwind(r, &ids, &uploaded, &e);
                self.abandon();
                return Err(e);
            }
        };
        assert_eq!(
            placed_ids.len(),
            fills.len(),
            "rasterize_placed_all returned one id per fill"
        );
        let prepared = self.misses.len();
        let segments = self.misses.iter().map(|f| f.segments.len()).sum();
        let flats = CommittedFlats {
            placed: self.placed.len(),
            placed_segments: self.placed_segments,
            uploaded: uploaded.len(),
        };
        let rasters = self.finish(&ids, &placed_ids, &uploaded);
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

    /// design/017: empties the held flats (in the flat map's order) then
    /// the retired ones (in retirement order), returning them for the
    /// caller to release; the level becomes `None`.
    pub fn take_all_flats(&mut self) -> Vec<FlatId> {
        let mut out: Vec<FlatId> = mem::take(&mut self.flats)
            .into_values()
            .map(|(id, _)| id)
            .collect();
        out.extend(self.flat_retirees.drain(..).map(|(id, _)| id));
        self.flat_segments.clear();
        self.level = None;
        out
    }

    /// design/017: the flats held (not counting retirees).
    pub fn flats_held(&self) -> usize {
        self.flats.len()
    }

    /// design/017: Σ `flat_bytes` over the held flats; retirees are not
    /// counted.
    pub fn flat_bytes_held<R: FlatRenderer + ?Sized>(&self, r: &R) -> Result<u64, Error> {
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
        self.uploads.clear();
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
    /// rasters, flats, both kinds of retirees and the level. The frame's
    /// requests are dropped; the last issued value is kept.
    pub fn forget_all(&mut self) {
        self.held.clear();
        self.retirees.clear();
        self.flats.clear();
        self.flat_segments.clear();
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
