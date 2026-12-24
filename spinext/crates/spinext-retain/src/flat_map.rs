// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The flat paths a layer holds, at one level (design/017) or for every
//! level (design/027), searched for in the order they were last asked for.
//!
//! Frames ask for much the same paths in much the same order. So each
//! entry names the one asked for after it last time, and a request tries
//! that entry, then the one it found last (a path asked for twice in a
//! row), before it searches the tree. A path asked for again later in the
//! frame, with other paths between and another after it, is followed by a
//! search each time. Entries lie in the order they were inserted, a
//! frame's uploads in request order, so that asking for them in that
//! order reads memory forward.
//!
//! The entries are one vector, so an insertion past its capacity moves
//! them all: a frame that uploads a few paths after one that uploaded
//! very many may copy those (about 150 bytes each) once.

use std::collections::{BTreeMap, btree_map};
use std::mem;

use spinext_core::flat::FlatFigures;
use spinext_core::flat_renderer::FlatId;

/// The key of a flat held at a level: (path, the level's bits).
pub(crate) type FlatKey = (u64, u64);

/// A held flat path.
struct Entry<K> {
    key: K,
    held: (FlatId, FlatFigures),
    /// The position of the entry found after this one the last time this
    /// one was found; until then, the position after this one's. It may
    /// be past the last entry.
    next: u32,
}

/// A map from a key to a held flat path. Entries leave all together or by
/// [`FlatMap::retain`], and a position is its entry's until then.
pub(crate) struct FlatMap<K = FlatKey> {
    /// Each key's position in `entries`, in key order: the order the
    /// flats are listed in.
    index: BTreeMap<K, u32>,
    /// The entries, in insertion order.
    entries: Vec<Entry<K>>,
    /// The position of the entry found last.
    last: Option<usize>,
    /// Searches of `index` made by [`FlatMap::find`].
    #[cfg(test)]
    pub(crate) searches: usize,
}

impl<K> Default for FlatMap<K> {
    fn default() -> Self {
        Self {
            index: BTreeMap::new(),
            entries: Vec::new(),
            last: None,
            #[cfg(test)]
            searches: 0,
        }
    }
}

impl<K: Copy + Ord> FlatMap<K> {
    /// The flat path held for `key`: the entry expected after the one
    /// found last if it is `key`'s, else the one found last if it is, else
    /// by a search, which corrects what is expected next time.
    pub(crate) fn find(&mut self, key: K) -> Option<(FlatId, FlatFigures)> {
        if let Some(last) = self.last {
            let at = self.entries[last].next as usize;
            if let Some(entry) = self.entries.get(at)
                && entry.key == key
            {
                self.last = Some(at);
                return Some(entry.held);
            }
            let entry = &self.entries[last];
            if entry.key == key {
                return Some(entry.held);
            }
        }
        #[cfg(test)]
        {
            self.searches += 1;
        }
        let at = *self.index.get(&key)?;
        if let Some(last) = self.last {
            self.entries[last].next = at;
        }
        self.last = Some(at as usize);
        Some(self.entries[at as usize].held)
    }

    /// Makes room for `n` more entries.
    pub(crate) fn reserve(&mut self, n: usize) {
        self.entries.reserve(n);
    }

    /// Holds `held` for `key`, in place of what was held for it.
    pub(crate) fn insert(&mut self, key: K, held: (FlatId, FlatFigures)) {
        match self.index.entry(key) {
            btree_map::Entry::Occupied(e) => self.entries[*e.get() as usize].held = held,
            btree_map::Entry::Vacant(e) => {
                let at = u32::try_from(self.entries.len()).expect("fewer than 2³² flats held");
                e.insert(at);
                self.entries.push(Entry {
                    key,
                    held,
                    next: at.saturating_add(1),
                });
            }
        }
    }

    /// The number of flats held.
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// The flats' handles, in key order.
    pub(crate) fn into_ids(self) -> impl Iterator<Item = FlatId> {
        let entries = self.entries;
        self.index
            .into_values()
            .map(move |at| entries[at as usize].held.0)
    }

