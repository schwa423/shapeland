// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The counts of design/020 section 2 and the `tile-copy` group, macOS and
//! the feature `app-blocks` only: `spinext-timing app-counts damage
//! --out DIR [--s2 FILE]` ([`super::app_counts`]) and the blocks
//! `tile-copy/{T} tiles; cpu; b2b warm`.

use std::collections::BTreeSet;

use spinext_core::{Rect, SurfaceSize, Target};
use spinext_testkit::scene::SceneDesc;

/// The columns of `DIR/damage.tsv`, in the design's order (design/020
/// section 2).
pub const DAMAGE_COLUMNS: &[&str] = &[];

/// The columns of `DIR/depth.tsv` (design/020 section 2): the columns
/// that say which recording, granularity and frame a row is, then
/// `region`, `tiles`, `keys`, `keys_skip`, `max_skip`, `hist_skip`.
pub const DEPTH_COLUMNS: &[&str] = &[];

/// The columns of `DIR/damage-summary.tsv` (design/020 section 2): a row
/// a recording and granularity; the median and maximum of `own_tiles`,
/// `left2`, `left3`, `keys_left2_skip`, `keys_left3_skip`; the share of
/// steps with `left2` of 0, at most 7, over 50.
pub const SUMMARY_COLUMNS: &[&str] = &[];

/// One frame's row of `DIR/damage.tsv`, its fields named as the columns
/// (the writer adds `recording` and `granularity`). With O_f the 16 × 16
/// tiles frame f's damage meets and K the swapchain's images, the
/// inherited tiles are I_f = O_(f−1) ∪ ... ∪ O_(f−K+1) and the leftover
/// I_f − O_f. Keys are counted over the whole surface by the staged
/// model, before the opaque skip (`segment_packed`) or after it
/// (`segment_solid`, the `_skip` columns).
///
/// READING (the main session's ruling on design/020 section 2): `_skip`
/// means after the skip in every column; what the skip saves inside
/// damage is `keys_own − keys_own_skip`. The row leaves `recording` and
/// `granularity` to the writer (the ruling allows either).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DamageRow {
    /// The frame, from 0.
    pub frame: u32,
    /// Frames 0 to 2: left out of the summaries.
    pub startup: bool,
    /// |O_f|.
    pub own_tiles: u64,
    /// |I_f| at K = 2.
    pub inh2: u64,
    /// |I_f − O_f| at K = 2.
    pub left2: u64,
    /// |I_f| at K = 3.
    pub inh3: u64,
    /// |I_f − O_f| at K = 3.
    pub left3: u64,
    /// Keys in O_f before the skip.
    pub keys_own: u64,
    /// Keys in O_f after the skip.
    pub keys_own_skip: u64,
    /// Keys in the leftover at K = 2 after the skip.
    pub keys_left2_skip: u64,
    /// Keys in the leftover at K = 3 after the skip.
    pub keys_left3_skip: u64,
}

/// The 16 × 16 tiles (column, row) of a `size` surface that `damage`
/// meets: R43's written set at T = 16, a tile cut by the surface's side
/// counting once.
pub fn tiles_of(damage: &[Rect], size: SurfaceSize) -> BTreeSet<(u32, u32)> {
    let _ = (damage, size);
    todo!("design/020 step a1: tiles_of")
}

/// The rows of one recording's frames, in order, each scene's
/// `frame.damage` its O_f.
pub fn damage_rows(scenes: &[SceneDesc]) -> Result<Vec<DamageRow>, String> {
    let _ = scenes;
    todo!("design/020 step a1: damage_rows")
}

/// The tile counts T of the `tile-copy` blocks.
pub const TILE_COPY_TILES: [usize; 4] = [8, 64, 512, 4000];

/// The name of the `tile-copy` block of `t` tiles:
/// `tile-copy/{T} tiles; cpu; b2b warm`.
pub fn tile_copy_block(t: usize) -> String {
    let _ = t;
    todo!("design/020 step a1: tile_copy_block")
}

