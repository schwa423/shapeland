// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The counters of `spinext/COUNTERS.md` on small frames counted by hand.
//!
//! Every expected number is derived in a comment from SPEC's rules and
//! COUNTERS.md's definitions. Shapes are given as prepared segments in
//! subpixels (1/32 px), so no preparation rounding is involved. Notation:
//! a rectangle "[x0, x1) × [y0, y1)" is a clockwise, pixel-aligned
//! rectangle whose segments run along those pixel lines; by R23 to R26
//! (example 9.1) its two horizontal segments contribute nothing, its right
//! edge gives one piece of cover +32, area 0 to each pixel (x1, j) and its
//! left edge one piece of cover −32, area 0 to each pixel (x0, j), for
//! y0 ≤ j < y1. So its entries are columns x0 and x1 of rows y0..y1, and
//! by R31 V = −2048 on [x0, x1) × [y0, y1) and V = 0 elsewhere, including
//! column x1, where the entry's cover cancels the row's sum.
//!
//! For tiling with tile size T and shift (sx, sy), f(i) = ⌊(i + sx)/T⌋ is
//! the tile column of raster column i and g(j) = ⌊(j + sy)/T⌋ the tile row
//! of raster row j. For a rectangle, every tile row from g(y0) to
//! g(y1 − 1) holds entries in tile columns f(x0) and f(x1), the tile
//! columns strictly between hold V ≠ 0 and no entry, and nothing else has
//! an entry or V ≠ 0. So it has
//!
//!     rows  = g(y1 − 1) − g(y0) + 1
//!     edge  = rows · (2 if f(x0) ≠ f(x1), else 1)
//!     span  = rows · max(0, f(x1) − f(x0) − 1).

use std::collections::BTreeMap;

use spinext_core::{
    Color, Error, FillRule, Frame, Group, Instance, PreparedFill, RasterId, Rect, Renderer,
    Segment, SurfaceSize, Target, TileSize, in_written_set, prepare,
};
use spinext_cpu::CpuRenderer;
use spinext_cpu::counters::{FrameCounts, RasterCounts};
use spinext_testkit::generate;

use TileSize::{T4, T8, T16};

// ------------------------------------------------------------------ shapes

/// Subpixels per pixel (R2).
const S: i32 = 32;

fn fill(segments: Vec<Segment>, rule: FillRule) -> PreparedFill {
    PreparedFill { segments, rule }
}

