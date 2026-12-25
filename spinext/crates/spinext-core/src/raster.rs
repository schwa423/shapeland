// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The canonical raster value (R29, R30).

use alloc::collections::BTreeMap;
use alloc::collections::btree_map::Entry;
use core::ops::{Add, AddAssign};

/// R29, R30: the raster value of a raster in canonical form. It maps pixel
/// (i, j) of the raster's grid to (cover, area), the sums of all
/// contributions to that pixel, and omits pixels whose sum is (0, 0).
///
/// Two values are equal (`==`) iff they agree on every pixel, however the
/// contributions were stored or ordered (P1). Sums are kept in i64 so that
/// adding contributions in any order cannot overflow; within R7's limits
/// every final sum fits in i32 (R8).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct RasterValue {
    /// Keyed by (j, i) so that iteration is row-major.
    entries: BTreeMap<(i32, i32), (i64, i64)>,
}

impl RasterValue {
    /// The all-zero value (R22: an empty raster).
    pub const fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
        }
    }

    /// Adds a contribution (cover, area) to pixel (i, j) (R27). Entries
    /// that sum to (0, 0) are removed.
    pub fn add(&mut self, i: i32, j: i32, cover: i64, area: i64) {
        if cover == 0 && area == 0 {
            return;
        }
        match self.entries.entry((j, i)) {
            Entry::Vacant(e) => {
                e.insert((cover, area));
            }
            Entry::Occupied(mut e) => {
                let (c, a) = e.get_mut();
                *c += cover;
                *a += area;
                if *c == 0 && *a == 0 {
                    e.remove();
                }
            }
        }
    }

    /// The value of pixel (i, j): (0, 0) where nothing contributes.
    pub fn get(&self, i: i32, j: i32) -> (i64, i64) {
        self.entries.get(&(j, i)).copied().unwrap_or((0, 0))
    }

    /// The number of pixels with a nonzero value.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when every pixel is (0, 0).
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The nonzero pixels as (i, j, cover, area), in row-major order:
    /// ascending j, then ascending i.
    pub fn iter(&self) -> impl Iterator<Item = (i32, i32, i64, i64)> + '_ {
        self.entries
            .iter()
            .map(|(&(j, i), &(cover, area))| (i, j, cover, area))
    }

    /// P2: the value moved by whole pixels, new(i + dx, j + dy) =
    /// old(i, j).
    ///
    /// Precondition: the inputs are within R7, that is every pixel index
    /// is that of a vertex within [`crate::limits::MAX_PREPARED_COORDINATE`]
    /// and the offset small enough that every moved index is too, so the
    /// arithmetic cannot overflow. The caller is responsible; the result is
    /// not checked (it overflows outside that range: a panic in debug
    /// builds, a wrapped value in release builds).
    pub fn translated(&self, dx: i32, dy: i32) -> Self {
        Self {
            entries: self
                .entries
                .iter()
                .map(|(&(j, i), &v)| ((j + dy, i + dx), v))
                .collect(),
        }
    }
}

/// Builds a value from contributions (i, j, cover, area) in any order.
impl FromIterator<(i32, i32, i64, i64)> for RasterValue {
    fn from_iter<T: IntoIterator<Item = (i32, i32, i64, i64)>>(iter: T) -> Self {
        let mut value = Self::new();
        value.extend(iter);
        value
    }
}

impl Extend<(i32, i32, i64, i64)> for RasterValue {
    fn extend<T: IntoIterator<Item = (i32, i32, i64, i64)>>(&mut self, iter: T) {
        for (i, j, cover, area) in iter {
            self.add(i, j, cover, area);
        }
    }
}

/// P4: the pixelwise sum.
impl AddAssign<&RasterValue> for RasterValue {
    fn add_assign(&mut self, other: &RasterValue) {
        self.extend(other.iter());
    }
}

/// P4: the pixelwise sum.
impl Add<&RasterValue> for &RasterValue {
    type Output = RasterValue;

