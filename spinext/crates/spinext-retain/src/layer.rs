// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The layer: its map, the frame being built, the retirees.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::hash::{BuildHasher, Hash, Hasher};
use std::mem;
use std::ops::Index;

use spinext_core::{
    Error, Intermediates, PreparedFill, Preparer, RasterBytes, RasterId, Renderer, TimelineValue,
};

use crate::WordBuild;

/// A request's result: the index of its key in the frame's list of
/// distinct keys, resolved to a [`RasterId`] at [`Layer::commit`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Want(u32);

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

/// A key with its hash by the layer's hasher, computed once in
/// [`Layer::request`]. Its `Hash` writes only the stored hash, which
/// [`PassBuild`] passes through, so a map of `Hashed` keys places,
/// grows and iterates as a map of the bare keys with the layer's
/// hasher does for the same insertions and capacities, without hashing
/// the key again.
#[derive(Clone, Copy, Debug)]
struct Hashed<K> {
    hash: u64,
    key: K,
}

impl<K: Eq> PartialEq for Hashed<K> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash && self.key == other.key
    }
}

impl<K: Eq> Eq for Hashed<K> {}

impl<K> Hash for Hashed<K> {
    #[inline]
    fn hash<H: Hasher>(&self, state: &mut H) {
        state.write_u64(self.hash);
    }
}

/// The hasher builder of the layer's maps, whose keys are [`Hashed`]:
/// its hasher's result is the last `u64` written.
#[derive(Clone, Copy, Debug, Default)]
struct PassBuild;

impl BuildHasher for PassBuild {
    type Hasher = PassHasher;

    #[inline]
    fn build_hasher(&self) -> PassHasher {
        PassHasher(0)
    }
}

/// Returns the last `u64` written. `Hashed` writes nothing else; other
/// bytes are folded in so that any key still hashes deterministically.
#[derive(Clone, Copy, Debug)]
struct PassHasher(u64);

