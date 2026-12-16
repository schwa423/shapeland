// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Bands (design/006, "Capacity, overflow and bands"): when a frame's
//! keys exceed one pass's capacity, its damaged tiles are rendered as
//! several passes, each over a rectangle of tiles whose keys fit.
//!
//! [`bands`] chooses them from the per-tile-row key counts that an
//! overflowed pass wrote, and both [`crate::model::ModelRenderer`] and
//! the Metal renderer use it. [`Damage::band`] restricts a frame's damage
//! to one band, so that a pass over it places, sorts and composites only
//! that band's tiles.

use spinext_core::layout::{TILE, damage_bit};

use super::place::Damage;

/// A rectangle of tiles: columns [`tx0`, `tx1`) of rows [`ty0`, `ty1`).
///
/// [`tx0`]: Band::tx0
/// [`tx1`]: Band::tx1
/// [`ty0`]: Band::ty0
/// [`ty1`]: Band::ty1
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band {
    /// The leftmost tile column, inclusive.
    pub tx0: u32,
    /// The top tile row, inclusive.
    pub ty0: u32,
    /// The right tile column, exclusive.
    pub tx1: u32,
    /// The bottom tile row, exclusive.
    pub ty1: u32,
}

impl Band {
    /// D_T's box.
    pub fn of(damage: &Damage) -> Self {
        Self {
            tx0: damage.tx0,
            ty0: damage.ty0,
            tx1: damage.tx1,
            ty1: damage.ty1,
        }
    }

    /// Its width in tiles.
    pub fn width(&self) -> u32 {
        self.tx1 - self.tx0
    }

    /// Its height in tiles.
    pub fn height(&self) -> u32 {
        self.ty1 - self.ty0
    }

    /// Whether tile (`tx`, `ty`) lies in it.
    pub fn contains(&self, tx: u32, ty: u32) -> bool {
        (self.tx0..self.tx1).contains(&tx) && (self.ty0..self.ty1).contains(&ty)
    }
}

impl Damage {
    /// The damaged tiles that lie in `band`, with the bounding box of
    /// those tiles as the box; empty (as `Damage::default()`) when there
    /// are none. Every tile keeps its place in row-major order, so a pass
    /// over the result gives each of its tiles the keys, in sorted order,
    /// that a pass over the whole damage gives it.
    pub fn band(&self, band: Band) -> Damage {
        let tile_of = |word: u32| {
            (
                TILE.field("tx").get(word.into()) as u32,
                TILE.field("ty").get(word.into()) as u32,
            )
        };
        let tiles: Vec<u32> = self
            .tiles
            .iter()
            .copied()
            .filter(|&w| {
                let (tx, ty) = tile_of(w);
                band.contains(tx, ty)
            })
            .collect();
        let Some(&first) = tiles.first() else {
            return Damage::default();
        };
        let (fx, fy) = tile_of(first);
        let mut d = Damage {
            tx0: fx,
            ty0: fy,
            tx1: fx + 1,
            ty1: fy + 1,
            ..Damage::default()
        };
        for &w in &tiles {
            let (tx, ty) = tile_of(w);
            d.tx0 = d.tx0.min(tx);
            d.ty0 = d.ty0.min(ty);
            d.tx1 = d.tx1.max(tx + 1);
            d.ty1 = d.ty1.max(ty + 1);
        }
        d.bitmask = vec![0; ((d.width() * d.height()) as usize).div_ceil(32)];
        for &w in &tiles {
            let (tx, ty) = tile_of(w);
            let (word, bit) = damage_bit(tx - d.tx0, ty - d.ty0, d.width());
            d.bitmask[word as usize] |= 1 << bit;
        }
        d.tiles = tiles;
        d
    }
}