    /// Keeps the flats that `keep`, called in key order, says to. Those
    /// kept stay in insertion order, each followed by the entry it was, if
    /// that is kept too.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(FlatId) -> bool) {
        const GONE: u32 = u32::MAX;
        let mut moved = vec![GONE; self.entries.len()];
        for &at in self.index.values() {
            if keep(self.entries[at as usize].held.0) {
                moved[at as usize] = 0;
            }
        }
        for (len, at) in (0..).zip(moved.iter_mut().filter(|at| **at != GONE)) {
            *at = len;
        }
        self.index.retain(|_, at| {
            *at = moved[*at as usize];
            *at != GONE
        });
        let old = mem::take(&mut self.entries).into_iter().zip(&moved);
        self.entries = old
            .filter(|&(_, &at)| at != GONE)
            .map(|(entry, &at)| {
                let next = moved.get(entry.next as usize).filter(|&&next| next != GONE);
                Entry {
                    next: next.copied().unwrap_or(at + 1),
                    ..entry
                }
            })
            .collect();
        self.last = None;
    }

    /// Empties the map.
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    /// The keys, in order.
    pub(crate) fn keys(&self) -> impl Iterator<Item = &K> {
        self.index.keys()
    }

    /// The flats, in key order.
    #[cfg(test)]
    pub(crate) fn values(&self) -> impl Iterator<Item = &(FlatId, FlatFigures)> {
        self.index
            .values()
            .map(|&at| &self.entries[at as usize].held)
    }
}

#[cfg(test)]
impl<K: Copy + Ord> FromIterator<(K, (FlatId, FlatFigures))> for FlatMap<K> {
    fn from_iter<I: IntoIterator<Item = (K, (FlatId, FlatFigures))>>(flats: I) -> Self {
        let mut map = Self::default();
        for (key, held) in flats {
            map.insert(key, held);
        }
        map
    }
}

#[cfg(test)]
mod tests {
    use std::mem;

    use spinext_core::FillRule;

    use super::*;

    /// Figures told apart by `n`.
    fn figures(n: u32) -> FlatFigures {
        FlatFigures {
            rule: FillRule::NonZero,
            level: 1.0,
            bbox: [0.0; 4],
            origin: [0.0; 2],
            half_extent: 0.0,
            exp: 0,
            q_max: [0; 2],
            empty: false,
            segments: n,
            subpaths: 1,
            stored_box: [0; 4],
            lx: u64::from(n),
            ly: 0,
        }
    }

