// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The layer's flat map and each held flat's n, hashed.

use std::collections::HashMap;

use spinext_core::flat::FlatFigures;
use spinext_core::flat_renderer::FlatId;

use crate::WordBuild;

/// The flat paths a layer holds, keyed by (path, the level's bits), each
/// with its handle and figures; and each held handle's n. Both maps are
/// hashed, so a lookup is O(1) expected. The map's order is that of its
/// keys, ascending: [`FlatTable::take_in_order`], its one reader, sorts
/// them.
pub(crate) struct FlatTable {
    /// The flats held: (path, level bits) to handle and figures.
    map: HashMap<(u64, u64), (FlatId, FlatFigures), WordBuild>,
    /// Each held handle's n.
    segments: HashMap<FlatId, u32, WordBuild>,
    /// The ordered maps these replace, given every operation too; each
    /// result is compared with theirs.
    #[cfg(test)]
    reference: reference::Trees,
}

impl FlatTable {
    /// An empty table. It allocates nothing.
    pub(crate) fn new() -> Self {
        Self {
            map: HashMap::with_hasher(WordBuild),
            segments: HashMap::with_hasher(WordBuild),
            #[cfg(test)]
            reference: reference::Trees::default(),
        }
    }

    /// The handle and figures held for `path` at the level `level_bits`.
    #[inline]
    pub(crate) fn get(&self, path: u64, level_bits: u64) -> Option<(FlatId, FlatFigures)> {
        let got = self.map.get(&(path, level_bits)).copied();
        #[cfg(test)]
        assert_eq!(got, self.reference.get(path, level_bits), "get");
        got
    }

    /// The n of the held handle `id`.
    #[inline]
    pub(crate) fn segments(&self, id: FlatId) -> Option<u32> {
        let got = self.segments.get(&id).copied();
        #[cfg(test)]
        assert_eq!(got, self.reference.segments(id), "segments");
        got
    }

    /// The flats held.
    pub(crate) fn len(&self) -> usize {
        #[cfg(test)]
        assert_eq!(self.map.len(), self.reference.len(), "len");
        self.map.len()
    }

    /// Room for `n` more flats without a rehash.
    pub(crate) fn reserve(&mut self, n: usize) {
        self.map.reserve(n);
        self.segments.reserve(n);
    }

    /// Holds `id` with `figures` for `path` at the level `level_bits`, and
    /// its n, each replacing what its map held under the same key.
    pub(crate) fn insert(&mut self, path: u64, level_bits: u64, id: FlatId, figures: FlatFigures) {
        self.map.insert((path, level_bits), (id, figures));
        self.segments.insert(id, figures.segments);
        #[cfg(test)]
        self.reference.insert(path, level_bits, id, figures);
    }

    /// Empties both maps, returning the handles held in the map's order
    /// (by key, ascending). Both keep their capacity.
    pub(crate) fn take_in_order(&mut self) -> Vec<FlatId> {
        let mut held: Vec<((u64, u64), FlatId)> =
            self.map.drain().map(|(key, (id, _))| (key, id)).collect();
        // Keys are distinct, so an unstable sort gives the one order.
        held.sort_unstable_by_key(|&(key, _)| key);
        self.segments.clear();
        let out: Vec<FlatId> = held.into_iter().map(|(_, id)| id).collect();
        #[cfg(test)]
        assert_eq!(out, self.reference.take_in_order(), "take_in_order");
        out
    }

    /// Empties both maps.
    pub(crate) fn clear(&mut self) {
        self.map.clear();
        self.segments.clear();
        #[cfg(test)]
        self.reference.clear();
    }

    /// The handles held in the map's order, the table unchanged: the
    /// tests' reference sum reads them.
    #[cfg(test)]
    pub(crate) fn ids_in_order(&self) -> Vec<FlatId> {
        let mut held: Vec<((u64, u64), FlatId)> =
            self.map.iter().map(|(&key, &(id, _))| (key, id)).collect();
        held.sort_unstable_by_key(|&(key, _)| key);
        held.into_iter().map(|(_, id)| id).collect()
    }

    /// Every lookup of both maps against the reference's, both ways:
    /// each key and each handle either holds, with equal values.
    #[cfg(test)]
    pub(crate) fn check(&self) {
        let (map, segments) = self.reference.maps();
        assert_eq!(self.map.len(), map.len(), "the map's size");
        for (&(path, level), &held) in map {
            assert_eq!(self.get(path, level), Some(held), "the map at {path}");
        }
        assert_eq!(self.segments.len(), segments.len(), "the segments' size");
        for (&id, &n) in segments {
            assert_eq!(self.segments(id), Some(n), "the n of {id:?}");
        }
    }
}

#[cfg(test)]
mod reference {
    //! The ordered maps the hashed ones replace, with the operations the
    //! layer made on them.

    use std::collections::BTreeMap;

    use spinext_core::flat::FlatFigures;
    use spinext_core::flat_renderer::FlatId;

    type Map = BTreeMap<(u64, u64), (FlatId, FlatFigures)>;

    #[derive(Default)]
    pub(super) struct Trees {
        map: Map,
        segments: BTreeMap<FlatId, u32>,
    }

    impl Trees {
        pub(super) fn get(&self, path: u64, level_bits: u64) -> Option<(FlatId, FlatFigures)> {
            self.map.get(&(path, level_bits)).copied()
        }

        pub(super) fn segments(&self, id: FlatId) -> Option<u32> {
            self.segments.get(&id).copied()
        }

        pub(super) fn len(&self) -> usize {
            self.map.len()
        }

        pub(super) fn insert(
            &mut self,
            path: u64,
            level_bits: u64,
            id: FlatId,
            figures: FlatFigures,
        ) {
            self.map.insert((path, level_bits), (id, figures));
            self.segments.insert(id, figures.segments);
        }

        pub(super) fn take_in_order(&mut self) -> Vec<FlatId> {
            let out = std::mem::take(&mut self.map)
                .into_values()
                .map(|(id, _)| id)
                .collect();
            self.segments.clear();
            out
        }

        pub(super) fn clear(&mut self) {
            self.map.clear();
            self.segments.clear();
        }

        pub(super) fn maps(&self) -> (&Map, &BTreeMap<FlatId, u32>) {
            (&self.map, &self.segments)
        }
    }
}