/// Renders `whole` in bands whose keys fit `capacity`, and returns the
/// bands drawn, which together cover every tile of `whole` exactly once.
///
/// `row_counts` holds the keys of each tile row of `whole`, from its top,
/// as an overflowed pass over `whole` counted them. `pass` renders one
/// band at `capacity` and returns the band's true key count; a pass whose
/// count exceeds `capacity` has drawn nothing.
///
/// Consecutive rows are grouped greedily, from the top, while their keys
/// fit; such a band's count is known, so its pass draws it. A single row
/// whose keys exceed `capacity` is split into column halves, each
/// measured by its pass and split again while it overflows.
///
/// # Panics
///
/// If `row_counts` does not have one count per row of `whole`, if a pass
/// over grouped rows returns more keys than their counts say, or if a
/// single tile has more keys than `capacity`: the caller must give a
/// capacity of at least the most keys any one tile has.
pub fn bands(
    whole: Band,
    row_counts: &[u32],
    capacity: u32,
    mut pass: impl FnMut(Band) -> u32,
) -> Vec<Band> {
    assert_eq!(
        row_counts.len(),
        whole.height() as usize,
        "one key count per tile row of the band"
    );
    let mut drawn = Vec::new();
    let rows = row_counts.len();
    let mut r = 0;
    while r < rows {
        let row = Band {
            ty0: whole.ty0 + r as u32,
            ty1: whole.ty0 + r as u32 + 1,
            ..whole
        };
        if row_counts[r] > capacity {
            split_columns(row, capacity, &mut pass, &mut drawn);
            r += 1;
            continue;
        }
        let mut end = r;
        let mut sum = 0u64;
        while end < rows && sum + u64::from(row_counts[end]) <= u64::from(capacity) {
            sum += u64::from(row_counts[end]);
            end += 1;
        }
        let band = Band {
            ty1: whole.ty0 + end as u32,
            ..row
        };
        let total = pass(band);
        assert!(
            total <= capacity,
            "internal error: band {band:?} placed {total} keys, its rows' counts {sum}"
        );
        drawn.push(band);
        r = end;
    }
    drawn
}