    /// A small LCG.
    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (self.0 >> 33) as usize % n
        }

        fn shuffle(&mut self, v: &mut [u64]) {
            for i in (1..v.len()).rev() {
                v.swap(i, self.below(i + 1));
            }
        }
    }

    /// Against a plain ordered map: frames that ask in a remembered
    /// order, changed a little or shuffled whole, some keys twice, some
    /// not held or of another level; insertions, some of a key already
    /// held; two maps swapped; one emptied or taken. Every answer, the
    /// count, the keys and the values agree at every step.
    #[test]
    fn answers_as_a_plain_map() {
        type Model = BTreeMap<FlatKey, (FlatId, FlatFigures)>;
        const LEVEL: u64 = 7;
        let mut unsearched = 0usize;
        for seed in 0..60u64 {
            let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
            let (mut map, mut model) = (FlatMap::default(), Model::new());
            let (mut other, mut other_model) = (FlatMap::default(), Model::new());
            let mut order: Vec<u64> = (0..40).collect();
            rng.shuffle(&mut order);
            let mut issued = 0u32;
            for step in 0..80 {
                let what = format!("seed {seed} step {step}");
                match rng.below(24) {
                    0 => rng.shuffle(&mut order),
                    1..=3 => {
                        let (i, j) = (rng.below(order.len()), rng.below(order.len()));
                        order.swap(i, j);
                    }
                    4 => {
                        mem::swap(&mut map, &mut other);
                        mem::swap(&mut model, &mut other_model);
                    }
                    5 => {
                        let ids: Vec<FlatId> = mem::take(&mut map).into_ids().collect();
                        let want: Vec<FlatId> =
                            mem::take(&mut model).into_values().map(|v| v.0).collect();
                        assert_eq!(ids, want, "{what}: taken");
                    }
                    6 => {
                        map.clear();
                        model.clear();
                    }
                    _ => {}
                }
                let before = map.searches;
                let mut asked = 0;
                let mut missing = Vec::new();
                for &path in &order {
                    if rng.below(8) == 0 {
                        continue;
                    }
                    for _ in 0..1 + usize::from(rng.below(12) == 0) {
                        let level = LEVEL + u64::from(rng.below(30) == 0);
                        let key = (path, level);
                        let got = map.find(key);
                        assert_eq!(got, model.get(&key).copied(), "{what}: {key:?}");
                        asked += 1;
                        if got.is_none() && level == LEVEL {
                            missing.push(key);
                        }
                    }
                }
                unsearched += asked - (map.searches - before);
                // What was missed is inserted after the frame, as a commit
                // does; now and then a held key too.
                if rng.below(6) == 0 {
                    missing.push((order[0], LEVEL));
                }
                map.reserve(missing.len());
                for key in missing {
                    if rng.below(5) == 0 {
                        continue;
                    }
                    let held = (FlatId(issued), figures(issued));
                    issued += 1;
                    map.insert(key, held);
                    model.insert(key, held);
                }
                assert_eq!(map.len(), model.len(), "{what}: the count");
                assert!(map.keys().eq(model.keys()), "{what}: the keys");
                assert!(map.values().eq(model.values()), "{what}: the values");
            }
        }
        assert!(
            unsearched > 1000,
            "{unsearched} requests answered without a search"
        );
    }

    /// The searches made: none for a frame that asks in the last frame's
    /// order, whatever the order of the keys, and after a change of order
    /// only where it changed.
    #[test]
    fn a_repeated_order_is_not_searched() {
        const N: u64 = 100;
        let mut map = FlatMap::default();
        // The upload order, which is not the keys' order.
        let mut order: Vec<u64> = (0..N).map(|k| k * 37 % N).collect();
        for (i, &path) in order.iter().enumerate() {
            let i = i as u32;
            map.insert((path, 1), (FlatId(i), figures(i)));
        }
        let mut frame = |order: &[u64]| {
            let before = map.searches;
            for &path in order {
                assert!(map.find((path, 1)).is_some(), "path {path} is held");
            }
            map.searches - before
        };
        // The first request of all has no request before it, and the
        // second frame's first is the first to follow the last entry.
        assert_eq!(frame(&order), 1);
        assert_eq!(frame(&order), 1);
        assert_eq!(frame(&order), 0);
        // One path moved: searched for where it left, where it went and
        // after it, once.
        let moved = order.remove(20);
        order.insert(60, moved);
        assert_eq!(frame(&order), 3);
        assert_eq!(frame(&order), 0);
        // One path no longer asked for: one search, at the gap.
        order.remove(40);
        assert_eq!(frame(&order), 1);
        assert_eq!(frame(&order), 0);
    }

    /// `retain` asks in key order, keeps what it is told to, and leaves the
    /// order asked in: a frame of the kept paths searches for its first
    /// one alone, as does the next, where it follows the last one kept.
    #[test]
    fn retain_keeps_the_rest_and_their_order() {
        const N: u64 = 100;
        let order: Vec<u64> = (0..N).map(|k| k * 37 % N).collect();
        let held = |path: u64| (FlatId(path as u32), figures(path as u32));
        let mut map: FlatMap<u64> = order.iter().map(|&path| (path, held(path))).collect();
        for &path in &order {
            map.find(path);
        }
        let gone = |path: u64| [order[0], order[50], order[N as usize - 1]].contains(&path);
        let mut asked = Vec::new();
        map.retain(|id| {
            asked.push(u64::from(id.0));
            !gone(u64::from(id.0))
        });
        assert!(asked.into_iter().eq(0..N), "asked in key order");
        assert_eq!(map.len(), N as usize - 3);
        assert!(map.keys().copied().eq((0..N).filter(|&path| !gone(path))));
        for want in [1, 1, 0] {
            let before = map.searches;
            for &path in &order {
                if !gone(path) {
                    assert_eq!(map.find(path), Some(held(path)), "path {path}");
                }
            }
            assert_eq!(map.searches - before, want);
        }
        assert_eq!(map.find(order[50]), None);
        map.retain(|_| false);
        assert_eq!((map.len(), map.keys().count()), (0, 0));
    }

    /// The searches made for paths asked for more than once a frame: none
    /// for repeats in a row; one after each asking of a path that is
    /// followed by another path each time.
    #[test]
    fn repeats_in_a_row_are_not_searched() {
        let mut map = FlatMap::default();
        for i in 0..4u32 {
            map.insert((u64::from(i), 1), (FlatId(i), figures(i)));
        }
        let mut frame = |order: &[u64]| {
            let before = map.searches;
            for &path in order {
                let (id, _) = map.find((path, 1)).expect("a held path");
                assert_eq!(u64::from(id.0), path);
            }
            map.searches - before
        };
        // The first request of all, then the first after the last entry.
        let twice = [0, 0, 1, 1, 2, 2, 2, 3, 3];
        assert_eq!(frame(&twice), 1);
        assert_eq!(frame(&twice), 1);
        assert_eq!(frame(&twice), 0);
        assert_eq!(frame(&twice), 0);
        // Path 0 is followed by 1, by 2 and by 3.
        let apart = [0, 1, 0, 2, 0, 3];
        frame(&apart);
        assert_eq!(frame(&apart), 3);
        assert_eq!(frame(&apart), 3);
    }
}