/// The clockwise rectangle [x0, x1) × [y0, y1), in pixels: top edge
/// rightward, right edge down, bottom edge leftward, left edge up.
fn rect(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<Segment> {
    let (x0, y0, x1, y1) = (x0 * S, y0 * S, x1 * S, y1 * S);
    vec![
        Segment::new(x0, y0, x1, y0),
        Segment::new(x1, y0, x1, y1),
        Segment::new(x1, y1, x0, y1),
        Segment::new(x0, y1, x0, y0),
    ]
}

/// The same rectangle wound the other way: its right edge goes up
/// (cover −32 at column x1) and its left edge down (+32 at column x0).
fn rect_ccw(x0: i32, y0: i32, x1: i32, y1: i32) -> Vec<Segment> {
    rect(x0, y0, x1, y1)
        .into_iter()
        .rev()
        .map(Segment::reversed)
        .collect()
}

/// [3, 40) × [2, 21): wide enough to have span tiles at every T.
fn wide() -> PreparedFill {
    fill(rect(3, 2, 40, 21), FillRule::NonZero)
}

/// [5, 7) × [3, 5): narrower than every tile size.
fn narrow() -> PreparedFill {
    fill(rect(5, 3, 7, 5), FillRule::NonZero)
}

/// The outer rectangle [0, 40) × [0, 24) with the inner one
/// [8, 32) × [4, 20), wound the same way as the outer (`same`) or the
/// opposite way.
fn ring(same: bool, rule: FillRule) -> PreparedFill {
    let inner = if same {
        rect(8, 4, 32, 20)
    } else {
        rect_ccw(8, 4, 32, 20)
    };
    fill([rect(0, 0, 40, 24), inner].concat(), rule)
}

/// Example 9.2's prepared triangle.
fn triangle_9_2() -> PreparedFill {
    fill(
        vec![
            Segment::new(16, 8, 147, 58),
            Segment::new(147, 58, 16, 58),
            Segment::new(16, 58, 16, 8),
        ],
        FillRule::NonZero,
    )
}

/// A thin triangle whose slanted edge drops one subpixel over 100: three
/// of its pieces have ya = yb.
fn shallow() -> PreparedFill {
    fill(
        vec![
            Segment::new(0, 0, 100, 1),
            Segment::new(100, 1, 0, 1),
            Segment::new(0, 1, 0, 0),
        ],
        FillRule::NonZero,
    )
}

/// A right triangle whose hypotenuse passes through the lattice point
/// (32, 32), where a row cut and a column cut coincide.
fn lattice() -> PreparedFill {
    fill(
        vec![
            Segment::new(0, 0, 64, 64),
            Segment::new(64, 64, 0, 64),
            Segment::new(0, 64, 0, 0),
        ],
        FillRule::NonZero,
    )
}

/// A one-subpixel square, [31, 32) × [0, 1) in subpixels: its one pixel
/// with V ≠ 0 has coverage 0.
fn speck() -> PreparedFill {
    fill(
        vec![
            Segment::new(31, 0, 32, 0),
            Segment::new(32, 0, 32, 1),
            Segment::new(32, 1, 31, 1),
            Segment::new(31, 1, 31, 0),
        ],
        FillRule::NonZero,
    )
}

/// One edge traversed down and back up: pieces that cancel.
fn cancelling() -> PreparedFill {
    fill(
        vec![Segment::new(0, 0, 0, 32), Segment::new(0, 32, 0, 0)],
        FillRule::NonZero,
    )
}

/// [2, 10) × [1, 7): the shape of the placement tests.
fn placed_rect() -> PreparedFill {
    fill(rect(2, 1, 10, 7), FillRule::NonZero)
}

fn instance(raster: RasterId, dx: i32, dy: i32, clip: Rect, group: u32) -> Instance {
    Instance {
        raster,
        dx,
        dy,
        color: Color::WHITE,
        opacity: 255,
        clip,
        group,
    }
}

/// A frame of `size` holding `instances` with damage `damage`.
fn frame_of(
    size: SurfaceSize,
    groups: Vec<Group>,
    instances: Vec<Instance>,
    damage: &[Rect],
) -> Frame {
    let mut frame = Frame::new(size, Color::TRANSPARENT);
    frame.groups = groups;
    frame.instances = instances;
    frame.damage = damage.to_vec();
    frame
}

/// The counts of `frame` with its own damage list, which the tests always
/// pass as `frame_counts`' damage too.
fn counts(r: &CpuRenderer, frame: &Frame, tile: TileSize) -> FrameCounts {
    r.frame_counts(frame, &frame.damage, tile).unwrap()
}

// ------------------------------------------------------------- per raster

#[test]
#[ignore = "s2-3"]
fn raster_counts_of_hand_counted_shapes() {
    let cases: [(&str, PreparedFill, RasterCounts); 13] = [
        // Rectangle [3, 40) × [2, 21): 4 segments. The right edge runs
        // y = 64 to 672 with row cuts at the 18 multiples of 32 strictly
        // between, so 19 pieces; the left edge likewise 19; the two
        // horizontal segments none (R23): 38 pieces. Entries: columns 3
        // and 40 of rows 2..=20: 2·19 = 38.
        (
            "wide",
            wide(),
            RasterCounts {
                segments: 4,
                pieces: 38,
                entries: 38,
            },
        ),
        // [5, 7) × [3, 5): each vertical edge has one row cut (y = 128),
        // so 2 pieces: 4 pieces; entries (5, 3), (5, 4), (7, 3), (7, 4).
        (
            "narrow",
            narrow(),
            RasterCounts {
                segments: 4,
                pieces: 4,
                entries: 4,
            },
        ),
        // Ring: 8 segments. Outer vertical edges 24 rows each: 48 pieces,
        // entries in columns 0 and 40 of rows 0..=23 (48). Inner vertical
        // edges 16 rows each: 32 pieces, entries in columns 8 and 32 of
        // rows 4..=19 (32), distinct from the outer ones. 80 and 80 for
        // either winding of the inner rectangle; the fill rule does not
        // enter the raster value (R29).
        (
            "ring, opposite, NonZero",
            ring(false, FillRule::NonZero),
            RasterCounts {
                segments: 8,
                pieces: 80,
                entries: 80,
            },
        ),
        (
            "ring, opposite, EvenOdd",
            ring(false, FillRule::EvenOdd),
            RasterCounts {
                segments: 8,
                pieces: 80,
                entries: 80,
            },
        ),
        (
            "ring, same, NonZero",
            ring(true, FillRule::NonZero),
            RasterCounts {
                segments: 8,
                pieces: 80,
                entries: 80,
            },
        ),
        (
            "ring, same, EvenOdd",
            ring(true, FillRule::EvenOdd),
            RasterCounts {
                segments: 8,
                pieces: 80,
                entries: 80,
            },
        ),
        // Example 9.2: 3 segments. (16, 8)→(147, 58) has 5 cut points
        // (columns 32, 64, 96, 128 and row 32), so 6 pieces; the
        // horizontal (147, 58)→(16, 58) none; (16, 58)→(16, 8) one row cut,
        // 2 pieces: 8. Its raster value lists 7 pixels.
        (
            "triangle 9.2",
            triangle_9_2(),
            RasterCounts {
                segments: 3,
                pieces: 8,
                entries: 7,
            },
        ),
        // (0, 0)→(100, 1): no row cut (no multiple of 32 strictly between
        // y = 0 and 1). Column cuts X = 32, 64, 96 at
        // y = rhu(X, 100) = ⌊(2X + 100)/200⌋ = 0, 1, 1. Pieces
        // (0, 0)→(32, 0), (32, 0)→(64, 1), (64, 1)→(96, 1),
        // (96, 1)→(100, 1): 4, of which three have ya = yb and contribute
        // nothing (R26) but still count. The one that contributes: px =
        // ⌊96/64⌋ = 1, py = 0, la = 0, lb = 32, cover 1, area 32.
        // (100, 1)→(0, 1) horizontal: none. (0, 1)→(0, 0): no cut, one
        // piece, px = 0, cover −1, area 0. Pieces 5; entries (0, 0) =
        // (−1, 0) and (1, 0) = (1, 32): 2.
        (
            "shallow",
            shallow(),
            RasterCounts {
                segments: 3,
                pieces: 5,
                entries: 2,
            },
        ),
        // (0, 0)→(64, 64): row cut Y = 32 at x = rhu(64·32, 64) = 32 and
        // column cut X = 32 at y = 32 have the same parameter 1/2: one cut
        // point (R24), 2 pieces: (0, 0, cover 32, area 32·32 = 1024) and
        // (1, 1, 32, 1024). (64, 64)→(0, 64) horizontal. (0, 64)→(0, 0):
        // row cut at y = 32, pieces (0, 1, −32, 0) and (0, 0, −32, 0).
        // Pieces 4. Raster value (0, 0) = (0, 1024): cover 0 but area not,
        // so an entry; (1, 1) = (32, 1024); (0, 1) = (−32, 0). Entries 3.
        (
            "lattice",
            lattice(),
            RasterCounts {
                segments: 3,
                pieces: 4,
                entries: 3,
            },
        ),
        // Two horizontal segments, and two one-subpixel vertical ones with
        // no cut: (32, 0)→(32, 1) gives (1, 0, 1, 0) (px = ⌊64/64⌋ = 1,
        // la = lb = 0); (31, 1)→(31, 0) gives (0, 0, −1, −62) (px =
        // ⌊62/64⌋ = 0, la = lb = 31, area −1·62). Pieces 2, entries 2.
        (
            "speck",
            speck(),
            RasterCounts {
                segments: 4,
                pieces: 2,
                entries: 2,
            },
        ),
        // Each segment is one piece in pixel (0, 0), covers +32 and −32,
        // areas 0: 2 pieces summing to (0, 0), so no entry.
        (
            "cancelling",
            cancelling(),
            RasterCounts {
                segments: 2,
                pieces: 2,
                entries: 0,
            },
        ),
        // R22: no segments.
        (
            "empty",
            PreparedFill::default(),
            RasterCounts {
                segments: 0,
                pieces: 0,
                entries: 0,
            },
        ),
        // [2, 10) × [1, 7): 6 rows, 6 pieces per vertical edge; entries
        // in columns 2 and 10.
        (
            "placed rect",
            placed_rect(),
            RasterCounts {
                segments: 4,
                pieces: 12,
                entries: 12,
            },
        ),
    ];
    let mut r = CpuRenderer::new();
    for (name, f, expected) in cases {
        let id = r.rasterize(&f).unwrap();
        assert_eq!(r.raster_counts(id), Some(expected), "{name}");
    }
}

#[test]
#[ignore = "s2-3"]
fn unknown_rasters_have_no_counts() {
    let mut r = CpuRenderer::new();
    let id = r.rasterize(&narrow()).unwrap();
    r.release(id).unwrap();
    assert_eq!(r.raster_counts(id), None);
    assert_eq!(r.raster_tiles(id, TileSize::T4, 0, 0), None);
    assert_eq!(r.raster_counts(RasterId(99)), None);
    assert_eq!(r.raster_tiles(RasterId(99), TileSize::T16, 15, 15), None);
}

/// (T, sx, sy, edge tiles, span tiles).
type TileCase = (TileSize, u32, u32, u64, u64);

/// Checks `raster_tiles` of `f` against `cases`, and that `keys` is their
/// sum.
#[track_caller]
fn check_tiles(name: &str, f: PreparedFill, cases: &[TileCase]) {
    let mut r = CpuRenderer::new();
    let id = r.rasterize(&f).unwrap();
    for &(tile, sx, sy, edge, span) in cases {
        let t = r.raster_tiles(id, tile, sx, sy).unwrap();
        let at = format!("{name} {tile:?} shift ({sx}, {sy})");
        assert_eq!(t.edge_tiles, edge, "edge tiles, {at}");
        assert_eq!(t.span_tiles, span, "span tiles, {at}");
        assert_eq!(t.keys(), edge + span, "keys, {at}");
    }
}

#[test]
#[ignore = "s2-3"]
fn tiles_of_a_wide_rectangle() {
    // [3, 40) × [2, 21), with the module's formula: x0 = 3, x1 = 40,
    // y0 = 2, y1 − 1 = 20.
    #[rustfmt::skip]
    let cases = [
        // f(3) = 0, f(40) = 10; g(2) = 0, g(20) = 5: 6 rows.
        // edge 6·2, span 6·9.
        (T4, 0, 0, 12, 54),
        // f(3) = ⌊4/4⌋ = 1, f(40) = ⌊41/4⌋ = 10; 6 rows. span 6·8.
        (T4, 1, 0, 12, 48),
        // f = 0, 10; g(2) = ⌊5/4⌋ = 1, g(20) = ⌊23/4⌋ = 5: 5 rows.
        (T4, 0, 3, 10, 45),
        // f(3) = ⌊6/4⌋ = 1, f(40) = ⌊43/4⌋ = 10; 5 rows as above.
        (T4, 3, 3, 10, 40),
        // f(3) = 0, f(40) = 5; g(2) = 0, g(20) = 2: 3 rows. span 3·4.
        (T8, 0, 0, 6, 12),
        // f(3) = ⌊4/8⌋ = 0, f(40) = ⌊41/8⌋ = 5; 3 rows.
        (T8, 1, 0, 6, 12),
        // g(2) = ⌊5/8⌋ = 0, g(20) = ⌊23/8⌋ = 2: 3 rows; f = 0, 5.
        (T8, 0, 3, 6, 12),
        // f(3) = ⌊10/8⌋ = 1, f(40) = ⌊47/8⌋ = 5; g(2) = ⌊9/8⌋ = 1,
        // g(20) = ⌊27/8⌋ = 3: 3 rows. span 3·3.
        (T8, 7, 7, 6, 9),
        // f(3) = 0, f(40) = 2; g(2) = 0, g(20) = 1: 2 rows. span 2·1.
        (T16, 0, 0, 4, 2),
        // f(40) = ⌊41/16⌋ = 2; as above.
        (T16, 1, 0, 4, 2),
        // g(2) = 0, g(20) = ⌊23/16⌋ = 1: 2 rows.
        (T16, 0, 3, 4, 2),
        // f(3) = ⌊18/16⌋ = 1, f(40) = ⌊55/16⌋ = 3; g(2) = ⌊17/16⌋ = 1,
        // g(20) = ⌊35/16⌋ = 2: 2 rows. span 2·1.
        (T16, 15, 15, 4, 2),
    ];
    check_tiles("wide", wide(), &cases);
}

#[test]
#[ignore = "s2-3"]
fn tiles_of_a_rectangle_narrower_than_a_tile() {
    // [5, 7) × [3, 5): x0 = 5, x1 = 7, y0 = 3, y1 − 1 = 4. Where
    // f(5) ≠ f(7) the tile holding only column 7 is an edge tile though
    // V = 0 in all of it: it holds entries.
    #[rustfmt::skip]
    let cases = [
        // f(5) = f(7) = 1; g(3) = 0, g(4) = 1: 2 rows, 1 column.
        (T4, 0, 0, 2, 0),
        // f(5) = ⌊6/4⌋ = 1, f(7) = ⌊8/4⌋ = 2: 2 columns, 2 rows.
        (T4, 1, 0, 4, 0),
        // f = 1, 1; g(3) = ⌊6/4⌋ = 1, g(4) = ⌊7/4⌋ = 1: 1 row.
        (T4, 0, 3, 1, 0),
        // f(5) = ⌊8/4⌋ = 2, f(7) = ⌊10/4⌋ = 2; g = 1, 1.
        (T4, 3, 3, 1, 0),
        // f = 0, 0; g = 0, 0.
        (T8, 0, 0, 1, 0),
        // f(5) = 0, f(7) = ⌊8/8⌋ = 1; g = 0, 0.
        (T8, 1, 0, 2, 0),
        // g(3) = ⌊6/8⌋ = 0, g(4) = 0; f = 0, 0.
        (T8, 0, 3, 1, 0),
        // f(5) = ⌊12/8⌋ = 1, f(7) = ⌊14/8⌋ = 1; g(3) = ⌊10/8⌋ = 1,
        // g(4) = ⌊11/8⌋ = 1.
        (T8, 7, 7, 1, 0),
        (T16, 0, 0, 1, 0),
        // f(7) = ⌊8/16⌋ = 0.
        (T16, 1, 0, 1, 0),
        (T16, 0, 3, 1, 0),
        // f(5) = ⌊20/16⌋ = 1, f(7) = ⌊22/16⌋ = 1; g(3) = ⌊18/16⌋ = 1,
        // g(4) = ⌊19/16⌋ = 1.
        (T16, 15, 15, 1, 0),
    ];
    check_tiles("narrow", narrow(), &cases);
}

#[test]
#[ignore = "s2-3"]
fn tiles_of_triangle_9_2() {
    // Entries (example 9.2): row 0 at columns 0, 1, 2; row 1 at 0, 2, 3, 4.
    // V ≠ 0 without an entry only at (1, 1) (V = −1664), and every tile
    // holding (1, 1) also holds (0, 1) or (2, 1) for these shifts, so
    // there are no span tiles. Edge tiles are the distinct
    // (f(i), g(j)) over the entries.
    #[rustfmt::skip]
    let cases = [
        // f: columns 0..=3 → 0, 4 → 1; g: rows 0, 1 → 0. Tiles (0, 0)
        // and (1, 0) (from (4, 1)).
        (T4, 0, 0, 2, 0),
        // f(i) = ⌊(i + 1)/4⌋: 0..=2 → 0, 3, 4 → 1; one tile row.
        (T4, 1, 0, 2, 0),
        // g(j) = ⌊(j + 3)/4⌋: row 0 → 0, row 1 → 1. Row 0's entries are
        // in tile column 0; row 1's in 0 and 1 (from (4, 1)). Tile (1, 0)
        // holds only (4, 0), V = 0 there and no entry: not a key.
        (T4, 0, 3, 3, 0),
        // f(i) = ⌊(i + 3)/4⌋: 0 → 0, 1..=4 → 1; g: 0 → 0, 1 → 1. All
        // four tiles hold entries: (0, 0), (1, 0), (0, 1), (2, 1).
        (T4, 3, 3, 4, 0),
        // Everything in tile (0, 0).
        (T8, 0, 0, 1, 0),
        (T8, 1, 0, 1, 0),
        (T8, 0, 3, 1, 0),
        // f(i) = ⌊(i + 7)/8⌋: 0 → 0, 1..=4 → 1; g: 0 → 0, 1 → 1. Four
        // tiles, each with an entry as for (T4, 3, 3).
        (T8, 7, 7, 4, 0),
        (T16, 0, 0, 1, 0),
        (T16, 1, 0, 1, 0),
        (T16, 0, 3, 1, 0),
        // f(i) = ⌊(i + 15)/16⌋: 0 → 0, 1..=4 → 1; g(1) = 1.
        (T16, 15, 15, 4, 0),
    ];
    check_tiles("triangle 9.2", triangle_9_2(), &cases);
}

// The ring: outer [0, 40) × [0, 24), inner [8, 32) × [4, 20). Entries are
// in columns 0 and 40 of rows 0..=23, and in columns 8 and 32 of rows
// 4..=19, for either winding. Write R for the number of tile rows
// g(0)..=g(23), Ri for g(4)..=g(19).
//
// - Same winding: V = −2048 on the ring and −4096 in the hole (pixels
//   [8, 32) × [4, 20)), so V ≠ 0 on all of [0, 40) × [0, 24). The keys
//   are every tile of columns f(0)..=f(40) and rows g(0)..=g(23).
// - Opposite winding: V = 0 in the hole (inner covers +32 at column 8 and
//   −32 at column 32 cancel the outer's −32 at column 0). Tiles with no
//   entry whose pixels inside [0, 40) × [0, 24) all lie in the hole are
//   not keys: those are the tile columns strictly between f(8) and f(32)
//   (their pixels lie within [9, 31]) times the tile rows whose pixels
//   within [0, 23] all lie in [4, 19].
//
// Edge tiles are the same for both: R·|{f(0), f(40)}| +
// Ri·|{f(8), f(32)} \ {f(0), f(40)}|. Under EvenOdd with the same
// winding the hole has coverage 0 (|V| = 4096 folds to 0, R33), yet its
// tiles are span tiles: COUNTERS.md defines them by V, not coverage.
// Under NonZero with the same winding the hole is filled (|V| ≥ 2048).
// The fill rule does not enter the counts, so both rules give the same.

#[test]
#[ignore = "s2-3"]
fn tiles_of_a_ring_wound_the_same_way() {
    #[rustfmt::skip]
    let cases = [
        // f(0) = 0, f(8) = 2, f(32) = 8, f(40) = 10: 11 columns.
        // g(0) = 0, g(4) = 1, g(19) = 4, g(23) = 5: R = 6, Ri = 4.
        // Keys 66; edge 6·2 + 4·2 = 20; span 46.
        (T4, 0, 0, 20, 46),
        // f(0) = 0, f(8) = ⌊9/4⌋ = 2, f(32) = ⌊33/4⌋ = 8,
        // f(40) = ⌊41/4⌋ = 10: as above.
        (T4, 1, 0, 20, 46),
        // Columns as (T4, 0, 0). g(0) = 0, g(4) = ⌊7/4⌋ = 1,
        // g(19) = ⌊22/4⌋ = 5, g(23) = ⌊26/4⌋ = 6: R = 7, Ri = 5.
        // Keys 77; edge 14 + 10 = 24; span 53.
        (T4, 0, 3, 24, 53),
        // f(0) = 0, f(8) = ⌊11/4⌋ = 2, f(32) = ⌊35/4⌋ = 8,
        // f(40) = ⌊43/4⌋ = 10; rows as (T4, 0, 3).
        (T4, 3, 3, 24, 53),
        // f(0) = 0, f(8) = 1, f(32) = 4, f(40) = 5: 6 columns. g(0) = 0,
        // g(4) = 0, g(19) = 2, g(23) = 2: R = 3, Ri = 3. Keys 18;
        // edge 6 + 6 = 12; span 6.
        (T8, 0, 0, 12, 6),
        // f(8) = ⌊9/8⌋ = 1, f(32) = ⌊33/8⌋ = 4, f(40) = ⌊41/8⌋ = 5.
        (T8, 1, 0, 12, 6),
        // g(4) = ⌊7/8⌋ = 0, g(19) = ⌊22/8⌋ = 2, g(23) = ⌊26/8⌋ = 3:
        // R = 4, Ri = 3. Keys 24; edge 8 + 6 = 14; span 10.
        (T8, 0, 3, 14, 10),
        // f(0) = 0, f(8) = ⌊15/8⌋ = 1, f(32) = ⌊39/8⌋ = 4,
        // f(40) = ⌊47/8⌋ = 5. g(0) = 0, g(4) = ⌊11/8⌋ = 1,
        // g(19) = ⌊26/8⌋ = 3, g(23) = ⌊30/8⌋ = 3: R = 4, Ri = 3.
        // Keys 24; edge 14; span 10.
        (T8, 7, 7, 14, 10),
        // f(0) = f(8) = 0, f(32) = f(40) = 2: 3 columns. g(0) = g(4) = 0,
        // g(19) = g(23) = 1: R = 2. Keys 6; edge 2·2 + 0 = 4; span 2.
        (T16, 0, 0, 4, 2),
        // f(32) = ⌊33/16⌋ = 2, f(40) = ⌊41/16⌋ = 2: as above.
        (T16, 1, 0, 4, 2),
        // g(19) = ⌊22/16⌋ = 1, g(23) = ⌊26/16⌋ = 1: as above.
        (T16, 0, 3, 4, 2),
        // f(0) = 0, f(8) = ⌊23/16⌋ = 1, f(32) = ⌊47/16⌋ = 2,
        // f(40) = ⌊55/16⌋ = 3: 4 columns. g(0) = 0, g(4) = ⌊19/16⌋ = 1,
        // g(19) = ⌊34/16⌋ = 2, g(23) = ⌊38/16⌋ = 2: R = 3, Ri = 2.
        // Keys 12; edge 3·2 + 2·2 = 10; span 2.
        (T16, 15, 15, 10, 2),
    ];
    check_tiles("ring, same, NonZero", ring(true, FillRule::NonZero), &cases);
    check_tiles("ring, same, EvenOdd", ring(true, FillRule::EvenOdd), &cases);
}

#[test]
#[ignore = "s2-3"]
fn tiles_of_a_ring_with_a_hole() {
    // As the same-winding ring, less the hole tiles: span = (same-winding
    // span) − (hole columns) · (hole rows), edge unchanged. A tile row r
    // covers pixel rows [rT − sy, rT − sy + T − 1].
    #[rustfmt::skip]
    let cases = [
        // Hole columns strictly between f(8) = 2 and f(32) = 8: 3..=7, 5.
        // Hole rows [4r, 4r + 3] ⊆ [4, 19]: r = 1..=4, 4. 46 − 20 = 26.
        (T4, 0, 0, 20, 26),
        // Columns 3..=7 (column 3 is pixels [11, 14], column 7 [27, 30]);
        // rows as above. 46 − 20.
        (T4, 1, 0, 20, 26),
        // Columns 3..=7. Rows [4r − 3, 4r]: r = 1 is [1, 4], not in the
        // hole; r = 2, 3, 4 are [5, 8], [9, 12], [13, 16]; r = 5 is
        // [17, 20], and 20 is ring. 3 rows. 53 − 15 = 38.
        (T4, 0, 3, 24, 38),
        // Columns 3..=7 (column 3 is [9, 12], column 7 [25, 28]); rows
        // as (T4, 0, 3). 53 − 15.
        (T4, 3, 3, 24, 38),
        // Columns strictly between 1 and 4: 2, 3. Rows [8r, 8r + 7]: only
        // r = 1, [8, 15]. 6 − 2 = 4.
        (T8, 0, 0, 12, 4),
        // Columns 2 ([15, 22]) and 3 ([23, 30]); row r = 1. 6 − 2.
        (T8, 1, 0, 12, 4),
        // Columns 2, 3. Rows [8r − 3, 8r + 4]: r = 0 is [0, 4] within the
        // ring's rows, r = 1 is [5, 12] (in), r = 2 is [13, 20] (20 is
        // ring), r = 3 is [21, 23] (ring). 1 row. 10 − 2 = 8.
        (T8, 0, 3, 14, 8),
        // Columns 2 ([9, 16]) and 3 ([17, 24]). Rows [8r − 7, 8r]: r = 1
        // [1, 8] no, r = 2 [9, 16] yes, r = 3 [17, 23] no. 10 − 2 = 8.
        (T8, 7, 7, 14, 8),
        // Column 1 ([16, 31]) lies strictly between f(8) = 0 and
        // f(32) = 2, but no tile row lies within [4, 19]: r = 0 includes
        // ring row 0, r = 1 ring row 23. Span 2 as for the same winding.
        (T16, 0, 0, 4, 2),
        (T16, 1, 0, 4, 2),
        // Rows [16r − 3, 16r + 12]: r = 0 includes ring rows 0..=3, r = 1
        // ring rows 20..=23. No hole tile.
        (T16, 0, 3, 4, 2),
        // f(8) = 1, f(32) = 2: no column strictly between. The two span
        // tiles are (1, 0) and (2, 0), which hold only pixel row 0, in
        // the ring.
        (T16, 15, 15, 10, 2),
    ];
    check_tiles(
        "ring, opposite, NonZero",
        ring(false, FillRule::NonZero),
        &cases,
    );
    check_tiles(
        "ring, opposite, EvenOdd",
        ring(false, FillRule::EvenOdd),
        &cases,
    );
}

#[test]
#[ignore = "s2-3"]
fn tiles_of_fills_without_entries() {
    // The cancelling fill has pieces but no entry, and V = 0 everywhere
    // (every cover is 0); the empty fill has nothing. Neither has a key.
    for (name, f) in [
        ("cancelling", cancelling()),
        ("empty", PreparedFill::default()),
    ] {
        let mut cases = Vec::new();
        for tile in TileSize::ALL {
            let t = tile.pixels();
            for (sx, sy) in [(0, 0), (1, 0), (0, 3), (t - 1, t - 1)] {
                cases.push((tile, sx, sy, 0, 0));
            }
        }
        check_tiles(name, f, &cases);
    }
}

// ------------------------------------------------------------ placed tiles

/// The placement fields of one frame's counts with whole-surface damage.
#[derive(Debug, PartialEq, Eq)]
struct Placed {
    keys: u64,
    edge: u64,
    span: u64,
    entries: u64,
    instances: u64,
}

/// The placement counts of [`placed_rect`] as the lone instance of a
/// 24 × 16 surface at T = 4, with whole-surface damage. Also checks that
/// the whole-surface damage figures equal the `_all` ones.
fn placed(dx: i32, dy: i32, clip: Rect) -> Placed {
    let mut r = CpuRenderer::new();
    let id = r.rasterize(&placed_rect()).unwrap();
    let size = SurfaceSize::new(24, 16);
    let frame = frame_of(
        size,
        vec![],
        vec![instance(id, dx, dy, clip, 0)],
        &[Rect::of_surface(size)],
    );
    let c = counts(&r, &frame, T4);
    assert_eq!(c.keys_damage, c.keys_all);
    assert_eq!(c.instances_damage, c.instances_all);
    Placed {
        keys: c.keys_all,
        edge: c.edge_keys,
        span: c.span_keys,
        entries: c.entries_read,
        instances: c.instances_all,
    }
}

// The placed rectangle is [2, 10) × [1, 7): entries in columns 2 and 10
// of rows 1..=6, V ≠ 0 on columns 2..=9. Surface 24 × 16, T = 4: surface
// tiles (0..=5, 0..=3). The tests below place it and find the surface
// tiles directly: surface pixel (i + dx, j + dy) shows raster pixel
// (i, j) (R12), and surface tile (tx, ty) holds surface pixels
// [4tx, 4tx + 3] × [4ty, 4ty + 3].

#[test]
#[ignore = "s2-3"]
fn placed_tile_aligned() {
    // Offset (4, 4), shift (0, 0). Surface pixels [6, 14) × [5, 11);
    // entries in surface columns 6 and 14 of rows 5..=10. Tile columns:
    // 6 → 1 (edge), 8..=11 → 2 (span), 12, 13 → 3, 14 → 3 (edge). Tile
    // rows: 5..=7 → 1, 8..=10 → 2. Keys 3·2 = 6: edge 4, span 2. Entries
    // per edge key: 3 (rows 5..=7 or 8..=10 of one column), 4·3 = 12.
    assert_eq!(
        placed(4, 4, Rect::new(0, 0, 24, 16)),
        Placed {
            keys: 6,
            edge: 4,
            span: 2,
            entries: 12,
            instances: 1
        }
    );
}

#[test]
#[ignore = "s2-3"]
fn placed_not_aligned() {
    // Offset (5, 2), shift (1, 2). Surface pixels [7, 15) × [3, 9);
    // entries in surface columns 7 and 15 of rows 3..=8. Tile columns:
    // 7 → 1 (edge), 8..=11 → 2 (span), 12..=15 → 3 (edge, column 15).
    // Tile rows: 3 → 0, 4..=7 → 1, 8 → 2. Keys 3·3 = 9: edge 6, span 3.
    // Entries: each edge column has 1 + 4 + 1 = 6 over its three tiles,
    // 12.
    assert_eq!(
        placed(5, 2, Rect::new(0, 0, 24, 16)),
        Placed {
            keys: 9,
            edge: 6,
            span: 3,
            entries: 12,
            instances: 1
        }
    );
}

#[test]
#[ignore = "s2-3"]
fn placed_at_a_negative_offset_partly_off_the_surface() {
    // Offset (−5, −3), shift (3, 1). Surface pixels [−3, 5) × [−2, 4);
    // entries in surface columns −3 and 5 of rows −2..=3. Tile column −1
    // and tile row −1 do not meet the surface. Left: tile (0, 0), pixels
    // 0..=3 (raster columns 5..=8, rows 3..=6), no entry, V ≠ 0: span;
    // tile (1, 0), pixels 4..=7, holds column 5 rows 0..=3: edge with 4
    // entries. Tile (2, 0) shows raster columns 13..=16: nothing.
    assert_eq!(
        placed(-5, -3, Rect::new(-100, -100, 100, 100)),
        Placed {
            keys: 2,
            edge: 1,
            span: 1,
            entries: 4,
            instances: 1
        }
    );
}

#[test]
#[ignore = "s2-3"]
fn placed_with_a_clip_through_an_edge_tile() {
    // As `placed_tile_aligned` (keys in tile columns 1, 2, 3 of rows 1,
    // 2), with clips cutting tile column 3 (pixels 12..=15), whose entry
    // column is 14.
    //
    // Clip x < 13: tile column 3 meets it at pixel 12, so all 6 keys stay;
    // the entries of a placed tile are counted before the clip: 12.
    assert_eq!(
        placed(4, 4, Rect::new(0, 0, 13, 16)),
        Placed {
            keys: 6,
            edge: 4,
            span: 2,
            entries: 12,
            instances: 1
        }
    );
    // Clip x < 12: tile column 3 does not meet it; columns 1 and 2 stay.
    // Edge 2 with 3 entries each, span 2.
    assert_eq!(
        placed(4, 4, Rect::new(0, 0, 12, 16)),
        Placed {
            keys: 4,
            edge: 2,
            span: 2,
            entries: 6,
            instances: 1
        }
    );
    // Clip x ≥ 14: only tile column 3 meets it. Inside the clip the
    // instance shows raster columns 10 and 11, where V = 0, yet the tiles
    // are edge tiles: the clip is not applied when deciding the kind.
    assert_eq!(
        placed(4, 4, Rect::new(14, 0, 24, 16)),
        Placed {
            keys: 2,
            edge: 2,
            span: 0,
            entries: 6,
            instances: 1
        }
    );
}

#[test]
#[ignore = "s2-3"]
fn placed_with_an_empty_clip() {
    // x0 ≥ x1 and y0 ≥ y1: no tile meets an empty clip.
    for clip in [Rect::new(5, 0, 5, 16), Rect::new(0, 9, 24, 3)] {
        assert_eq!(
            placed(4, 4, clip),
            Placed {
                keys: 0,
                edge: 0,
                span: 0,
                entries: 0,
                instances: 0
            },
            "{clip:?}"
        );
    }
}

// --------------------------------------------------------------- per frame

/// The frame of the per-frame tests: surface 16 × 12, T = 4, so surface
/// tiles (0..=3, 0..=2), 12 of them. Groups: 1 (parent 0), 2 (parent 1).
/// Instances, with A the rectangle [0, 8) × [0, 4) (entries in columns 0
/// and 8 of rows 0..=3, coverage 255 on its 32 pixels, 0 elsewhere):
///
/// - k0: A at (0, 0), root, clip the surface. Surface pixels
///   [0, 8) × [0, 4). Keys: (0, 0) edge, 4 entries (column 0); (1, 0)
///   span; (2, 0) edge, 4 entries (column 8). Coverage 255 on 32 pixels.
/// - k1: A at (2, 1), group 1, clip [0, 5) × [0, 12). Surface pixels
///   [2, 10) × [1, 5), entries in columns 2 and 10 of rows 1..=4. Tile
///   columns: 2, 3 → 0; 4..=7 → 1; 8..=10 → 2. Tile rows: 1..=3 → 0,
///   4 → 1. Tile column 2 (pixels 8..=11) does not meet the clip. Keys:
///   (0, 0) edge, 3 entries; (1, 0) span; (0, 1) edge, 1 entry; (1, 1)
///   span. Coverage 255 on [2, 5) × [1, 5): 12 pixels, not the 32 it
///   would have without the clip.
/// - k2: the speck at (9, 5), group 2 (depth 2). Entries land on (9, 5)
///   and (10, 5): key (2, 1) edge, 2 entries. Its coverage is 0
///   everywhere: V = −2 at (9, 5) gives ⌊(255·2 + 1024)/2048⌋ = 0, and
///   V = 0 elsewhere. So it has a key and no blend.
/// - k3: A at (12, 8), group 1. Surface pixels [12, 20) × [8, 12), of
///   which [12, 16) × [8, 12) is on the surface. Entries in columns 12
///   (tile 3) and 20 (tile 5, off the surface); tile 4 (span) is off
///   the surface too. Key (3, 2) edge, 4 entries. Coverage 255 on 16
///   surface pixels.
///
/// Contiguity (R15): group 1 holds k1, k2, k3, group 2 holds k2.
fn per_frame(damage: &[Rect]) -> (CpuRenderer, Frame) {
    let mut r = CpuRenderer::new();
    let a = r
        .rasterize(&fill(rect(0, 0, 8, 4), FillRule::NonZero))
        .unwrap();
    let s = r.rasterize(&speck()).unwrap();
    let size = SurfaceSize::new(16, 12);
    let whole = Rect::of_surface(size);
    let frame = frame_of(
        size,
        vec![
            Group {
                parent: 0,
                opacity: 200,
            },
            Group {
                parent: 1,
                opacity: 100,
            },
        ],
        vec![
            instance(a, 0, 0, whole, 0),
            instance(a, 2, 1, Rect::new(0, 0, 5, 12), 1),
            instance(s, 9, 5, whole, 2),
            instance(a, 12, 8, whole, 1),
        ],
        damage,
    );
    (r, frame)
}

/// Checks the fields of the per-frame table that do not depend on D_T.
#[track_caller]
fn check_all_fields(c: &FrameCounts) {
    // Keys: k0 3, k1 4, k2 1, k3 1.
    assert_eq!(c.keys_all, 9, "keys_all");
    assert_eq!(c.sorted_all, 9, "sorted_all");
    // Every instance has a key.
    assert_eq!(c.instances_all, 4, "instances_all");
}

#[test]
#[ignore = "s2-3"]
fn frame_counts_with_whole_surface_damage() {
    let (r, frame) = per_frame(&[Rect::new(0, 0, 16, 12)]);
    let c = counts(&r, &frame, T4);
    check_all_fields(&c);
    // D_T is the whole surface: every key is in it.
    assert_eq!(c.keys_damage, 9, "keys_damage");
    assert_eq!(c.sorted_damage, 9, "sorted_damage");
    assert_eq!(c.instances_damage, 4, "instances_damage");
    // 4 × 3 tiles.
    assert_eq!(c.tiles, 12, "tiles");
    // Keys per tile: (0, 0) k0, k1: 2; (1, 0) k0, k1: 2; (2, 0) k0: 1;
    // (0, 1) k1: 1; (1, 1) k1: 1; (2, 1) k2: 1; (3, 2) k3: 1; the other
    // five: 0. Touched 7; histogram [5, 5, 2] (sum 12, weighted 9).
    assert_eq!(c.tiles_touched, 7, "tiles_touched");
    assert_eq!(c.max_keys_per_tile, 2, "max_keys_per_tile");
    assert_eq!(c.keys_per_tile, vec![5, 5, 2], "keys_per_tile");
    // Edge: k0 2, k1 2, k2 1, k3 1 = 6. Span: k0 1, k1 2 = 3.
    assert_eq!(c.edge_keys, 6, "edge_keys");
    assert_eq!(c.span_keys, 3, "span_keys");
    // Entries: k0 4 + 4, k1 3 + 1, k2 2, k3 4 = 18.
    assert_eq!(c.entries_read, 18, "entries_read");
    // Blends: k0 32, k1 12 (the clip removes 20), k2 0 (coverage rounds
    // to 0 though it has a key), k3 16 = 60. A count of the pixels of
    // keys, or of pixels with V ≠ 0, would differ.
    assert_eq!(c.blends, 60, "blends");
    // k2's chain is (1, 2): two groups open when it is composited.
    assert_eq!(c.max_depth, 2, "max_depth");
}

#[test]
#[ignore = "s2-3"]
fn frame_counts_with_small_damage() {
    // R43 at T = 4: [3, 10) × [4, 6) grows to [0, 12) × [4, 8), tiles
    // (0, 1), (1, 1), (2, 1); [13, 14) × [9, 10) grows to
    // [12, 16) × [8, 12), tile (3, 2). The empty [7, 7) × [7, 9) is
    // ignored.
    let (r, frame) = per_frame(&[
        Rect::new(3, 4, 10, 6),
        Rect::new(13, 9, 14, 10),
        Rect::new(7, 7, 7, 9),
    ]);
    let c = counts(&r, &frame, T4);
    check_all_fields(&c);
    // Keys in D_T: (0, 1) k1 edge; (1, 1) k1 span; (2, 1) k2 edge;
    // (3, 2) k3 edge. k0's keys are all in tile row 0.
    assert_eq!(c.keys_damage, 4, "keys_damage");
    assert_eq!(c.sorted_damage, 4, "sorted_damage");
    assert_eq!(c.instances_damage, 3, "instances_damage");
    assert_eq!(c.tiles, 4, "tiles");
    assert_eq!(c.tiles_touched, 4, "tiles_touched");
    assert_eq!(c.max_keys_per_tile, 1, "max_keys_per_tile");
    assert_eq!(c.keys_per_tile, vec![0, 4], "keys_per_tile");
    assert_eq!(c.edge_keys, 3, "edge_keys");
    assert_eq!(c.span_keys, 1, "span_keys");
    // k1 at (0, 1): 1 (column 2, row 4); k2: 2; k3: 4.
    assert_eq!(c.entries_read, 7, "entries_read");
    // D_T is [0, 12) × [4, 8) ∪ [12, 16) × [8, 12). k0: none of its
    // pixels (rows 0..=3). k1: clipped pixels [2, 5) × [1, 5) in row 4:
    // 3 (without the clip, 8). k2: 0. k3: all 16. Total 19.
    assert_eq!(c.blends, 19, "blends");
    // Instances with a key in D_T: k1 (depth 1), k2 (2), k3 (1).
    assert_eq!(c.max_depth, 2, "max_depth");
}

#[test]
#[ignore = "s2-3"]
fn frame_counts_validates_the_frame_as_render_does() {
    let (mut r, frame) = per_frame(&[Rect::new(0, 0, 16, 12)]);
    // Releasing raster 1 (the speck) makes instance 2 name an unknown
    // raster; render and frame_counts give the same error.
    r.release(frame.instances[2].raster).unwrap();
    let mut target = Target::new(frame.size);
    let render = r.render(&frame, T4, &mut target);
    assert!(matches!(render, Err(Error::UnknownRaster { .. })));
    assert_eq!(
        r.frame_counts(&frame, &frame.damage, T4).unwrap_err(),
        render.unwrap_err()
    );
}

// ------------------------------------------------- render-time translation

/// The translation counts of the square P = [0, 8) × [0, 8) as the lone
/// instance of a 16 × 16 surface at T = 4 with whole-surface damage:
/// (keys_damage, entries_read, source_reads, source_entries_read,
/// carry_reads).
///
/// P's tiles under shift (0, 0): entries in columns 0 and 8 of rows
/// 0..=7, V ≠ 0 on [0, 8) × [0, 8). Raster tile columns 0 (pixels 0..=3,
/// edge), 1 (4..=7, span), 2 (8..=11, edge); rows 0 and 1. Each edge tile
/// holds 4 entries. Every other raster tile is neither.
///
/// Surface tile (tx, ty) moved back by (dx, dy) covers raster pixels
/// [4tx − dx, 4tx − dx + 3] × [4ty − dy, 4ty − dy + 3].
fn translation(dx: i32, dy: i32, clip: Rect) -> [u64; 5] {
    let mut r = CpuRenderer::new();
    let p = r
        .rasterize(&fill(rect(0, 0, 8, 8), FillRule::NonZero))
        .unwrap();
    let size = SurfaceSize::new(16, 16);
    let frame = frame_of(
        size,
        vec![],
        vec![instance(p, dx, dy, clip, 0)],
        &[Rect::of_surface(size)],
    );
    let c = counts(&r, &frame, T4);
    [
        c.keys_damage,
        c.entries_read,
        c.source_reads,
        c.source_entries_read,
        c.carry_reads,
    ]
}

#[test]
#[ignore = "s2-3"]
fn translation_aligned_in_both_axes() {
    // Offset (4, 4). Surface tile (tx, ty) covers raster tile
    // (tx − 1, ty − 1) exactly: 1 source where that is a key, for
    // tx ∈ 1..=3, ty ∈ 1..=2: 6, equal to the keys. Source entries: the
    // two edge columns, 4 each, in 2 rows: 16, equal to entries_read.
    // Carry: raster tile column 0 has no tile to its left; columns 1 and
    // 2 each have one edge tile (column 0) to the left: 0 + 1 + 1 per
    // row, 4.
    assert_eq!(
        translation(4, 4, Rect::new(0, 0, 16, 16)),
        [6, 16, 6, 16, 4]
    );
}

#[test]
#[ignore = "s2-3"]
fn translation_aligned_in_one_axis() {
    // Offset (6, 4). Keys (shift (2, 0)): surface pixels [6, 14) × [4, 12),
    // entries in columns 6 (tile 1) and 14 (tile 3), span tile 2; rows 1,
    // 2: 6 keys, entries 4 per edge key, 16.
    //
    // Sources: surface tile column tx covers raster columns
    // [4tx − 6, 4tx − 3], raster tile columns tx − 2 and tx − 1; rows
    // ty − 1 (ty = 1, 2 have sources). tx = 0: −2, −1, none. tx = 1: −1, 0:
    // only 0, fewer than 2 because tile column −1 is neither an edge nor
    // a span tile. tx = 2: 0, 1. tx = 3: 1, 2. Per row 0 + 1 + 2 + 2 = 5,
    // 10 in all. Source entries per row: tx = 1 column 0 (4), tx = 2
    // column 0 (4), tx = 3 column 2 (4): 12, 24 in all.
    // Carry: tile columns wholly left of the leftmost overlapped one:
    // tx = 1 (leftmost −1) none, tx = 2 (leftmost 0) none, tx = 3
    // (leftmost 1) column 0, an edge tile: 1 per row, 2.
    assert_eq!(
        translation(6, 4, Rect::new(0, 0, 16, 16)),
        [6, 16, 10, 24, 2]
    );
}

#[test]
#[ignore = "s2-3"]
fn translation_aligned_in_neither_axis() {
    // Offset (6, 6). Keys (shift (2, 2)): surface pixels [6, 14) × [6, 14).
    // Tile columns 1 (edge), 2 (span), 3 (edge); tile rows 6, 7 → 1,
    // 8..=11 → 2, 12, 13 → 3. 9 keys, 6 edge; entries of an edge column
    // split 2 + 4 + 2 over its rows: 8 per column, 16.
    //
    // Sources: columns per tx as in `translation_aligned_in_one_axis`:
    // tx = 1 {0}, tx = 2 {0, 1}, tx = 3 {1, 2}. Rows: surface tile row ty
    // covers raster rows [4ty − 6, 4ty − 3], tile rows ty − 2 and ty − 1:
    // ty = 0 none, ty = 1 {0} (row −1 is neither), ty = 2 {0, 1},
    // ty = 3 {1} (raster tile row 2, pixel rows 8..=11, is neither).
    // Every raster tile in columns 0..=2 and rows 0..=1 is a key, so
    // per (tx, ty) the count is columns times rows: (1 + 2 + 2) ·
    // (1 + 2 + 1) = 20. (tx, ty) = (2, 2) reaches the bound of 4;
    // (1, 1) has 1 and (3, 3) has 2, short of 4 because their other
    // neighbours are neither edge nor span tiles.
    // Source entries: each tx overlaps one edge column (0, 0, 2), each
    // edge tile 4 entries, over 1 + 2 + 1 tile rows: 3 · 4 · 4 = 48.
    // Carry: only tx = 3 (leftmost column 1) has a tile to the left,
    // column 0, an edge tile in every overlapped row that exists:
    // ty = 1 one row, ty = 2 two, ty = 3 one: 4.
    assert_eq!(
        translation(6, 6, Rect::new(0, 0, 16, 16)),
        [9, 16, 20, 48, 4]
    );
}

#[test]
#[ignore = "s2-3"]
fn translation_counts_only_tiles_meeting_the_clip() {
    // Offset (6, 6), clip [0, 8) × [0, 16): surface tile columns 0 and 1
    // meet it. Keys: tile column 1 only, edge, rows 1..=3: 3 keys,
    // 2 + 4 + 2 = 8 entries. Sources: tx = 0 none; tx = 1 {column 0}
    // times rows 1 + 2 + 1: 4 reads, 4 edge tiles of 4 entries: 16.
    // Carry: column 0 has nothing to its left: 0.
    assert_eq!(translation(6, 6, Rect::new(0, 0, 8, 16)), [3, 8, 4, 16, 0]);
}

// -------------------------------------------- invariants, generated scenes

/// Seeds of the generated scenes, and their surface.
const SEEDS: [u64; 6] = [1, 2, 3, 5, 8, 13];
const SURFACE: SurfaceSize = SurfaceSize::new(64, 48);

/// The scene of `seed`, rasterized, as a frame, with its rasters' ids.
fn generated(r: &mut CpuRenderer, seed: u64) -> (Frame, Vec<RasterId>) {
    let scene = generate::scene(seed, SURFACE);
    let mut map = BTreeMap::new();
    for (&id, f) in &scene.fills {
        let raster = r.rasterize(&prepare(f).unwrap()).unwrap();
        map.insert(id, raster);
    }
    let frame = scene.to_frame(&map).unwrap();
    (frame, map.into_values().collect())
}

/// Damage lists for the invariants: the whole surface, a few rectangles
/// (one empty, one past the surface), and none.
fn damages() -> [Vec<Rect>; 3] {
    [
        vec![Rect::of_surface(SURFACE)],
        vec![
            Rect::new(5, 3, 13, 4),
            Rect::new(30, 20, 41, 33),
            Rect::new(7, 7, 7, 9),
            Rect::new(60, 40, 90, 70),
        ],
        vec![],
    ]
}

/// The tiles of D_T counted independently: D_T is a union of whole tiles
/// clipped to the surface, so a tile is in it iff its top-left pixel is.
fn tiles_of(damage: &[Rect], tile: TileSize, size: SurfaceSize) -> u64 {
    let t = tile.pixels();
    let mut n = 0;
    for ty in 0..size.height.div_ceil(t) {
        for tx in 0..size.width.div_ceil(t) {
            if in_written_set(damage, tile, size, (tx * t) as i32, (ty * t) as i32) {
                n += 1;
            }
        }
    }
    n
}

#[test]
#[ignore = "s2-3"]
fn invariants_between_counters() {
    for seed in SEEDS {
        let mut r = CpuRenderer::new();
        let (frame, _) = generated(&mut r, seed);
        for tile in TileSize::ALL {
            let whole = r
                .frame_counts(&frame, &[Rect::of_surface(SURFACE)], tile)
                .unwrap();
            for damage in damages() {
                let c = r.frame_counts(&frame, &damage, tile).unwrap();
                let at = format!("seed {seed} {tile:?} {damage:?}");
                assert_eq!(c.keys_all, whole.keys_all, "{at}");
                assert_eq!(c.instances_all, whole.instances_all, "{at}");
                assert!(c.keys_damage <= c.keys_all, "{at}");
                assert!(c.instances_damage <= c.instances_all, "{at}");
                assert_eq!(c.edge_keys + c.span_keys, c.keys_damage, "{at}");
                assert_eq!(c.sorted_all, c.keys_all, "{at}");
                assert_eq!(c.sorted_damage, c.keys_damage, "{at}");
                assert_eq!(c.tiles, tiles_of(&damage, tile, SURFACE), "{at}");
                assert!(c.tiles_touched <= c.tiles, "{at}");
                let h = &c.keys_per_tile;
                assert_eq!(h.len() as u64, c.max_keys_per_tile + 1, "{at}");
                assert_eq!(h.iter().sum::<u64>(), c.tiles, "{at}");
                let weighted: u64 = h.iter().enumerate().map(|(n, &k)| n as u64 * k).sum();
                assert_eq!(weighted, c.keys_damage, "{at}");
                assert_eq!(c.tiles - h[0], c.tiles_touched, "{at}");
                assert!(
                    c.blends
                        <= c.tiles * u64::from(tile.pixels()).pow(2) * frame.instances.len() as u64,
                    "{at}"
                );
            }
            // With whole-surface damage the damage figures are the _all
            // ones.
            assert_eq!(whole.keys_damage, whole.keys_all, "seed {seed} {tile:?}");
            assert_eq!(
                whole.instances_damage, whole.instances_all,
                "seed {seed} {tile:?}"
            );
        }
    }
}

#[test]
#[ignore = "s2-3"]
fn invariant_lone_instance_keys_equal_raster_keys() {
    // keys(T, sx, sy) of a raster equals keys_all of a lone unclipped
    // instance of it at an offset with remainder (sx, sy), on a surface
    // that holds every pixel with an entry or V ≠ 0. For a closed fill
    // (P3) those pixels lie within the bounding box of the entries.
    let mut checked = 0;
    for seed in SEEDS {
        let mut r = CpuRenderer::new();
        let (_, rasters) = generated(&mut r, seed);
        for id in rasters {
            let value = r.raster_value(id).unwrap();
            let Some((i0, i1, j0, j1)) =
                value
                    .iter()
                    .fold(None::<(i32, i32, i32, i32)>, |b, (i, j, _, _)| {
                        Some(match b {
                            None => (i, i, j, j),
                            Some((i0, i1, j0, j1)) => (i0.min(i), i1.max(i), j0.min(j), j1.max(j)),
                        })
                    })
            else {
                continue;
            };
            for tile in TileSize::ALL {
                let t = tile.pixels() as i32;
                for (sx, sy) in [(0, 0), (1, 0), (0, 3), (t - 1, t - 1)] {
                    // dx ≡ sx (mod T) and i0 + dx ≥ 0.
                    let dx = sx - t * i0.div_euclid(t);
                    let dy = sy - t * j0.div_euclid(t);
                    let (w, h) = (i1 + dx + 1, j1 + dy + 1);
                    if w > 8192 || h > 8192 {
                        continue;
                    }
                    let size = SurfaceSize::new(w as u32, h as u32);
                    let frame = frame_of(
                        size,
                        vec![],
                        vec![instance(id, dx, dy, Rect::of_surface(size), 0)],
                        &[Rect::of_surface(size)],
                    );
                    let c = counts(&r, &frame, tile);
                    let k = r.raster_tiles(id, tile, sx as u32, sy as u32).unwrap();
                    let at = format!("seed {seed} {id:?} {tile:?} shift ({sx}, {sy})");
                    assert_eq!(c.keys_all, k.keys(), "{at}");
                    assert_eq!(c.edge_keys, k.edge_tiles, "{at}");
                    assert_eq!(c.span_keys, k.span_tiles, "{at}");
                    assert_eq!(c.entries_read, r.raster_counts(id).unwrap().entries, "{at}");
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 0);
}

#[test]
#[ignore = "s2-3"]
fn invariant_tile_aligned_instances_read_one_source_tile_per_key() {
    for seed in SEEDS {
        let mut r = CpuRenderer::new();
        let (frame, _) = generated(&mut r, seed);
        for tile in TileSize::ALL {
            let t = tile.pixels() as i32;
            let mut aligned = frame.clone();
            for k in &mut aligned.instances {
                k.dx = t * k.dx.div_euclid(t);
                k.dy = t * k.dy.div_euclid(t);
            }
            for damage in damages() {
                let c = r.frame_counts(&aligned, &damage, tile).unwrap();
                let at = format!("seed {seed} {tile:?} {damage:?}");
                assert_eq!(c.source_reads, c.keys_damage, "{at}");
                assert_eq!(c.source_entries_read, c.entries_read, "{at}");
            }
        }
    }
}

#[test]
#[ignore = "s2-3"]
fn invariant_counts_do_not_change_with_rendering() {
    for seed in SEEDS {
        let mut r = CpuRenderer::new();
        let (frame, rasters) = generated(&mut r, seed);
        let before: Vec<_> = TileSize::ALL
            .iter()
            .flat_map(|&tile| damages().map(|d| r.frame_counts(&frame, &d, tile).unwrap()))
            .collect();
        let raster_before: Vec<_> = rasters.iter().map(|&id| r.raster_counts(id)).collect();
        for tile in TileSize::ALL {
            let mut target = Target::new(SURFACE);
            r.render(&frame, tile, &mut target).unwrap();
        }
        let after: Vec<_> = TileSize::ALL
            .iter()
            .flat_map(|&tile| damages().map(|d| r.frame_counts(&frame, &d, tile).unwrap()))
            .collect();
        let raster_after: Vec<_> = rasters.iter().map(|&id| r.raster_counts(id)).collect();
        assert_eq!(before, after, "seed {seed}");
        assert_eq!(raster_before, raster_after, "seed {seed}");
    }
}
