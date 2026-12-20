// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The layer: its map, the frame being built, the retirees.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::hash::{BuildHasher, Hash};
use std::mem;
use std::ops::Index;

use spinext_core::flat::FlatFigures;
use spinext_core::flat_renderer::{FlatId, FlatRenderer};
use spinext_core::{
    Error, FlatPath, Intermediates, Placed, PreparedFill, Preparer, RasterBytes, RasterId,
    Renderer, TimelineValue,
};

use crate::WordBuild;

/// A request's result: the index of its key in the frame's list of
/// distinct keys, resolved to a [`RasterId`] at [`Layer::commit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Want(u32);

/// design/017: a flat path a frame uses: one the layer holds, or the
/// frame's i-th pending upload.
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

/// design/017: the layer's flat map and the frame's pending uploads,
/// lent to a miss closure of [`Layer::request_with`]. A skeleton for
/// step g1-t; step g6 implements it.
pub struct Flats<'a> {
    lent: core::marker::PhantomData<&'a mut ()>,
}

impl Flats<'_> {
    /// The frame's level.
    pub fn level(&self) -> f64 {
        let _ = self.lent;
        unimplemented!("design/017 step g6: Flats::level")
    }

    /// The flat path `path` at the frame's level: a hit returns
    /// [`FlatRef::Held`] and its figures; a miss calls `make(level)`,
    /// runs `validate_flat` and keeps the path as the frame's next
    /// pending upload.
    pub fn request_flat<E: From<Error>>(
        &mut self,
        path: u64,
        make: impl FnOnce(f64) -> Result<FlatPath, E>,
    ) -> Result<(FlatRef, FlatFigures), E> {
        let _ = (path, make);
        unimplemented!("design/017 step g6: Flats::request_flat")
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
    /// A miss: its index in the frame's misses.
    Miss(usize),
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
    /// Rasters retired and not yet released or taken, each with its tag,
    /// in retirement order.
    retirees: Vec<(RasterId, TimelineValue)>,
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
            retirees: Vec::new(),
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
    pub fn commit<R: Renderer + ?Sized>(&mut self, r: &mut R) -> Result<Committed<V>, Error> {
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
        let mut kept: HashMap<K, (RasterId, V), S> =
            HashMap::with_capacity_and_hasher(self.wants.len(), S::default());
        let mut rasters = Vec::with_capacity(self.wants.len());
        for &(key, source) in &self.wants {
            let held = match source {
                Source::Held(id, v) => (id, v),
                Source::Miss(i) => (ids[i], self.miss_values[i]),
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
        self.abandon();
        Ok(Committed {
            rasters,
            prepared,
            segments,
        })
    }

    /// design/017: the current level; `None` until a commit makes one
    /// current. A skeleton for step g1-t; step g6 implements it.
    pub fn level(&self) -> Option<f64> {
        unimplemented!("design/017 step g6: level")
    }

    /// design/017 "Levels in the layer": the frame's level from the
    /// largest ‖M‖_F its requests will use, held as pending until the
    /// frame's commit succeeds. A skeleton for step g1-t; step g6
    /// implements it.
    pub fn begin_frame(&mut self, max_norm: f64) -> f64 {
        let _ = max_norm;
        unimplemented!("design/017 step g6: begin_frame")
    }

    /// design/017: [`Layer::request`] whose miss closure may also use
    /// flat paths and return a placed fill. A skeleton for step g1-t;
    /// step g6 implements it.
    pub fn request_with<E>(
        &mut self,
        key: K,
        make: impl FnOnce(&mut Preparer, &mut Flats<'_>) -> Result<(Make, V), E>,
    ) -> Result<Want, E> {
        let _ = (key, make);
        unimplemented!("design/017 step g6: request_with")
    }

    /// design/017: the frame's uploads, prepared misses and placed
    /// misses in that order; on any error everything is as before the
    /// frame. A skeleton for step g1-t; step g6 implements it.
    pub fn commit_flat<R: FlatRenderer + ?Sized>(
        &mut self,
        r: &mut R,
    ) -> Result<(Committed<V>, CommittedFlats), Error> {
        let _ = r;
        unimplemented!("design/017 step g6: commit_flat")
    }

    /// design/017: [`Layer::release_due`] for rasters and flats; the
    /// count of both released. A skeleton for step g1-t; step g6
    /// implements it.
    pub fn release_due_flat<R: Intermediates + FlatRenderer + ?Sized>(
        &mut self,
        r: &mut R,
    ) -> Result<usize, Error> {
        let _ = r;
        unimplemented!("design/017 step g6: release_due_flat")
    }

    /// design/017: the held flats, then the retired ones; the level
    /// becomes `None`. A skeleton for step g1-t; step g6 implements it.
    pub fn take_all_flats(&mut self) -> Vec<FlatId> {
        unimplemented!("design/017 step g6: take_all_flats")
    }

    /// design/017: the flats held. A skeleton for step g1-t; step g6
    /// implements it.
    pub fn flats_held(&self) -> usize {
        unimplemented!("design/017 step g6: flats_held")
    }

    /// design/017: Σ `flat_bytes` over the held flats. A skeleton for
    /// step g1-t; step g6 implements it.
    pub fn flat_bytes_held<R: FlatRenderer + ?Sized>(&self, r: &R) -> Result<u64, Error> {
        let _ = r;
        unimplemented!("design/017 step g6: flat_bytes_held")
    }

    /// Drops the frame's requests (a frame abandoned before commit). The
    /// frame's buffers keep their capacity.
    pub fn abandon(&mut self) {
        self.index.clear();
        self.wants.clear();
        self.misses.clear();
        self.miss_values.clear();
    }

    /// The value of the render that names the frame just committed. The
    /// rasters later commits retire are tagged with it.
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

    /// Empties the layer without releasing (its renderer was dropped).
    /// The frame's requests are dropped; the last issued value is kept.
    pub fn forget_all(&mut self) {
        self.held.clear();
        self.retirees.clear();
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