    fn add(self, other: &RasterValue) -> RasterValue {
        let mut sum = self.clone();
        sum += other;
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;

    /// The contributions (R26) of SPEC.md example 9.2's band pieces, as
    /// (i, j, cover, area).
    fn example_9_2_pieces() -> Vec<(i32, i32, i64, i64)> {
        vec![
            (0, 0, 24, 1439),
            (1, 0, 0, 756),
            (2, 0, 0, 85),
            (2, 1, 26, 1554),
            (3, 1, 0, 856),
            (4, 1, 0, 138),
            (0, 1, -26, -832),
            (0, 0, -24, -768),
        ]
    }

    #[test]
    fn order_independent() {
        let pieces = example_9_2_pieces();
        let forward: RasterValue = pieces.iter().copied().collect();
        let backward: RasterValue = pieces.iter().rev().copied().collect();
        let mut shuffled_order = pieces.clone();
        shuffled_order.swap(0, 7);
        shuffled_order.swap(2, 5);
        let shuffled: RasterValue = shuffled_order.into_iter().collect();
        assert_eq!(forward, backward);
        assert_eq!(forward, shuffled);

        let expected: RasterValue = [
            (0, 0, 0, 671),
            (1, 0, 0, 756),
            (2, 0, 0, 85),
            (0, 1, -26, -832),
            (2, 1, 26, 1554),
            (3, 1, 0, 856),
            (4, 1, 0, 138),
        ]
        .into_iter()
        .collect();
        assert_eq!(forward, expected);
        assert_eq!(forward.len(), 7);
        assert_eq!(forward.get(0, 0), (0, 671));
        assert_eq!(forward.get(5, 5), (0, 0));
    }

    #[test]
    fn iteration_is_row_major() {
        let v: RasterValue = [(5, 1, 1, 0), (-3, 2, 1, 0), (2, 1, 1, 0), (9, -4, 1, 0)]
            .into_iter()
            .collect();
        let order: Vec<(i32, i32)> = v.iter().map(|(i, j, _, _)| (i, j)).collect();
        assert_eq!(order, vec![(9, -4), (2, 1), (5, 1), (-3, 2)]);
    }

    #[test]
    fn cancelling_entries_are_omitted() {
        let v: RasterValue = [(1, 1, 32, 0), (3, 1, 32, 100), (1, 1, -32, 0)]
            .into_iter()
            .collect();
        assert_eq!(v.len(), 1);
        assert_eq!(v.get(1, 1), (0, 0));
        assert_eq!(v, [(3, 1, 32, 100)].into_iter().collect());

        // Cover cancels but area does not: the entry stays.
        let v: RasterValue = [(0, 0, 5, 10), (0, 0, -5, 3)].into_iter().collect();
        assert_eq!(v.iter().collect::<Vec<_>>(), vec![(0, 0, 0, 13)]);

        // Zero contributions add nothing.
        let v: RasterValue = [(4, 4, 0, 0)].into_iter().collect();
        assert!(v.is_empty());
        assert_eq!(v, RasterValue::new());
    }

    #[test]
    fn translation() {
        let v: RasterValue = example_9_2_pieces().into_iter().collect();
        let moved = v.translated(3, -7);
        assert_eq!(moved.len(), v.len());
        for (i, j, c, a) in v.iter() {
            assert_eq!(moved.get(i + 3, j - 7), (c, a));
        }
        let moved_pieces: RasterValue = example_9_2_pieces()
            .into_iter()
            .map(|(i, j, c, a)| (i + 3, j - 7, c, a))
            .collect();
        assert_eq!(moved, moved_pieces);
        assert_eq!(moved.translated(-3, 7), v);
        assert_eq!(v.translated(0, 0), v);
    }

    #[test]
    fn sum() {
        // SPEC.md example 9.1's two edges, added as separate values.
        let left: RasterValue = [(1, 1, -32, 0)].into_iter().collect();
        let right: RasterValue = [(3, 1, 32, 0)].into_iter().collect();
        let whole: RasterValue = [(3, 1, 32, 0), (1, 1, -32, 0)].into_iter().collect();
        assert_eq!(&left + &right, whole);
        assert_eq!(&right + &left, whole);

        // A shared edge traversed both ways cancels (P4).
        let edge: RasterValue = [(2, 0, 32, 512), (2, 1, 32, 512)].into_iter().collect();
        let reversed: RasterValue = [(2, 0, -32, -512), (2, 1, -32, -512)].into_iter().collect();
        let mut a = &left + &edge;
        a += &reversed;
        assert_eq!(a, left);
    }
}