/// Draws `band`, one tile row whose keys exceed `capacity`, as column
/// ranges: each half is passed, and split again while it overflows. The
/// depth is at most log₂ of the band's width.
fn split_columns(
    band: Band,
    capacity: u32,
    pass: &mut impl FnMut(Band) -> u32,
    drawn: &mut Vec<Band>,
) {
    assert!(
        band.width() > 1,
        "tile ({}, {}) has more keys than one pass's capacity of {capacity}",
        band.tx0,
        band.ty0
    );
    let mid = band.tx0 + band.width() / 2;
    for half in [Band { tx1: mid, ..band }, Band { tx0: mid, ..band }] {
        if pass(half) > capacity {
            split_columns(half, capacity, pass, drawn);
        } else {
            drawn.push(half);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Band, bands};

    /// Per-tile key counts of a `w` × `h` box whose top-left tile is
    /// (3, 5), from a fixed linear congruential sequence: mostly small,
    /// some rows heavy.
    fn grid(seed: u64, w: u32, h: u32) -> (Band, Vec<Vec<u32>>) {
        let mut s = seed;
        let mut next = || {
            s = s
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (s >> 33) as u32
        };
        let counts = (0..h)
            .map(|_| {
                let heavy = next() % 4 == 0;
                (0..w)
                    .map(|_| if heavy { next() % 40 } else { next() % 6 })
                    .collect()
            })
            .collect();
        let whole = Band {
            tx0: 3,
            ty0: 5,
            tx1: 3 + w,
            ty1: 5 + h,
        };
        (whole, counts)
    }

    /// The keys of `band` in `counts`, whose top-left tile is `whole`'s.
    fn keys(whole: Band, counts: &[Vec<u32>], band: Band) -> u32 {
        (band.ty0..band.ty1)
            .flat_map(|ty| (band.tx0..band.tx1).map(move |tx| (tx, ty)))
            .map(|(tx, ty)| counts[(ty - whole.ty0) as usize][(tx - whole.tx0) as usize])
            .sum()
    }

    /// Runs [`bands`] on `counts` with a pass that returns each band's
    /// keys, and returns the bands drawn and every band passed.
    fn run(whole: Band, counts: &[Vec<u32>], capacity: u32) -> (Vec<Band>, Vec<Band>) {
        let rows: Vec<u32> = counts.iter().map(|r| r.iter().sum()).collect();
        let mut passed = Vec::new();
        let drawn = bands(whole, &rows, capacity, |b| {
            passed.push(b);
            keys(whole, counts, b)
        });
        (drawn, passed)
    }

    /// The capacities tried on a grid: its largest tile, a little more,
    /// a heavy row's worth, and more than the whole.
    fn capacities(counts: &[Vec<u32>]) -> Vec<u32> {
        let largest = counts.iter().flatten().copied().max().unwrap_or(0).max(1);
        let total: u32 = counts.iter().flatten().sum();
        vec![largest, largest + 7, 3 * largest, 64, total.max(1)]
    }

    /// Bands cover every tile of the box exactly once, at several seeds,
    /// shapes and capacities, and only bands that fit are drawn.
    ///
    /// Mutation checked: dropping the last band (leaving the loop before
    /// passing a group of rows that reaches the bottom) leaves tiles
    /// uncovered and fails this test.
    #[test]
    fn bands_cover_every_tile_exactly_once() {
        for seed in 0..12u64 {
            let (w, h) = (1 + (seed as u32 * 7) % 13, 1 + (seed as u32 * 5) % 11);
            let (whole, counts) = grid(seed, w, h);
            for capacity in capacities(&counts) {
                let (drawn, _) = run(whole, &counts, capacity);
                let mut covered = vec![vec![0u32; w as usize]; h as usize];
                for b in &drawn {
                    assert!(
                        b.tx0 >= whole.tx0
                            && b.tx1 <= whole.tx1
                            && b.ty0 >= whole.ty0
                            && b.ty1 <= whole.ty1
                            && b.tx0 < b.tx1
                            && b.ty0 < b.ty1,
                        "seed {seed}, capacity {capacity}: band {b:?} outside {whole:?}"
                    );
                    for ty in b.ty0..b.ty1 {
                        for tx in b.tx0..b.tx1 {
                            covered[(ty - whole.ty0) as usize][(tx - whole.tx0) as usize] += 1;
                        }
                    }
                }
                for (y, row) in covered.iter().enumerate() {
                    for (x, &n) in row.iter().enumerate() {
                        assert_eq!(
                            n, 1,
                            "seed {seed}, capacity {capacity}: tile ({x}, {y}) of the box \
                             covered {n} times by {drawn:?}"
                        );
                    }
                }
            }
        }
    }

    /// No band drawn holds more keys than the capacity; and with a
    /// capacity of the whole box's keys, the box is one band.
    ///
    /// Mutation checked: grouping rows while their sum is at most twice
    /// the capacity panics on the pass's count for the first grid with a
    /// band over the capacity, failing this test.
    #[test]
    fn no_band_exceeds_the_capacity() {
        for seed in 0..12u64 {
            let (w, h) = (2 + (seed as u32 * 3) % 9, 2 + (seed as u32 * 7) % 10);
            let (whole, counts) = grid(seed + 100, w, h);
            for capacity in capacities(&counts) {
                let (drawn, _) = run(whole, &counts, capacity);
                for b in &drawn {
                    let n = keys(whole, &counts, *b);
                    assert!(
                        n <= capacity,
                        "seed {seed}: band {b:?} holds {n} keys, capacity {capacity}"
                    );
                }
            }
            let total: u32 = counts.iter().flatten().sum();
            let (drawn, passed) = run(whole, &counts, total.max(1));
            assert_eq!(drawn, [whole], "seed {seed}");
            assert_eq!(passed, [whole], "seed {seed}");
        }
    }

    /// A row whose keys exceed the capacity is drawn as column ranges of
    /// that one row; the rows around it are grouped whole.
    ///
    /// Mutation checked: drawing an overflowing row whole instead of
    /// splitting it (passing `row` and pushing it) fails this test: the
    /// row is drawn as one band over the capacity.
    #[test]
    fn a_row_over_the_capacity_is_split_by_columns() {
        let whole = Band {
            tx0: 0,
            ty0: 0,
            tx1: 8,
            ty1: 3,
        };
        let counts = vec![
            vec![1; 8],
            vec![1, 2, 9, 9, 9, 9, 2, 1],
            vec![0, 0, 0, 0, 0, 0, 0, 3],
        ];
        let (drawn, passed) = run(whole, &counts, 20);
        let row = |ty0, ty1, tx0, tx1| Band { tx0, ty0, tx1, ty1 };
        assert_eq!(
            drawn,
            [
                row(0, 1, 0, 8),
                row(1, 2, 0, 2),
                row(1, 2, 2, 4),
                row(1, 2, 4, 6),
                row(1, 2, 6, 8),
                row(2, 3, 0, 8),
            ]
        );
        // Each half of the heavy row (21 keys each) overflowed and was
        // split once more.
        assert!(passed.contains(&row(1, 2, 0, 4)));
        assert!(passed.contains(&row(1, 2, 4, 8)));
        for b in &drawn {
            assert!(keys(whole, &counts, *b) <= 20);
        }
    }

    /// A capacity below the largest tile's keys is refused with a panic
    /// naming the tile.
    ///
    /// Mutation checked: replacing the width assertion in
    /// `split_columns` with drawing a one-tile band as it is (pushing it
    /// and returning) fails this test: nothing panics.
    #[test]
    #[should_panic(expected = "tile (5, 1) has more keys than one pass's capacity of 6")]
    fn a_capacity_below_the_largest_tile_is_refused() {
        let whole = Band {
            tx0: 2,
            ty0: 0,
            tx1: 6,
            ty1: 2,
        };
        let counts = vec![vec![1, 1, 1, 1], vec![1, 1, 1, 7]];
        run(whole, &counts, 6);
    }
}
