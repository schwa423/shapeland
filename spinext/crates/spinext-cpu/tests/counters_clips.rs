// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The counters of `spinext/COUNTERS.md` "Group clips" on small frames
//! counted by hand.
//!
//! Every expected number is derived in a comment from SPEC's rules and
//! COUNTERS.md's definitions. Shapes are prepared segments in subpixels
//! (1/32 px), so no preparation rounding is involved. Notation, as in
//! `tests/counters.rs`: a rectangle "[x0, x1) × [y0, y1)" is a clockwise,
//! pixel-aligned rectangle. Its entries are columns x0 (cover −32) and x1
//! (cover +32) of rows y0..y1; by R31 V = −2048 on [x0, x1) × [y0, y1)
//! and 0 elsewhere, column x1 included. So its coverage is 255 inside and
//! 0 outside (R32), and as a group clip at opacity 255 its factor f_g
//! (R48) is 255 inside and 0 outside.
//!
//! For tile size T and shift (sx, sy), raster column i is in tile column
//! ⌊(i + sx)/T⌋ and raster row j in tile row ⌊(j + sy)/T⌋. A rectangle's
//! edge tiles hold its entry columns; the tile columns strictly between
//! them are span tiles. An instance or clip at offset (dx, dy) has shift
//! (dx mod T, dy mod T), and raster tile (c, r) lands on surface tile
//! (c + ⌊dx/T⌋, r + ⌊dy/T⌋).
//!
//! A group is skipped in a tile when f_g is 0 at all its surface pixels,
//! passed when 255 at all of them, and isolated otherwise; an isolated
//! pair is also partial when some of those pixels has 0 < f_g < 255. A
//! pair (group, tile) is counted only when some instance whose chain
//! holds the group has a key in the tile. Where a comment below names
//! isolated pairs without saying how many are partial, f_g is 0 or 255
//! at every pixel and none is.

use spinext_core::{
    Color, FillRule, Frame, Group, GroupClip, Instance, PreparedFill, RasterId, Rect, Renderer,
    Segment, SurfaceSize, TileSize,
};
use spinext_cpu::CpuRenderer;
use spinext_cpu::counters::FrameCounts;

use TileSize::{T4, T8, T16};

/// Subpixels per pixel (R2).
const S: i32 = 32;