/// The first `tiles` tiles of a permutation, seeded by `seed`, of the
/// 80 × 50 tiles of the 1280 × 800 surface.
pub fn tile_order(seed: u64, tiles: usize) -> Vec<(u32, u32)> {
    let _ = (seed, tiles);
    todo!("design/020 step a1: tile_order")
}

/// Copies the tiles of `order` from `src` to `dst`: 16 rows of 64 bytes
/// a tile (the loop of `stages.rs`'s copy block).
pub fn copy_tiles(src: &Target, dst: &mut Target, order: &[(u32, u32)]) {
    let _ = (src, dst, order);
    todo!("design/020 step a1: copy_tiles")
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;

    use spinext_core::{Color, Fill, FillRule, Path, Rect, SurfaceSize, Target, Transform};
    use spinext_testkit::scene::{FillId, FrameDesc, InstanceDesc, SceneDesc};

    use super::super::app_counts;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    /// Bad arguments are refused with status 2 before anything is
    /// counted or written: no subcommand, an unknown one, `damage`
    /// without `--out DIR`, `--s2` without its file, an unknown flag.
    ///
    /// READING: the statuses are `flat-counts`' (2 for bad arguments, 1
    /// for a failed check), design/020 section 1 ("CPU only as
    /// `flat-counts`") and section 2 (`--s2`: "else exit 1").
    ///
    /// Catches: an unknown flag or subcommand ignored (the counts run
    /// anyway, into a directory nobody asked for); a missing `--out`
    /// defaulted; a failed parse reported as a failed check (status 1).
    #[test]
    #[ignore = "a1"]
    fn bad_arguments_are_status_2() {
        let dir = std::env::temp_dir().join("spinext-timing-app-counts-args");
        let out = dir.to_str().expect("a UTF-8 temporary directory");
        for bad in [
            &[][..],
            &["nosuch", "--out", out][..],
            &["damage"][..],
            &["damage", "--out"][..],
            &["damage", "--out", out, "--s2"][..],
            &["damage", "--out", out, "--bogus"][..],
        ] {
            match app_counts(&args(bad)) {
                Err((2, _)) => {}
                other => panic!("{bad:?}: {other:?}"),
            }
        }
        assert!(!dir.join("damage.tsv").exists(), "{}", dir.display());
    }

    /// The columns of `damage.tsv`, exactly and in order (design/020
    /// section 2).
    ///
    /// Catches: a column left out, renamed or moved; `_skip` columns
    /// written under another name.
    #[test]
    #[ignore = "a1"]
    fn damage_columns() {
        assert_eq!(
            super::DAMAGE_COLUMNS,
            [
                "recording",
                "granularity",
                "frame",
                "startup",
                "own_tiles",
                "inh2",
                "left2",
                "inh3",
                "left3",
                "keys_own",
                "keys_own_skip",
                "keys_left2_skip",
                "keys_left3_skip",
            ]
        );
    }

    /// `depth.tsv` ends with the design's six columns in order; the
    /// columns before them say which recording, granularity and frame
    /// (0, 15 or 29) a row is.
    ///
    /// READING: the design lists the six counted columns and says the
    /// rows are of frames 0, 15 and 29 of each recording and
    /// granularity; it does not list the identifying columns, so the test
    /// asks only that `recording`, `granularity` and `frame` come first,
    /// in that order, as in `damage.tsv`.
    #[test]
    #[ignore = "a1"]
    fn depth_columns() {
        let c = super::DEPTH_COLUMNS;
        assert_eq!(
            c.get(..3),
            Some(&["recording", "granularity", "frame"][..]),
            "{c:?}"
        );
        assert_eq!(
            c[c.len().saturating_sub(6)..],
            [
                "region",
                "tiles",
                "keys",
                "keys_skip",
                "max_skip",
                "hist_skip"
            ],
            "{c:?}"
        );
        assert_eq!(c.len(), 9, "{c:?}");
    }

    /// `damage-summary.tsv`: a row a recording and granularity, then ten
    /// columns (median and maximum of five) and three shares: fifteen
    /// columns, each named once.
    ///
    /// The design does not name the thirteen counted columns, only what
    /// they hold, nor do the rulings, so the test pins their number and
    /// that no name repeats. Not pinned: their names and order.
    ///
    /// Catches: a statistic left out or added; a recording-only key (the
    /// granularity missing).
    #[test]
    #[ignore = "a1"]
    fn summary_columns() {
        let c = super::SUMMARY_COLUMNS;
        assert_eq!(c.get(..2), Some(&["recording", "granularity"][..]), "{c:?}");
        assert_eq!(c.len(), 15, "{c:?}");
        let unique: std::collections::BTreeSet<&str> = c.iter().copied().collect();
        assert_eq!(unique.len(), c.len(), "{c:?}");
    }

    /// `tiles_of` at T = 16 on 1280 × 800, by hand: a rectangle meets
    /// every tile it has a pixel in (half-open edges), rectangles' tiles
    /// are merged, the surface cuts them, an empty rectangle meets none.
    ///
    /// - (15, 0)-(17, 1): pixels 15 and 16 of row 0, tiles (0, 0), (1, 0);
    /// - (16, 16)-(32, 32): exactly tile (1, 1), not (2, 2);
    /// - (1270, 790)-(1300, 820): cut to (1270, 790)-(1280, 800), tile
    ///   (79, 49) alone;
    /// - (-5, -5)-(3, 3): cut to (0, 0)-(3, 3), tile (0, 0) again;
    /// - (40, 40)-(40, 60): empty;
    /// - the whole surface: 80 × 50 = 4,000 tiles (frame 0's `own_tiles`,
    ///   `frames.tsv`'s `d_tiles` at tile 16).
    ///
    /// Catches: closed right and bottom edges ((2, 0) and (2, 2) would be
    /// in); tiles past the surface ((80, 50)); a count of tiles per
    /// rectangle instead of a set (tile (0, 0) twice).
    #[test]
    #[ignore = "a1"]
    fn tiles_of_by_hand() {
        let size = SurfaceSize::new(1280, 800);
        let got = super::tiles_of(
            &[
                Rect::new(15, 0, 17, 1),
                Rect::new(16, 16, 32, 32),
                Rect::new(1270, 790, 1300, 820),
                Rect::new(-5, -5, 3, 3),
                Rect::new(40, 40, 40, 60),
            ],
            size,
        );
        let want: BTreeSet<(u32, u32)> = [(0, 0), (1, 0), (1, 1), (79, 49)].into();
        assert_eq!(got, want);
        assert_eq!(super::tiles_of(&[Rect::of_surface(size)], size).len(), 4000);
        assert!(super::tiles_of(&[], size).is_empty());
    }

    // ------------------------------------------------ hand-made frames

    /// The hand-made surface: 64 × 48, 4 × 3 tiles of 16.
    const SIZE: SurfaceSize = SurfaceSize::new(64, 48);

    fn rect_fill(x0: f64, y0: f64, x1: f64, y1: f64) -> Arc<Fill> {
        let mut path = Path::new();
        path.move_to(x0, y0)
            .line_to(x1, y0)
            .line_to(x1, y1)
            .line_to(x0, y1)
            .close();
        Arc::new(Fill {
            path,
            rule: FillRule::NonZero,
            transform: Transform::IDENTITY,
        })
    }

    fn opaque(fill: u32, dx: i32, dy: i32, color: Color) -> InstanceDesc {
        InstanceDesc {
            fill: FillId(fill),
            dx,
            dy,
            color,
            opacity: 255,
            clip: Rect::of_surface(SIZE),
            group: 0,
        }
    }

    /// Frame f of the hand-made recording: bottom to top,
    ///
    /// - U (fill 0): (1, 1)-(63, 47), opaque, under everything: one key in
    ///   each of the 12 tiles (it reaches every tile; its edges lie inside
    ///   the outer tiles);
    /// - S (fill 1): (−8, −8)-(72, 56), past the surface on every side,
    ///   opaque colour and opacity 255 on the root: one key in each tile,
    ///   each marked solid (R41: it alone covers every pixel of every tile,
    ///   and no row of a tile holds an entry of its raster; a rectangle
    ///   starting at x = 0 would put its left edge's entries in column 0
    ///   and leave the four tiles of that column unmarked);
    /// - B (fill 2): a 4 × 4 square at `b`, opaque but covering a part of
    ///   one tile: one key there, never solid.
    ///
    /// So before the skip a tile holds 2 keys (U, S), 3 in B's tile; after
    /// it the range starts at S, the last solid key: 1 key, 2 in B's tile.
    /// The damage is `damage` as given.
    fn frame(b: (i32, i32), damage: Vec<Rect>) -> SceneDesc {
        let mut fills = BTreeMap::new();
        fills.insert(FillId(0), rect_fill(1.0, 1.0, 63.0, 47.0));
        fills.insert(FillId(1), rect_fill(-8.0, -8.0, 72.0, 56.0));
        fills.insert(FillId(2), rect_fill(0.0, 0.0, 4.0, 4.0));
        let mut f = FrameDesc::new(SIZE, Color::new(0, 0, 0, 255));
        f.instances = vec![
            opaque(0, 0, 0, Color::new(200, 30, 30, 255)),
            opaque(1, 0, 0, Color::new(240, 240, 240, 255)),
            opaque(2, b.0, b.1, Color::new(20, 20, 160, 255)),
        ];
        f.damage = damage;
        SceneDesc { fills, frame: f }
    }

    /// The tile (tx, ty) as a damage rectangle.
    fn tile(tx: i32, ty: i32) -> Rect {
        Rect::new(16 * tx, 16 * ty, 16 * tx + 16, 16 * ty + 16)
    }

    /// Five frames; B's tile and the damage O_f (tiles as (column,
    /// row)):
    ///
    /// | f | B at     | B's tile | O_f                  | |O_f| |
    /// |---|----------|----------|----------------------|-------|
    /// | 0 | (4, 4)   | (0, 0)   | all 12               | 12    |
    /// | 1 | (20, 4)  | (1, 0)   | (0, 0), (1, 0)       | 2     |
    /// | 2 | (36, 20) | (2, 1)   | (1, 0), (2, 1)       | 2     |
    /// | 3 | (52, 36) | (3, 2)   | (2, 1), (3, 2)       | 2     |
    /// | 4 | (52, 36) | (3, 2)   | (0, 2)               | 1     |
    ///
    /// (B's old and new squares in frames 1 to 3; in frame 4 nothing
    /// moves and the damage is one tile given by hand: damage is the
    /// caller's, not recomputed.) B's damage rectangles are given as whole
    /// tiles, so O_f is exactly the table's.
    fn recording() -> Vec<SceneDesc> {
        vec![
            frame((4, 4), vec![Rect::of_surface(SIZE)]),
            frame((20, 4), vec![tile(0, 0), tile(1, 0)]),
            frame((36, 20), vec![tile(1, 0), tile(2, 1)]),
            frame((52, 36), vec![tile(2, 1), tile(3, 2)]),
            frame((52, 36), vec![tile(0, 2)]),
        ]
    }

    /// The tile sets, by hand from the table above. I_f at K = 2 is
    /// O_(f−1); at K = 3, O_(f−1) ∪ O_(f−2) (frames before 0 have none).
    /// The leftover is I_f − O_f.
    ///
    /// | f | I (K=2)        | left2               | I (K=3)               | left3                 |
    /// |---|----------------|---------------------|-----------------------|-----------------------|
    /// | 0 | none: 0        | 0                   | none: 0               | 0                     |
    /// | 1 | O_0: 12        | 12 − 2 = 10         | O_0: 12               | 10                    |
    /// | 2 | O_1: 2         | (0, 0): 1           | O_1 ∪ O_0: 12         | 12 − 2 = 10           |
    /// | 3 | O_2: 2         | (1, 0): 1           | O_2 ∪ O_1 = (0, 0), (1, 0), (2, 1): 3 | (0, 0), (1, 0): 2 |
    /// | 4 | O_3: 2         | (2, 1), (3, 2): 2   | O_3 ∪ O_2 = (1, 0), (2, 1), (3, 2): 3 | 3 (none is (0, 2)) |
    ///
    /// `startup` is frames 0 to 2.
    ///
    /// Catches: a leftover taken as own less inherited (O_f − I_f: frame
    /// 1 gives 0 for 10, frame 3 at K = 3 gives 1 for 2, frame 4 gives 1
    /// for 2 and 3); K = 3 taken as K = 2 or the reverse (frames 2 to 4
    /// differ); inherited including O_f itself (frame 2 at K = 2: 3 for 2).
    #[test]
    #[ignore = "a1"]
    fn hand_made_tile_sets() {
        let rows = super::damage_rows(&recording()).expect("the hand-made frames count");
        let got: Vec<(u32, bool, [u64; 5])> = rows
            .iter()
            .map(|r| {
                (
                    r.frame,
                    r.startup,
                    [r.own_tiles, r.inh2, r.left2, r.inh3, r.left3],
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (0, true, [12, 0, 0, 0, 0]),
                (1, true, [2, 12, 10, 12, 10]),
                (2, true, [2, 2, 1, 12, 10]),
                (3, false, [2, 2, 1, 3, 2]),
                (4, false, [1, 2, 2, 3, 3]),
            ]
        );
    }

    /// The keys, by hand from `frame`'s counts (2 a tile before the skip,
    /// 3 in B's tile; 1 after it, 2 in B's tile), each over the tiles of
    /// the frame's own scene:
    ///
    /// | f | keys_own       | keys_own_skip  | keys_left2_skip          | keys_left3_skip           |
    /// |---|----------------|----------------|--------------------------|---------------------------|
    /// | 0 | 2·12 + 1 = 25  | 12 + 1 = 13    | 0                        | 0                         |
    /// | 1 | 2·2 + 1 = 5    | 2 + 1 = 3      | 10 tiles, no B: 10       | 10                        |
    /// | 2 | 5              | 3              | (0, 0), no B: 1          | 10 tiles, no B: 10        |
    /// | 3 | 5              | 3              | (1, 0), no B: 1          | (0, 0), (1, 0), no B: 2   |
    /// | 4 | (0, 2): 2      | 1              | (2, 1), (3, 2) with B: 3 | 3 tiles with B: 4         |
    ///
    /// READING (the main session's ruling on design/020 section 2,
    /// line 126): `_skip` means after the skip in every column;
    /// `keys_own` is before it, and what the skip saves inside damage is
    /// `keys_own − keys_own_skip` (12, 2, 2, 2, 1).
    ///
    /// Catches: the skip left out (`keys_own_skip` 25 for 13, the
    /// leftover columns doubled: 20 for 10, 5 for 3); the skip applied to
    /// `keys_own` too (13 for 25); the leftover's keys taken from the
    /// frame the tiles were damaged in rather than this frame's scene
    /// (frame 4's 3 would be 4: B was in (2, 1) at frame 2); keys counted
    /// over the damage's box rather than its tiles (frame 2's own tiles
    /// (1, 0), (2, 1) have a box of 4 tiles).
    #[test]
    #[ignore = "a1"]
    fn hand_made_keys() {
        let rows = super::damage_rows(&recording()).expect("the hand-made frames count");
        let got: Vec<[u64; 4]> = rows
            .iter()
            .map(|r| {
                [
                    r.keys_own,
                    r.keys_own_skip,
                    r.keys_left2_skip,
                    r.keys_left3_skip,
                ]
            })
            .collect();
        assert_eq!(
            got,
            [
                [25, 13, 0, 0],
                [5, 3, 10, 10],
                [5, 3, 1, 10],
                [5, 3, 1, 2],
                [2, 1, 3, 4],
            ]
        );
    }

    // ------------------------------------------------------- tile-copy

    /// The block names and tile counts, exactly as design/020 section 2
    /// writes them (two segments).
    ///
    /// Catches: a third segment or another wording; a T list not the
    /// design's.
    #[test]
    #[ignore = "a1"]
    fn tile_copy_blocks() {
        assert_eq!(super::TILE_COPY_TILES, [8, 64, 512, 4000]);
        let names: Vec<String> = super::TILE_COPY_TILES
            .iter()
            .map(|&t| super::tile_copy_block(t))
            .collect();
        assert_eq!(
            names,
            [
                "tile-copy/8 tiles; cpu; b2b warm",
                "tile-copy/64 tiles; cpu; b2b warm",
                "tile-copy/512 tiles; cpu; b2b warm",
                "tile-copy/4000 tiles; cpu; b2b warm",
            ]
        );
    }

    /// A seeded order: `tiles` distinct tiles of the 80 × 50 grid, the
    /// same for a seed, other for another seed, not the grid's row order;
    /// at 4,000 a permutation of every tile, and each shorter order its
    /// prefix.
    ///
    /// READING (the ruling's "a permutation prefix"): one seeded
    /// permutation of the 4,000 tiles, cut to `tiles`, so the blocks'
    /// T = 8 tiles are among their T = 64 tiles.
    ///
    /// Catches: repeated tiles (a copy of fewer distinct tiles than T); a
    /// tile off the surface (x ≥ 80 or y ≥ 50, an out-of-bounds copy);
    /// the seed ignored; row order (consecutive tiles in one cache line
    /// run); an order drawn afresh for each T.
    #[test]
    #[ignore = "a1"]
    fn tile_order_is_a_seeded_permutation_prefix() {
        let all = super::tile_order(1, 4000);
        assert_eq!(all.len(), 4000);
        let set: BTreeSet<(u32, u32)> = all.iter().copied().collect();
        assert_eq!(set.len(), 4000, "repeated tiles");
        assert!(all.iter().all(|&(x, y)| x < 80 && y < 50));
        let row_order: Vec<(u32, u32)> =
            (0..50).flat_map(|y| (0..80).map(move |x| (x, y))).collect();
        assert_ne!(all, row_order);
        for t in super::TILE_COPY_TILES {
            let o = super::tile_order(1, t);
            assert_eq!(o, all[..t], "T = {t}");
            assert_eq!(super::tile_order(1, t), o, "T = {t}: not repeatable");
        }
        assert_ne!(super::tile_order(2, 64), all[..64], "the seed is ignored");
    }

    /// A copy writes exactly the listed tiles: 16 rows of 16 pixels each,
    /// every other byte of the target as it was. The source's bytes all
    /// differ from the target's (a pattern against zero), and the tiles
    /// are a corner, the last tile, and (5, 3) whose transpose (3, 5) is
    /// not listed.
    ///
    /// Catches: x and y swapped; 15 rows or 15 pixels a row; a stride not
    /// the surface's; the whole row of tiles or the whole target copied.
    #[test]
    #[ignore = "a1"]
    fn copy_tiles_writes_exactly_the_listed_tiles() {
        let size = SurfaceSize::new(1280, 800);
        let n = 1280 * 800 * 4;
        let pattern: Vec<u8> = (0..n).map(|i| (i % 251) as u8 | 1).collect();
        let src = Target::from_bytes(size, pattern.clone());
        let mut dst = Target::new(size);
        assert!(dst.as_bytes().iter().all(|&b| b == 0));
        let order = [(0, 0), (79, 49), (5, 3)];
        super::copy_tiles(&src, &mut dst, &order);
        let listed: BTreeSet<(usize, usize)> = order
            .iter()
            .map(|&(x, y)| (x as usize, y as usize))
            .collect();
        let d = dst.as_bytes();
        for y in 0..800usize {
            for x in 0..1280usize {
                let i = 4 * (y * 1280 + x);
                let want = if listed.contains(&(x / 16, y / 16)) {
                    &pattern[i..i + 4]
                } else {
                    &[0u8; 4][..]
                };
                assert_eq!(&d[i..i + 4], want, "pixel ({x}, {y})");
            }
        }
    }
}