impl Hasher for PassHasher {
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = self.0.rotate_left(8) ^ u64::from(b);
        }
    }

    #[inline]
    fn write_u64(&mut self, v: u64) {
        self.0 = v;
    }

    #[inline]
    fn finish(&self) -> u64 {
        self.0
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
///
/// A request hashes its key once, with `S`; the hash is kept with the
/// key and every map operation of the frame (the frame's index, the
/// lookup among the held rasters, the insertion into the new map, the
/// retirees' test) uses it, so the maps iterate as maps keyed by `K`
/// with hasher `S` would for the same insertions and capacities.
pub struct Layer<K, V = (), S = WordBuild> {
    /// The rasters held: those of the last frame committed.
    held: HashMap<Hashed<K>, (RasterId, V), PassBuild>,
    /// The frame's distinct keys, to their wants.
    index: HashMap<Hashed<K>, u32, PassBuild>,
    /// The frame's wants in request order: each key and its source.
    wants: Vec<(Hashed<K>, Source<V>)>,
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
    /// Hashes each requested key, once per request.
    hasher: S,
}

#[allow(clippy::new_without_default, clippy::len_without_is_empty)]
impl<K: Copy + Eq + Hash, V: Copy, S: BuildHasher + Default> Layer<K, V, S> {
    /// An empty layer. It allocates nothing.
    pub fn new() -> Self {
        Self {
            held: HashMap::with_hasher(PassBuild),
            index: HashMap::with_hasher(PassBuild),
            wants: Vec::new(),
            misses: Vec::new(),
            miss_values: Vec::new(),
            retirees: Vec::new(),
            issued: TimelineValue::default(),
            preparer: Preparer::new(),
            hasher: S::default(),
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
        let key = Hashed {
            hash: self.hasher.hash_one(key),
            key,
        };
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
        let mut kept: HashMap<Hashed<K>, (RasterId, V), PassBuild> =
            HashMap::with_capacity_and_hasher(self.wants.len(), PassBuild);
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
    //! Mutations, run and restored (D-19): `index` reading
    //! `self.rasters[0]` for every want: caught by
    //! `each_want_indexes_its_raster_and_value`. `PassHasher::finish`
    //! returning `self.0.rotate_left(1)`: caught by
    //! `hashed_maps_iterate_as_plain_maps`. `commit` inserting with the
    //! key hashed again by `S`: caught by
    //! `the_hasher_runs_once_per_request`. `Hashed`'s `Hash`
    //! also writing a byte: caught by
    //! `hashed_maps_iterate_as_plain_maps`. `Hashed`'s `eq` comparing
    //! only the hashes: caught by
    //! `colliding_hashes_behave_as_distinct_ones`. The retirees' filter
    //! keeping the requested keys instead of the others: caught by
    //! `colliding_hashes_behave_as_distinct_ones`.

    use std::collections::HashMap;
    use std::hash::BuildHasher;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use spinext_core::{
        Error, Fill, FillRule, Frame, Path, PreparedFill, RasterId, RasterValue, Renderer, Target,
        TileSize, Transform, prepare,
    };

    use super::{Hashed, Layer, PassBuild};
    use crate::{WordBuild, WordHasher};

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

    /// A key of the demo's size, 72 bytes, from a seeded generator.
    fn key72(state: &mut u64) -> [u64; 9] {
        let mut k = [0u64; 9];
        for w in &mut k {
            *state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            *w = *state >> 11;
        }
        k
    }

    /// Maps keyed by `Hashed` (hash by `WordBuild`, passed through)
    /// iterate in the same order as plain `HashMap<K, _, WordBuild>`
    /// built by the same insertions: from a capacity given up front, as
    /// `commit` builds the held map, and from empty, growing through
    /// every resize, as the frame's index does. Sizes below and across
    /// the small-table bucket counts and several growths.
    #[test]
    fn hashed_maps_iterate_as_plain_maps() {
        for (seed, n) in [0, 1, 2, 3, 4, 7, 8, 14, 15, 16, 29, 100, 1000, 5000]
            .into_iter()
            .enumerate()
        {
            let mut state = seed as u64 + 1;
            let keys: Vec<[u64; 9]> = (0..n).map(|_| key72(&mut state)).collect();
            for sized in [true, false] {
                let cap = if sized { n } else { 0 };
                let mut plain: HashMap<[u64; 9], usize, WordBuild> =
                    HashMap::with_capacity_and_hasher(cap, WordBuild);
                let mut hashed: HashMap<Hashed<[u64; 9]>, usize, PassBuild> =
                    HashMap::with_capacity_and_hasher(cap, PassBuild);
                for (i, &key) in keys.iter().enumerate() {
                    plain.insert(key, i);
                    let hash = WordBuild.hash_one(key);
                    hashed.insert(Hashed { hash, key }, i);
                }
                let a: Vec<usize> = plain.values().copied().collect();
                let b: Vec<usize> = hashed.values().copied().collect();
                assert_eq!(a, b, "{n} keys, sized {sized}");
                let a: Vec<usize> = plain.into_values().collect();
                let b: Vec<usize> = hashed.into_values().collect();
                assert_eq!(a, b, "{n} keys, sized {sized}, into_values");
            }
        }
    }

    /// Hashers built by `Counting`; only one test uses it.
    static HASHERS: AtomicUsize = AtomicUsize::new(0);

    /// `WordBuild`, counting the hashers it builds.
    #[derive(Clone, Copy, Default)]
    struct Counting;

    impl BuildHasher for Counting {
        type Hasher = WordHasher;

        fn build_hasher(&self) -> WordHasher {
            HASHERS.fetch_add(1, Ordering::Relaxed);
            WordBuild.build_hasher()
        }
    }

    fn hashers() -> usize {
        HASHERS.load(Ordering::Relaxed)
    }

    /// The layer's hasher runs once per request and nowhere else: not
    /// in the index's growth, the held lookup, the new map's insertion
    /// nor the retirees' test. Frame 1 misses 1000 distinct keys (the
    /// index grows from empty); frame 2 requests 500 of them (hits),
    /// 200 new keys (misses), 300 of these 700 again, and retires 500.
    #[test]
    fn the_hasher_runs_once_per_request() {
        let mut r = Ids(0);
        let mut layer: Layer<u32, (), Counting> = Layer::new();
        let make = |_: &mut _| Ok::<_, ()>((fill(), ()));

        let before = hashers();
        for k in 0..1000 {
            layer.request(k, make).unwrap();
        }
        let c = layer.commit(&mut r).unwrap();
        assert_eq!((c.prepared, layer.len()), (1000, 1000));
        assert_eq!(hashers() - before, 1000, "frame 1");

        let before = hashers();
        for k in 500..1200 {
            layer.request(k, make).unwrap();
        }
        for k in 0..300 {
            layer.request(900 + k, make).unwrap();
        }
        assert_eq!(hashers() - before, 1000, "frame 2's requests");
        let c = layer.commit(&mut r).unwrap();
        assert_eq!((c.prepared, layer.len()), (200, 700));
        assert_eq!(layer.take_retired().len(), 500);
        assert_eq!(hashers() - before, 1000, "frame 2 with its commit");
    }

    /// A hasher builder that gives every key the same hash.
    #[derive(Clone, Copy, Default)]
    struct Constant;

    /// Hashes everything to 7.
    struct ConstantHasher;

    impl std::hash::Hasher for ConstantHasher {
        fn write(&mut self, _: &[u8]) {}

        fn finish(&self) -> u64 {
            7
        }
    }

    impl BuildHasher for Constant {
        type Hasher = ConstantHasher;

        fn build_hasher(&self) -> ConstantHasher {
            ConstantHasher
        }
    }

    /// One frame's requests on a layer: each want, then how many times
    /// `make` ran, the committed rasters, and the retirees sorted (their
    /// order is the held map's iteration order, which follows the
    /// hashes, so only the set is compared).
    type FrameResult = (Vec<super::Want>, usize, Vec<(RasterId, u32)>, Vec<RasterId>);

    fn run_frame<S: BuildHasher + Default>(
        layer: &mut Layer<u32, u32, S>,
        r: &mut Ids,
        keys: &[u32],
        frame: u32,
    ) -> FrameResult {
        let mut made = 0;
        let mut wants = Vec::new();
        for &k in keys {
            let w = layer
                .request(k, |_| {
                    made += 1;
                    Ok::<_, ()>((fill(), k * 100 + frame))
                })
                .unwrap();
            wants.push(w);
        }
        let c = layer.commit(r).unwrap();
        let mut retired = layer.take_retired();
        retired.sort();
        (wants, made, c.rasters, retired)
    }

    /// With every key hashed alike, the layer behaves as with
    /// `WordBuild` (the oracle: the same layer, default hasher) over a
    /// seeded sequence of frames: the same wants (distinct keys distinct,
    /// a repeat the same want), the same `make` calls (none for a held
    /// key, one for a key that only collides with a held one), the same
    /// rasters and values, the same set of retirees. Each frame's wants
    /// are also checked against the frame's distinct keys directly.
    #[test]
    fn colliding_hashes_behave_as_distinct_ones() {
        let mut state = 0x5eed_u64;
        let mut next = |m: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % m
        };
        let (mut ra, mut rb) = (Ids(0), Ids(0));
        let mut colliding: Layer<u32, u32, Constant> = Layer::new();
        let mut oracle: Layer<u32, u32, WordBuild> = Layer::new();
        let mut held = std::collections::BTreeSet::new();
        for frame in 0..12 {
            let n = next(30) as usize;
            let keys: Vec<u32> = (0..n).map(|_| next(24) as u32).collect();
            let a = run_frame(&mut colliding, &mut ra, &keys, frame);
            let b = run_frame(&mut oracle, &mut rb, &keys, frame);
            assert_eq!(a, b, "frame {frame}, keys {keys:?}");

            let distinct: std::collections::BTreeSet<u32> = keys.iter().copied().collect();
            let misses = distinct.difference(&held).count();
            assert_eq!(a.1, misses, "frame {frame}: make calls");
            for (i, &ki) in keys.iter().enumerate() {
                for (j, &kj) in keys.iter().enumerate() {
                    assert_eq!(ki == kj, a.0[i] == a.0[j], "frame {frame}: wants {i}, {j}");
                }
            }
            assert_eq!(
                a.3.len(),
                held.difference(&distinct).count(),
                "frame {frame}"
            );
            assert_eq!(colliding.len(), distinct.len());
            held = distinct;
        }
    }
}