/// The clockwise rectangle [x0, x1) × [y0, y1), in pixels.
fn rect(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<Segment> {
    let (x0, y0, x1, y1) = (x0 * S, y0 * S, x1 * S, y1 * S);
    vec![
        Segment::new(x0, y0, x1, y0),
        Segment::new(x1, y0, x1, y1),
        Segment::new(x1, y1, x0, y1),
        Segment::new(x0, y1, x0, y0),
    ]
}

fn nonzero(segments: Vec<Segment>) -> PreparedFill {
    PreparedFill {
        segments,
        rule: FillRule::NonZero,
    }
}

fn group(parent: u32, opacity: u8, clip: Option<(RasterId, i32, i32)>) -> Group {
    Group {
        parent,
        opacity,
        clip: clip.map(|(raster, dx, dy)| GroupClip { raster, dx, dy }),
    }
}

/// An instance of `raster` at (dx, dy) in `group`, with a clip rectangle
/// that holds every pixel of the surfaces used here.
fn instance(raster: RasterId, dx: i32, dy: i32, group: u32) -> Instance {
    Instance {
        raster,
        dx,
        dy,
        color: Color::WHITE,
        opacity: 255,
        clip: Rect::new(-1000, -1000, 1000, 1000),
        group,
    }
}

fn frame_of(size: SurfaceSize, groups: Vec<Group>, instances: Vec<Instance>) -> Frame {
    let mut frame = Frame::new(size, Color::TRANSPARENT);
    frame.groups = groups;
    frame.instances = instances;
    frame
}

/// The counters of "Group clips", in COUNTERS.md's order.
#[derive(Debug, PartialEq, Eq)]
struct Clips {
    clip_keys_all: u64,
    clip_keys_damage: u64,
    clip_edge_keys: u64,
    clip_span_keys: u64,
    clip_entries_read: u64,
    group_tiles_skipped: u64,
    group_tiles_passed: u64,
    group_tiles_isolated: u64,
    group_tiles_partial: u64,
    keys_skipped: u64,
    max_levels: u64,
}

/// The "Group clips" counters of `frame` for `damage`, with the frame's
/// `keys_damage`, which the comments also count.
fn clips(r: &CpuRenderer, frame: &Frame, damage: &[Rect], tile: TileSize) -> (u64, Clips) {
    let c: FrameCounts = r.frame_counts(frame, damage, tile).unwrap();
    (
        c.keys_damage,
        Clips {
            clip_keys_all: c.clip_keys_all,
            clip_keys_damage: c.clip_keys_damage,
            clip_edge_keys: c.clip_edge_keys,
            clip_span_keys: c.clip_span_keys,
            clip_entries_read: c.clip_entries_read,
            group_tiles_skipped: c.group_tiles_skipped,
            group_tiles_passed: c.group_tiles_passed,
            group_tiles_isolated: c.group_tiles_isolated,
            group_tiles_partial: c.group_tiles_partial,
            keys_skipped: c.keys_skipped,
            max_levels: c.max_levels,
        },
    )
}

/// `[clip keys all, damage, edge, span, entries read, skipped, passed,
/// isolated, partial, keys skipped, max levels]` as [`Clips`].
fn want(n: [u64; 11]) -> Clips {
    Clips {
        clip_keys_all: n[0],
        clip_keys_damage: n[1],
        clip_edge_keys: n[2],
        clip_span_keys: n[3],
        clip_entries_read: n[4],
        group_tiles_skipped: n[5],
        group_tiles_passed: n[6],
        group_tiles_isolated: n[7],
        group_tiles_partial: n[8],
        keys_skipped: n[9],
        max_levels: n[10],
    }
}

// ------------------------------------------------- one clip, three cases

/// A 16 × 16 surface. Group 1, of `opacity`, is clipped by
/// C = [2, 8) × [0, 16) at offset (0, 0) and holds one instance of
/// A = [0, 12) × [0, 8) at (0, 0).
fn one_clip(opacity: u8) -> (CpuRenderer, Frame) {
    let mut r = CpuRenderer::new();
    let a = r.rasterize(&nonzero(rect(0, 0, 12, 8))).unwrap();
    let c = r.rasterize(&nonzero(rect(2, 0, 8, 16))).unwrap();
    let frame = frame_of(
        SurfaceSize::new(16, 16),
        vec![group(0, opacity, Some((c, 0, 0)))],
        vec![instance(a, 0, 0, 1)],
    );
    (r, frame)
}

#[test]
fn a_clip_crosses_some_tiles_covers_others_and_misses_others() {
    // T = 4, whole-surface damage, opacity 255.
    //
    // Clip keys: C's entries are columns 2 (tile column 0) and 8 (tile
    // column 2); tile column 1 (pixels 4..=7) holds no entry and V ≠ 0:
    // span. Rows 0..=15 make tile rows 0..=3. So 4 · 3 = 12 clip keys,
    // edge 8, span 4, all on the surface and in D_T. Each edge tile holds
    // one entry column over 4 rows: 8 · 4 = 32 entries. Tile rows 2 and 3
    // hold clip keys though A has no key there: they count.
    //
    // A's keys: entries in columns 0 (tile column 0) and 12 (tile column
    // 3), span tiles 1 and 2, tile rows 0 and 1: 8 keys, all wanted for
    // group 1.
    //
    // f_1 over a tile's columns: tile column 0 (pixels 0..=3) is 0 at 0, 1
    // and 255 at 2, 3: isolated. Tile column 1 (4..=7) is 255 throughout:
    // passed. Tile columns 2 and 3 (8..=15): 0, column 8 included, where
    // the entry's cover cancels the row: skipped. Per tile row: skipped
    // 2, passed 1, isolated 1; over 2 tile rows 4, 2, 2. Keys skipped:
    // A's keys in tile columns 2 and 3, 4. Each key's chain is (1): at
    // most 1 isolated group.
    let (r, frame) = one_clip(255);
    let (keys, got) = clips(&r, &frame, &frame.damage, T4);
    assert_eq!(keys, 8);
    assert_eq!(got, want([12, 12, 8, 4, 32, 4, 2, 2, 0, 4, 1]));
}

#[test]
fn a_clip_at_tile_sizes_8_and_16() {
    let (r, frame) = one_clip(255);
    // T = 8: C's entry columns 2 and 8 fall in tile columns 0 and 1, with
    // nothing between; rows 0..=15 in tile rows 0, 1. Clip keys 4, all
    // edge, each holding one column over 8 rows: 32 entries. A's keys:
    // columns 0 and 12 in tile columns 0 and 1, rows 0..=7 in tile row 0:
    // 2 keys. Tile (0, 0), pixels 0..=7: f_1 is 0 at 0, 1 and 255 at
    // 2..=7: isolated. Tile (1, 0), pixels 8..=15: 0: skipped, with A's
    // key there.
    let (keys, got) = clips(&r, &frame, &frame.damage, T8);
    assert_eq!(keys, 2);
    assert_eq!(got, want([4, 4, 4, 0, 32, 1, 0, 1, 0, 1, 1]));
    // T = 16: one tile. C has one key, an edge key with all 32 entries; A
    // one key. f_1 is 255 on [2, 8) and 0 elsewhere: isolated.
    let (keys, got) = clips(&r, &frame, &frame.damage, T16);
    assert_eq!(keys, 1);
    assert_eq!(got, want([1, 1, 1, 0, 32, 0, 0, 1, 0, 0, 1]));
}

#[test]
fn a_clip_under_a_group_opacity_below_255_or_0() {
    // As `a_clip_crosses_some_tiles_covers_others_and_misses_others`; the
    // clip keys do not depend on the opacity.
    //
    // Opacity 254: f_1 = div255(255 · 254) = 254 inside C, so tile column
    // 1 is no longer passed but isolated: skipped 4, passed 0, isolated
    // 4. Tile columns 0 and 1 hold pixels where f_1 = 254: all 4 isolated
    // pairs are partial.
    let (r, frame) = one_clip(254);
    let (_, got) = clips(&r, &frame, &frame.damage, T4);
    assert_eq!(got, want([12, 12, 8, 4, 32, 4, 0, 4, 4, 4, 1]));
    // Opacity 0: f_1 = div255(c_1 · 0) = 0 everywhere: all 8 wanted pairs
    // skipped, all 8 keys skipped, no isolated group.
    let (r, frame) = one_clip(0);
    let (_, got) = clips(&r, &frame, &frame.damage, T4);
    assert_eq!(got, want([12, 12, 8, 4, 32, 8, 0, 0, 0, 8, 0]));
}

#[test]
fn damage_cuts_the_clip_keys_and_the_pairs() {
    // As `a_clip_crosses_some_tiles_covers_others_and_misses_others`,
    // with damage [9, 10) × [0, 1), which grows at T = 4 to tile (2, 0).
    // Clip keys there: C's edge tile of column 8 over rows 0..=3, 4
    // entries; the other 11 are outside D_T but count in
    // `clip_keys_all`. A's key there (span) is the only key in D_T; group
    // 1 is skipped there.
    let (r, frame) = one_clip(255);
    let (keys, got) = clips(&r, &frame, &[Rect::new(9, 0, 10, 1)], T4);
    assert_eq!(keys, 1);
    assert_eq!(got, want([12, 1, 1, 0, 4, 1, 0, 0, 0, 1, 0]));
    // Empty damage: only `clip_keys_all` remains.
    let (keys, got) = clips(&r, &frame, &[], T4);
    assert_eq!(keys, 0);
    assert_eq!(got, want([12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
}

// ------------------------------------------------------------ placement

#[test]
fn a_clip_at_an_offset_that_is_not_tile_aligned() {
    // T = 4, a 16 × 20 surface (4 × 5 tiles). Group 1, opacity 255, is
    // clipped by C' = [2, 12) × [0, 16) at (3, 2), so f_1 is 255 on
    // [5, 15) × [2, 18) and 0 elsewhere. It holds an instance of
    // [0, 16) × [0, 20) at (0, 0).
    //
    // Clip keys: shift (3, 2), no tile offset. Entry column 2 is in tile
    // column ⌊5/4⌋ = 1 and column 12 in ⌊15/4⌋ = 3; columns 3..=11 in
    // tile columns 1..=3, so tile column 2 is a span tile. Rows 0..=15 are
    // in tile rows ⌊2/4⌋ = 0 to ⌊17/4⌋ = 4. Keys 3 · 5 = 15, edge 10, span
    // 5. Entries: each entry column lands on surface rows 2..=17, which
    // tile rows 0..=4 hold 2, 4, 4, 4, 2 of: 16 per column, 32.
    //
    // The instance's keys: column 0 in tile column 0 (edge), tile columns
    // 1..=3 span (column 16 is off the surface), 5 tile rows: 20.
    //
    // f_1: tile column 0 (pixels 0..=3) is 0 throughout: skipped, 5
    // tiles. Tile column 1 (4..=7): 0 at pixel 4: isolated, 5. Tile column 3
    // (12..=15): 0 at pixel 15, 255 at 12: isolated, 5. Tile column 2
    // (8..=11): 255 across; in tile rows 1..=3 (rows 4..=15) passed, in
    // tile row 0 (rows 0, 1 are 0) and 4 (rows 18, 19 are 0) isolated.
    // Skipped 5, passed 3, isolated 12. Keys skipped: tile column 0, 5.
    let mut r = CpuRenderer::new();
    let k = r.rasterize(&nonzero(rect(0, 0, 16, 20))).unwrap();
    let c = r.rasterize(&nonzero(rect(2, 0, 12, 16))).unwrap();
    let frame = frame_of(
        SurfaceSize::new(16, 20),
        vec![group(0, 255, Some((c, 3, 2)))],
        vec![instance(k, 0, 0, 1)],
    );
    let (keys, got) = clips(&r, &frame, &frame.damage, T4);
    assert_eq!(keys, 20);
    assert_eq!(got, want([15, 15, 10, 5, 32, 5, 3, 12, 0, 5, 1]));
}

#[test]
fn a_clip_partly_off_the_surface() {
    // T = 4, a 16 × 16 surface. Group 1, opacity 255, is clipped by
    // C = [2, 8) × [0, 16) at (−5, −6), so f_1 is 255 on
    // [−3, 3) × [−6, 10) and 0 elsewhere. It holds an instance of
    // [0, 16) × [0, 16) at (0, 0): 4 keys per tile row (column 0 edge,
    // tile columns 1..=3 span), 16.
    //
    // Clip keys: −5 = 4 · (−2) + 3 and −6 = 4 · (−2) + 2, shift (3, 2),
    // tile offset (−2, −2). Entry column 2 is in raster tile column
    // ⌊5/4⌋ = 1, surface −1: off the surface. Column 8 is in ⌊11/4⌋ = 2,
    // surface 0. Columns 3..=7 are in raster tile columns 1, 2, both edge
    // tiles: no span tile. Rows: raster tile row ⌊(j + 2)/4⌋ − 2 on the
    // surface; rows 0, 1 go to −2 and 2..=5 to −1, off the surface; 6..=9
    // to 0, 10..=13 to 1, 14, 15 to 2. So 3 clip keys, all edge, at tile
    // column 0, with 4 + 4 + 2 = 10 entries. Of the 10 tiles the clip
    // places, 7 are off the surface and do not count.
    //
    // f_1 on the surface is 255 on [0, 3) × [0, 10). Tile column 0: tile
    // rows 0 and 1 have pixel 3 at 0: isolated; tile row 2 (rows 8..=11)
    // has 255 in rows 8, 9 and 0 in 10, 11: isolated; tile row 3: 0,
    // skipped. Tile columns 1..=3: 0, skipped. Skipped 1 + 12 = 13,
    // isolated 3.
    let mut r = CpuRenderer::new();
    let k = r.rasterize(&nonzero(rect(0, 0, 16, 16))).unwrap();
    let c = r.rasterize(&nonzero(rect(2, 0, 8, 16))).unwrap();
    let frame = frame_of(
        SurfaceSize::new(16, 16),
        vec![group(0, 255, Some((c, -5, -6)))],
        vec![instance(k, 0, 0, 1)],
    );
    let (keys, got) = clips(&r, &frame, &frame.damage, T4);
    assert_eq!(keys, 16);
    assert_eq!(got, want([3, 3, 3, 0, 10, 13, 0, 3, 0, 13, 1]));
}

// --------------------------------------------------------------- nesting

/// A 16 × 8 surface. Group 1 (opacity 255) is clipped by
/// G1 = [2, 14) × [0, 8); group 2, inside it (opacity 255), by
/// G2 = [1, 6) × [0, 8); both at (0, 0). Group 2 holds an instance of
/// [0, 16) × [0, 8) at (0, 0).
fn nested() -> (CpuRenderer, Frame) {
    let mut r = CpuRenderer::new();
    let k = r.rasterize(&nonzero(rect(0, 0, 16, 8))).unwrap();
    let g1 = r.rasterize(&nonzero(rect(2, 0, 14, 8))).unwrap();
    let g2 = r.rasterize(&nonzero(rect(1, 0, 6, 8))).unwrap();
    let frame = frame_of(
        SurfaceSize::new(16, 8),
        vec![
            group(0, 255, Some((g1, 0, 0))),
            group(1, 255, Some((g2, 0, 0))),
        ],
        vec![instance(k, 0, 0, 2)],
    );
    (r, frame)
}

#[test]
fn nested_clipped_groups() {
    // T = 4, whole damage: 4 × 2 tiles.
    //
    // Clip keys: G1's entry columns 2 and 14 are in tile columns 0 and 3,
    // tile columns 1 and 2 span; 2 tile rows: 8 keys, edge 4, span 4,
    // entries 4 · 4 = 16. G2's columns 1 and 6 are in tile columns 0 and
    // 1, nothing between: 4 keys, all edge, entries 16. Total 12, edge 8,
    // span 4, entries 32.
    //
    // The instance has 4 keys per tile row (column 0 edge, 1..=3 span), 8
    // in all, each wanted for groups 1 and 2: 16 pairs.
    //
    // Per tile column, in either tile row:
    //   0 (pixels 0..=3): f_1 0 at 0, 1: isolated; f_2 0 at 0: isolated.
    //     2 levels.
    //   1 (4..=7): f_1 255: passed; f_2 255 at 4, 5 and 0 at 6, 7:
    //     isolated. 1 level.
    //   2 (8..=11): f_1 passed; f_2 0: skipped. 0 levels, key skipped.
    //   3 (12..=15): f_1 255 at 12, 13 and 0 at 14, 15: isolated; f_2
    //     skipped. 1 level (group 1 is isolated though group 2 is
    //     skipped), key skipped.
    // Over 2 tile rows: skipped 4, passed 4, isolated 8; keys skipped 4;
    // max_levels 2.
    let (r, frame) = nested();
    let (keys, got) = clips(&r, &frame, &frame.damage, T4);
    assert_eq!(keys, 8);
    assert_eq!(got, want([12, 12, 8, 4, 32, 4, 4, 8, 0, 4, 2]));
}

#[test]
fn nested_clipped_groups_under_damage() {
    let (r, frame) = nested();
    // Damage [4, 8) × [0, 4): tile (1, 0). Clip keys there: G1's span key
    // and G2's edge key with 4 entries. Pairs: group 1 passed, group 2
    // isolated; max_levels 1 where the whole frame has 2.
    let (keys, got) = clips(&r, &frame, &[Rect::new(4, 0, 8, 4)], T4);
    assert_eq!(keys, 1);
    assert_eq!(got, want([12, 2, 1, 1, 4, 0, 1, 1, 0, 0, 1]));
    // Damage [13, 14) × [5, 6): tile (3, 1). Clip keys there: G1's edge
    // key (column 14, rows 4..=7), 4 entries. Group 1 isolated, group 2
    // skipped: the key is skipped and has 1 level.
    let (keys, got) = clips(&r, &frame, &[Rect::new(13, 5, 14, 6)], T4);
    assert_eq!(keys, 1);
    assert_eq!(got, want([12, 1, 1, 0, 4, 1, 0, 1, 0, 1, 1]));
}

// ------------------------------------------------- groups without a clip

/// A 16 × 16 surface. Group 1 has opacity 128, group 2 opacity 0, group 3
/// opacity 255, none with a clip; group 4 has opacity 255, the clip
/// E = [0, 4) × [0, 4) at (0, 0) and no instance. Instances, in z-order:
/// [0, 16) × [0, 16) in the root, then Q = [4, 12) × [2, 6) in group 1 at
/// (0, 0), in group 2 at (0, 8) and in group 3 at (0, 4).
fn opacities() -> (CpuRenderer, Frame) {
    let mut r = CpuRenderer::new();
    let back = r.rasterize(&nonzero(rect(0, 0, 16, 16))).unwrap();
    let q = r.rasterize(&nonzero(rect(4, 2, 12, 6))).unwrap();
    let e = r.rasterize(&nonzero(rect(0, 0, 4, 4))).unwrap();
    let frame = frame_of(
        SurfaceSize::new(16, 16),
        vec![
            group(0, 128, None),
            group(0, 0, None),
            group(0, 255, None),
            group(0, 255, Some((e, 0, 0))),
        ],
        vec![
            instance(back, 0, 0, 0),
            instance(q, 0, 0, 1),
            instance(q, 0, 8, 2),
            instance(q, 0, 4, 3),
        ],
    );
    (r, frame)
}

#[test]
fn group_opacity_without_a_clip() {
    // T = 8: 2 × 2 tiles, whole damage.
    //
    // Clip keys: only group 4's. E's entry columns 0 and 4 are both in
    // tile column 0, rows 0..=3 in tile row 0: one edge key holding all 8
    // entries. It counts though group 4 has no instance; group 4 has no
    // wanted pair.
    //
    // Keys: the root instance, column 0 in tile column 0 (edge) and tile
    // column 1 span, 2 tile rows: 4, in no group. Q's columns 4 and 12
    // are in tile columns 0 and 1: 2 edge keys per tile row it meets. In
    // group 1, rows 2..=5: tile row 0, 2 keys; f_1 = 128 everywhere:
    // isolated and partial, 2. In group 2, rows 10..=13: tile row 1, 2 keys; f_2 = 0:
    // skipped, 2, both keys skipped. In group 3, rows 6..=9: tile rows 0
    // and 1, 4 keys; f_3 = 255: passed, 4. Keys in D_T 4 + 2 + 2 + 4 = 12;
    // max_levels 1 (group 1).
    let (r, frame) = opacities();
    let (keys, got) = clips(&r, &frame, &frame.damage, T8);
    assert_eq!(keys, 12);
    assert_eq!(got, want([1, 1, 1, 0, 8, 2, 4, 2, 2, 2, 1]));
    // T = 16: one tile. E: one edge key, 8 entries. The root instance has
    // one key; each Q one. Group 1 isolated and partial, group 2 skipped
    // (its key skipped), group 3 passed.
    let (keys, got) = clips(&r, &frame, &frame.damage, T16);
    assert_eq!(keys, 4);
    assert_eq!(got, want([1, 1, 1, 0, 8, 1, 1, 1, 1, 1, 1]));
}

// ------------------------------------------------------------- even-odd

#[test]
fn an_even_odd_clip_with_a_span_tile_of_coverage_0() {
    // T = 4, a 24 × 4 surface (6 × 1 tiles), whole damage. Group 1,
    // opacity 255, is clipped at (0, 0) by the outer rectangle
    // [0, 20) × [0, 4) and the inner [3, 13) × [0, 4), both clockwise,
    // under EvenOdd. It holds an instance of [0, 24) × [0, 4) at (0, 0).
    //
    // The clip's entries in each row: column 0 cover −32, 3 −32, 13 +32,
    // 20 +32. R31: V = −2048 on columns 0..=2, −4096 on 3..=12, −2048 on
    // 13..=19, 0 from 20. R33: coverage 255, 0 (|V| mod 4096 = 0), 255,
    // 0; under NonZero the middle would be 255.
    //
    // Clip keys, rows 0..=3 in tile row 0: tile 0 (0..=3) holds columns 0
    // and 3, edge with 8 entries; tiles 1 and 2 hold no entry and
    // V = −4096: span tiles, though their coverage is 0; tile 3 holds
    // column 13, edge with 4; tile 4, V = −2048, span; tile 5 holds
    // column 20, edge with 4. 6 keys: edge 3, span 3, entries 16.
    //
    // The instance: column 0 in tile 0 (edge), tiles 1..=5 span (column 24
    // is off the surface): 6 keys. f_1 per tile: 0 (255 at 0..=2, 0 at 3)
    // isolated; 1, 2 skipped; 3 (0 at 12, 255 at 13..=15) isolated; 4
    // passed; 5 skipped. Skipped 3, passed 1, isolated 2; 3 keys skipped.
    let mut r = CpuRenderer::new();
    let k = r.rasterize(&nonzero(rect(0, 0, 24, 4))).unwrap();
    let clip = r
        .rasterize(&PreparedFill {
            segments: [rect(0, 0, 20, 4), rect(3, 0, 13, 4)].concat(),
            rule: FillRule::EvenOdd,
        })
        .unwrap();
    let frame = frame_of(
        SurfaceSize::new(24, 4),
        vec![group(0, 255, Some((clip, 0, 0)))],
        vec![instance(k, 0, 0, 1)],
    );
    let (keys, got) = clips(&r, &frame, &frame.damage, T4);
    assert_eq!(keys, 6);
    assert_eq!(got, want([6, 6, 3, 3, 16, 3, 1, 2, 0, 3, 1]));
}

// -------------------------------------------------------------- partial

#[test]
fn a_whole_pixel_edge_is_isolated_and_a_fractional_one_partial() {
    // A 16 × 8 surface, whole damage. Group 1, opacity 255, is clipped at
    // (0, 0) by C = [2, 8.5) × [0, 8): left edge on the pixel boundary
    // x = 2, right edge through the middle of pixel column 8. It holds an
    // instance of [0, 16) × [0, 8) at (0, 0).
    //
    // C's entries in each row: column 2 (cover −32) and column 8, where
    // the edge at x = 8.5 crosses the row. R31: V = −2048 on columns
    // 2..=7; column 8 is half covered, V = −1024, coverage 128 (R32's
    // example); V = 0 from column 9 (P3) and left of column 2. So f_1 is
    // 0 on columns 0, 1, 255 on 2..=7, 128 on 8 and 0 on 9..=15.
    //
    // T = 4, 4 × 2 tiles. Clip keys: column 2 in tile column 0, column 8
    // in tile column 2, tile column 1 between them span; 2 tile rows:
    // 6 keys, edge 4, span 2, entries 4 · 4 = 16. The instance: column 0
    // in tile column 0 (edge), tile columns 1..=3 span (column 16 is off
    // the surface): 8 keys.
    //
    // f_1 per tile column: 0 (pixels 0..=3) is 0 at 0, 1 and 255 at 2, 3:
    // isolated, and not partial, since the edge lies on a pixel boundary.
    // 1 (4..=7) is 255: passed. 2 (8..=11) is 128 at 8 and 0 at 9..=11:
    // isolated and partial. 3 (12..=15) is 0: skipped, its key skipped.
    // Over 2 tile rows: skipped 2, passed 2, isolated 4, partial 2; keys
    // skipped 2; max_levels 1.
    let mut r = CpuRenderer::new();
    let k = r.rasterize(&nonzero(rect(0, 0, 16, 8))).unwrap();
    let (x0, x1, y1) = (2 * S, 8 * S + S / 2, 8 * S);
    let c = r
        .rasterize(&nonzero(vec![
            Segment::new(x0, 0, x1, 0),
            Segment::new(x1, 0, x1, y1),
            Segment::new(x1, y1, x0, y1),
            Segment::new(x0, y1, x0, 0),
        ]))
        .unwrap();
    let frame = frame_of(
        SurfaceSize::new(16, 8),
        vec![group(0, 255, Some((c, 0, 0)))],
        vec![instance(k, 0, 0, 1)],
    );
    let (keys, got) = clips(&r, &frame, &frame.damage, T4);
    assert_eq!(keys, 8);
    assert_eq!(got, want([6, 6, 4, 2, 16, 2, 2, 4, 2, 2, 1]));
    // T = 8, 2 × 1 tiles. Clip keys: column 2 in tile column 0 and column
    // 8 in tile column 1, both edge, 8 entries each. The instance: column
    // 0 in tile 0 (edge), tile 1 span: 2 keys. Tile 0 (0..=7): 0 and 255
    // only, isolated, not partial; tile 1 (8..=15): 128 at 8, isolated
    // and partial.
    let (keys, got) = clips(&r, &frame, &frame.damage, T8);
    assert_eq!(keys, 2);
    assert_eq!(got, want([2, 2, 2, 0, 16, 0, 0, 2, 1, 0, 1]));
}

#[test]
fn a_frame_without_groups_counts_nothing_here() {
    // Only a root instance: no clip and no chain, so every counter of
    // "Group clips" is 0 while the instance still has its keys, columns 0
    // and 4 in tile columns 0 and 1.
    let mut r = CpuRenderer::new();
    let k = r.rasterize(&nonzero(rect(0, 0, 4, 4))).unwrap();
    let frame = frame_of(SurfaceSize::new(8, 8), vec![], vec![instance(k, 0, 0, 0)]);
    let (keys, got) = clips(&r, &frame, &frame.damage, T4);
    assert_eq!(keys, 2);
    assert_eq!(got, want([0; 11]));
}
