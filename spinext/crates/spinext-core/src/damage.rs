// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tile sizes and damage growth (R42, R43).

use alloc::vec::Vec;

use crate::frame::{Rect, SurfaceSize};

/// R42: the tile size T of a render. Only 4, 8 and 16 exist.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TileSize {
    /// T = 4.
    T4,
    /// T = 8.
    T8,
    /// T = 16.
    T16,
}

impl TileSize {
    /// Every tile size, finest first.
    pub const ALL: [Self; 3] = [Self::T4, Self::T8, Self::T16];

    /// T in pixels.
    pub const fn pixels(self) -> u32 {
        match self {
            Self::T4 => 4,
            Self::T8 => 8,
            Self::T16 => 16,
        }
    }
}

/// R43 for one rectangle: grow to whole tiles and clip to the surface.
/// `None` when the rectangle is empty before growing or after clipping.
fn grow_one(rect: &Rect, tile: TileSize, size: SurfaceSize) -> Option<Rect> {
    if rect.is_empty() {
        return None;
    }
    let t = i64::from(tile.pixels());
    let floor_to = |v: i32| i64::from(v).div_euclid(t) * t;
    let ceil_to = |v: i32| -(-i64::from(v)).div_euclid(t) * t;
    let x0 = floor_to(rect.x0).max(0);
    let y0 = floor_to(rect.y0).max(0);
    let x1 = ceil_to(rect.x1).min(i64::from(size.width));
    let y1 = ceil_to(rect.y1).min(i64::from(size.height));
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    // After clipping every value lies in 0..=max(W, H), which fits i32
    // for any valid surface size (R7).
    Some(Rect::new(x0 as i32, y0 as i32, x1 as i32, y1 as i32))
}

/// R43: grows each damage rectangle to whole tiles of size `tile` and
/// clips it to [0, W) × [0, H). Empty rectangles, and rectangles that are
/// empty after clipping, are left out. The result is in input order and
/// may overlap; its union is the written set D_T.
pub fn grow_damage(damage: &[Rect], tile: TileSize, size: SurfaceSize) -> Vec<Rect> {
    damage
        .iter()
        .filter_map(|r| grow_one(r, tile, size))
        .collect()
}

/// R43, R44: true when pixel (x, y) is in the written set D_T of the
/// damage rectangles `damage` (as given in the frame, before growing).
pub fn in_written_set(damage: &[Rect], tile: TileSize, size: SurfaceSize, x: i32, y: i32) -> bool {
    damage
        .iter()
        .filter_map(|r| grow_one(r, tile, size))
        .any(|g| g.contains(x, y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    fn written_count(damage: &[Rect], tile: TileSize, size: SurfaceSize) -> usize {
        let mut n = 0;
        for y in -2..size.height as i32 + 2 {
            for x in -2..size.width as i32 + 2 {
                if in_written_set(damage, tile, size, x, y) {
                    n += 1;
                }
            }
        }
        n
    }

    #[test]
    fn spec_example_9_6() {
        let size = SurfaceSize::new(20, 12);
        let damage = [
            Rect::new(5, 3, 13, 4),
            Rect::new(18, 10, 30, 11),
            Rect::new(7, 7, 7, 9),
        ];
        let cases = [
            (
                TileSize::T4,
                vec![Rect::new(4, 0, 16, 4), Rect::new(16, 8, 20, 12)],
                64,
            ),
            (
                TileSize::T8,
                vec![Rect::new(0, 0, 16, 8), Rect::new(16, 8, 20, 12)],
                144,
            ),
            (
                TileSize::T16,
                vec![Rect::new(0, 0, 16, 12), Rect::new(16, 0, 20, 12)],
                240,
            ),
        ];
        for (tile, grown, pixels) in cases {
            assert_eq!(grow_damage(&damage, tile, size), grown, "{tile:?}");
            assert_eq!(written_count(&damage, tile, size), pixels, "{tile:?}");
        }
        // Pixel (2, 2) is written with T = 8 and T = 16 but not T = 4.
        assert!(!in_written_set(&damage, TileSize::T4, size, 2, 2));
        assert!(in_written_set(&damage, TileSize::T8, size, 2, 2));
        assert!(in_written_set(&damage, TileSize::T16, size, 2, 2));
    }

    #[test]
    fn empty_rects_are_ignored() {
        let size = SurfaceSize::new(32, 32);
        let damage = [
            Rect::new(7, 7, 7, 9),
            Rect::new(7, 9, 9, 9),
            Rect::new(9, 9, 3, 3),
            Rect::new(0, 5, 32, 1),
        ];
        for tile in TileSize::ALL {
            assert!(grow_damage(&damage, tile, size).is_empty(), "{tile:?}");
            assert_eq!(written_count(&damage, tile, size), 0, "{tile:?}");
        }
    }

    #[test]
    fn rects_outside_the_surface() {
        let size = SurfaceSize::new(20, 12);
        let damage = [
            Rect::new(-10, -10, -1, -1),
            Rect::new(25, 0, 40, 12),
            Rect::new(0, 100, 20, 200),
            Rect::new(-1_073_741_824, 0, -1_073_741_000, 5),
        ];
        // With T = 16, (-10, -10) to (-1, -1) grows to [-16, 0) and stays
        // outside; (25, ...) grows to start at 16, which is inside.
        assert!(grow_damage(&damage[..1], TileSize::T16, size).is_empty());
        assert!(grow_damage(&damage[2..], TileSize::T16, size).is_empty());
        assert_eq!(
            grow_damage(&damage, TileSize::T16, size),
            vec![Rect::new(16, 0, 20, 12)]
        );
        for tile in [TileSize::T4, TileSize::T8] {
            assert!(grow_damage(&damage, tile, size).is_empty(), "{tile:?}");
            assert_eq!(written_count(&damage, tile, size), 0, "{tile:?}");
        }
        assert_eq!(written_count(&damage, TileSize::T16, size), 48);
    }

    #[test]
    fn negative_coordinates_grow_by_floor_and_ceil() {
        let size = SurfaceSize::new(64, 64);
        // [-3, 1) grows to [-4, 4) with T = 4, clipped to [0, 4).
        let damage = [Rect::new(-3, -3, 1, 1)];
        assert_eq!(
            grow_damage(&damage, TileSize::T4, size),
            vec![Rect::new(0, 0, 4, 4)]
        );
        // [-9, -1) grows to [-16, 0) with T = 8 and is clipped away.
        let damage = [Rect::new(-9, -9, -1, -1)];
        assert!(grow_damage(&damage, TileSize::T8, size).is_empty());
    }

    #[test]
    fn coarser_tiles_contain_finer() {
        // R45: D_4 ⊆ D_8 ⊆ D_16 on a sample of rectangles.
        let size = SurfaceSize::new(50, 37);
        let damage = [
            Rect::new(3, 5, 9, 6),
            Rect::new(17, 30, 49, 37),
            Rect::new(-5, 20, 2, 21),
        ];
        for y in 0..37 {
            for x in 0..50 {
                let d4 = in_written_set(&damage, TileSize::T4, size, x, y);
                let d8 = in_written_set(&damage, TileSize::T8, size, x, y);
                let d16 = in_written_set(&damage, TileSize::T16, size, x, y);
                assert!(!d4 || d8, "({x}, {y})");
                assert!(!d8 || d16, "({x}, {y})");
            }
        }
    }
}
