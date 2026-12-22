// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rasterize stage (design/006, "Stage 4"): a fill's segments to
//! pieces (R24 to R26) in a fixed order, the piece sort, and the reduction
//! of each pixel's run of pieces to an entry of the entry list, with the
//! row table and the header.
//!
//! Each step is a function from its input buffer to its output buffer:
//! [`emit_pieces`] (count, scan and emit), [`sort_pieces`], [`reduce`].
//! [`rasterize`] runs all three.

use core::cmp::Ordering;

use spinext_core::layout::{
    BatchItem, Entry, ITEM_CELLS, PIECE_AREA_BIAS, PIECE_COVER_BIAS, PIECE_KEY, PIECE_SORT_LO,
    PIECE_XY_BIAS, RULE_EVEN_ODD, RULE_NON_ZERO, RasterHeader, Segment,
};
use spinext_core::{FillRule, PreparedFill};

/// Subpixels per pixel (R2), as i64.
const SUB: i64 = spinext_core::limits::SUBPIXELS_PER_PIXEL as i64;

/// The rasterize stage's input buffer for a prepared fill: its segments
/// in order, in the `layout` format.
pub fn segments_of(fill: &PreparedFill) -> Vec<Segment> {
    fill.segments
        .iter()
        .map(|s| Segment {
            x0: s.x0,
            y0: s.y0,
            x1: s.x1,
            y1: s.y1,
        })
        .collect()
}

/// Appends [`segments_of`] `fill` to `out`, allocating only when `out`
/// grows past its capacity.
pub fn segments_into(fill: &PreparedFill, out: &mut Vec<Segment>) {
    out.extend(fill.segments.iter().map(|s| Segment {
        x0: s.x0,
        y0: s.y0,
        x1: s.x1,
        y1: s.y1,
    }));
}

/// [`RasterHeader::rule`] for a fill rule.
pub fn rule_word(rule: FillRule) -> u32 {
    match rule {
        FillRule::NonZero => RULE_NON_ZERO,
        FillRule::EvenOdd => RULE_EVEN_ODD,
    }
}

/// ⌊a / b⌋ for b > 0 (R3).
fn floor_div(a: i64, b: i64) -> i64 {
    a.div_euclid(b)
}

/// The integer nearest n / d, ties toward +∞ (R3's rhu).
fn rhu(n: i64, d: i64) -> i64 {
    if d > 0 {
        floor_div(2 * n + d, 2 * d)
    } else {
        rhu(-n, -d)
    }
}

/// A cut point with its parameter num / den along the segment (R24).
#[derive(Clone, Copy)]
struct Cut {
    num: i64,
    den: i64,
    x: i64,
    y: i64,
}

/// The grid lines (multiples of 32) strictly between `from` and `to`, in
/// order from `from`.
fn grid_lines(from: i64, to: i64) -> Vec<i64> {
    let mut out = Vec::new();
    if to > from {
        let mut v = SUB * (floor_div(from, SUB) + 1);
        while v < to {
            out.push(v);
            v += SUB;
        }
    } else {
        let mut v = SUB * floor_div(from - 1, SUB);
        while v > to {
            out.push(v);
            v -= SUB;
        }
    }
    out
}

/// R24, R25: the points of a segment's pieces in order of parameter:
/// its start, its cut points (a row and a column cut at the same
/// parameter counted once), its end.
fn piece_points(s: &Segment) -> Vec<(i64, i64)> {
    let (x0, y0, x1, y1) = (
        i64::from(s.x0),
        i64::from(s.y0),
        i64::from(s.x1),
        i64::from(s.y1),
    );
    let (dx, dy) = (x1 - x0, y1 - y0);
    let rows: Vec<Cut> = grid_lines(y0, y1)
        .into_iter()
        .map(|yy| Cut {
            num: (yy - y0) * dy.signum(),
            den: dy.abs(),
            x: rhu(x0 * (y1 - yy) + x1 * (yy - y0), dy),
            y: yy,
        })
        .collect();
    let cols: Vec<Cut> = grid_lines(x0, x1)
        .into_iter()
        .map(|xx| Cut {
            num: (xx - x0) * dx.signum(),
            den: dx.abs(),
            x: xx,
            y: rhu(y0 * (x1 - xx) + y1 * (xx - x0), dx),
        })
        .collect();
    let mut points = Vec::with_capacity(rows.len() + cols.len() + 2);
    points.push((x0, y0));
    let (mut a, mut b) = (0, 0);
    while a < rows.len() || b < cols.len() {
        let order = match (rows.get(a), cols.get(b)) {
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (Some(r), Some(c)) => (r.num * c.den).cmp(&(c.num * r.den)),
            (None, None) => unreachable!("the loop condition"),
        };
        match order {
            Ordering::Less => {
                points.push((rows[a].x, rows[a].y));
                a += 1;
            }
            Ordering::Greater => {
                points.push((cols[b].x, cols[b].y));
                b += 1;
            }
            Ordering::Equal => {
                // The same lattice point, exact in both coordinates.
                points.push((cols[b].x, rows[a].y));
                a += 1;
                b += 1;
            }
        }
    }
    points.push((x1, y1));
    points
}

/// R26: the pixel, cover and area of the piece (xa, ya) → (xb, yb). A
/// horizontal piece has cover and area 0.
fn piece(xa: i64, ya: i64, xb: i64, yb: i64) -> (i64, i64, i64, i64) {
    let px = floor_div(xa + xb, 2 * SUB);
    let py = floor_div(ya + yb, 2 * SUB);
    let cover = yb - ya;
    let area = cover * ((xa - SUB * px) + (xb - SUB * px));
    (px, py, cover, area)
}

/// A piece as a [`PIECE_KEY`]: each field plus its bias.
pub fn pack_piece(px: i64, py: i64, cover: i64, area: i64) -> u64 {
    let field = |name: &str, v: i64, bias: u32| {
        let biased = v + i64::from(bias);
        debug_assert!(biased >= 0 && biased as u64 <= PIECE_KEY.field(name).mask());
        PIECE_KEY.field(name).put(biased as u64)
    };
    field("py", py, PIECE_XY_BIAS)
        | field("px", px, PIECE_XY_BIAS)
        | field("cover", cover, PIECE_COVER_BIAS)
        | field("area", area, PIECE_AREA_BIAS)
}

/// A [`PIECE_KEY`]'s (px, py, cover, area), biases removed.
pub fn unpack_piece(key: u64) -> (i32, i32, i32, i32) {
    let field = |name: &str, bias: u32| PIECE_KEY.field(name).get(key) as i32 - bias as i32;
    (
        field("px", PIECE_XY_BIAS),
        field("py", PIECE_XY_BIAS),
        field("cover", PIECE_COVER_BIAS),
        field("area", PIECE_AREA_BIAS),
    )
}

/// The count step: the number of pieces of one segment (R25), 0 for a
/// horizontal segment (R23).
pub fn count_pieces(s: &Segment) -> u32 {
    if s.y0 == s.y1 {
        0
    } else {
        (piece_points(s).len() - 1) as u32
    }
}

/// Count, scan and emit: every piece of every segment, segments in
/// order and each segment's pieces in order of parameter, at the
/// position the exclusive scan of the counts gives its segment. Pieces
/// with cover 0 (horizontal pieces of a sloped segment) are emitted too,
/// so the buffer holds R25's pieces, `COUNTERS.md`'s `pieces`.
pub fn emit_pieces(segments: &[Segment]) -> Vec<u64> {
    let counts: Vec<u32> = segments.iter().map(count_pieces).collect();
    let mut starts = Vec::with_capacity(counts.len());
    let mut total = 0usize;
    for &c in &counts {
        starts.push(total);
        total += c as usize;
    }
    let mut out = vec![0u64; total];
    for (s, &start) in segments.iter().zip(&starts) {
        let mut n = 0;
        segment_pieces(s, |px, py, cover, area| {
            out[start + n] = pack_piece(px, py, cover, area);
            n += 1;
        });
    }
    out
}

/// Calls `emit` with (px, py, cover, area) of each piece of `s` in order
/// of parameter (R24 to R26); never for a horizontal segment (R23).
pub(crate) fn segment_pieces(s: &Segment, mut emit: impl FnMut(i64, i64, i64, i64)) {
    if s.y0 == s.y1 {
        return;
    }
    for w in piece_points(s).windows(2) {
        let ((xa, ya), (xb, yb)) = (w[0], w[1]);
        let (px, py, cover, area) = piece(xa, ya, xb, yb);
        emit(px, py, cover, area);
    }
}

// --------------------------------------------------------------- items

/// A segment's major axis (design/008, "Terms"): the axis along which
/// its cells are cut.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MajorAxis {
    /// |x1 − x0| > |y1 − y0|: the major lines are pixel columns.
    X,
    /// |y1 − y0| ≥ |x1 − x0|: the major lines are pixel rows.
    Y,
}

/// The major axis of `s`: y when |y1 − y0| ≥ |x1 − x0|, else x. Defined
/// for every segment; a horizontal one that is not a point has x.
pub fn major_axis(s: &Segment) -> MajorAxis {
    let dx = (i64::from(s.x1) - i64::from(s.x0)).abs();
    let dy = (i64::from(s.y1) - i64::from(s.y0)).abs();
    if dy >= dx { MajorAxis::Y } else { MajorAxis::X }
}

/// The grid lines (multiples of 32) strictly between `from` and `to`, in
/// order from `from`, as the kernels hold them: the first, the step
/// between two, and how many.
#[derive(Clone, Copy)]
struct Lines {
    first: i64,
    step: i64,
    count: u64,
}

fn lines_of(from: i64, to: i64) -> Lines {
    if to > from {
        let first = SUB * (floor_div(from, SUB) + 1);
        let count = if to > first {
            (to - first + SUB - 1) / SUB
        } else {
            0
        };
        Lines {
            first,
            step: SUB,
            count: count as u64,
        }
    } else {
        let first = SUB * floor_div(from - 1, SUB);
        let count = if first > to {
            (first - to + SUB - 1) / SUB
        } else {
            0
        };
        Lines {
            first,
            step: -SUB,
            count: count as u64,
        }
    }
}

/// `s`'s end points as i64: (x0, y0, x1, y1).
fn ends(s: &Segment) -> (i64, i64, i64, i64) {
    (
        i64::from(s.x0),
        i64::from(s.y0),
        i64::from(s.x1),
        i64::from(s.y1),
    )
}

/// The cells of `s` along its major axis: M + 1, M being the multiples
/// of 32 strictly between its end points' major coordinates. 0 for a
/// horizontal segment (R23), which has no pieces and no item; 1 for a
/// segment that crosses no major line.
pub fn cell_count(s: &Segment) -> u32 {
    if s.y0 == s.y1 {
        return 0;
    }
    let (x0, y0, x1, y1) = ends(s);
    let major = match major_axis(s) {
        MajorAxis::Y => lines_of(y0, y1),
        MajorAxis::X => lines_of(x0, x1),
    };
    // Under R7 a segment crosses at most 2^16 lines.
    major.count as u32 + 1
}

/// The state the serial walk of a segment's pieces has where a cell
/// starts (design/008, "The start state").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CellStart {
    /// The point on the major line, as R24 rounds it (the start point
    /// for cell 0): the first point of the cell's first piece.
    pub x: i64,
    /// As `x`.
    pub y: i64,
    /// The major lines consumed: the cell's index.
    pub major: u32,
    /// The minor lines consumed: those whose parameter is at most the
    /// point's, a minor line through the same lattice point included.
    pub minor: u32,
}

/// The walk's state at the start of cell `cell` of `s`, in closed form
/// (design/008's F2): for cell c > 0, with U the major line c − 1, u the
/// major coordinate and v the other, N = v0·(u1 − U) + v1·(U − u0) and
/// d = |u1 − u0| (N negated when u1 < u0), q = ⌊N / d⌋ and r = N − q·d,
/// the point is (U, q + [2r ≥ d]) and the minor lines consumed follow
/// from q, ⌈N / d⌉ and v0 by floors of divisions by 32. Cell 0 starts at
/// (x0, y0) with nothing consumed.
///
/// # Panics
///
/// If `cell` is not below [`cell_count`] of `s`.
pub fn cell_start(s: &Segment, cell: u32) -> CellStart {
    let cells = cell_count(s);
    assert!(cell < cells, "cell {cell} of a segment of {cells} cells");
    let (x0, y0, x1, y1) = ends(s);
    if cell == 0 {
        return CellStart {
            x: x0,
            y: y0,
            major: 0,
            minor: 0,
        };
    }
    let axis = major_axis(s);
    let (u0, v0, u1, v1) = match axis {
        MajorAxis::Y => (y0, x0, y1, x1),
        MajorAxis::X => (x0, y0, x1, y1),
    };
    let major = lines_of(u0, u1);
    let u = major.first + i64::from(cell - 1) * major.step;
    // |N| < 2^43 under R7.
    let mut n = v0 * (u1 - u) + v1 * (u - u0);
    let mut d = u1 - u0;
    if d < 0 {
        n = -n;
        d = -d;
    }
    let q = floor_div(n, d);
    let r = n - q * d;
    let v = q + i64::from(2 * r >= d);
    let minor = match (v1 - v0).signum() {
        1 => floor_div(q, SUB) - floor_div(v0, SUB),
        -1 => {
            let ceil_n = q + i64::from(r != 0);
            floor_div(v0 + SUB - 1, SUB) - floor_div(ceil_n + SUB - 1, SUB)
        }
        _ => 0,
    };
    let (x, y) = match axis {
        MajorAxis::Y => (v, u),
        MajorAxis::X => (u, v),
    };
    CellStart {
        x,
        y,
        major: cell,
        minor: minor as u32,
    }
}

/// Calls `visit` with each point of the item of `cells` cells from cell
/// `first` of `s`, in order of parameter: the start of cell `first`,
/// then the serial walk's cut points (design/006's loop, comparing row
/// and column cuts by products) until the major line ending the item's
/// last cell has been cut, or, for the item holding the segment's last
/// cell, every cut and then (x1, y1). At most 2·`cells` + 1 points.
fn walk_item(s: &Segment, first: u32, cells: u32, mut visit: impl FnMut(i64, i64)) {
    let total = cell_count(s);
    assert!(cells > 0, "an item of no cells");
    assert!(first < total, "cell {first} of a segment of {total} cells");
    let end = u64::from(first) + u64::from(cells);
    let last = end >= u64::from(total);
    let (x0, y0, x1, y1) = ends(s);
    let (dx, dy) = (x1 - x0, y1 - y0);
    let rows = lines_of(y0, y1);
    let cols = lines_of(x0, x1);
    let (den_r, den_c) = (dy.abs(), dx.abs());
    let st = cell_start(s, first);
    let axis = major_axis(s);
    let (mut a, mut b) = match axis {
        MajorAxis::Y => (u64::from(st.major), u64::from(st.minor)),
        MajorAxis::X => (u64::from(st.minor), u64::from(st.major)),
    };
    visit(st.x, st.y);
    for _ in 0..2 * u64::from(cells) {
        let major = match axis {
            MajorAxis::Y => a,
            MajorAxis::X => b,
        };
        if (!last && major >= end) || (a >= rows.count && b >= cols.count) {
            break;
        }
        let yy = rows.first + a as i64 * rows.step;
        let xx = cols.first + b as i64 * cols.step;
        let order = if b >= cols.count {
            Ordering::Less
        } else if a >= rows.count {
            Ordering::Greater
        } else {
            ((yy - y0).abs() * den_c).cmp(&((xx - x0).abs() * den_r))
        };
        match order {
            Ordering::Less => {
                visit(rhu(x0 * (y1 - yy) + x1 * (yy - y0), dy), yy);
                a += 1;
            }
            Ordering::Greater => {
                visit(xx, rhu(y0 * (x1 - xx) + y1 * (xx - x0), dx));
                b += 1;
            }
            Ordering::Equal => {
                // The same lattice point, exact in both coordinates.
                visit(xx, yy);
                a += 1;
                b += 1;
            }
        }
    }
    if last {
        visit(x1, y1);
    }
}

/// The points of the pieces of cells `first` to `first + cells − 1` of
/// `s` (those past its last cell omitted), in order of parameter: the
/// [`cell_start`] of `first`, every cut point after it up to the major
/// line ending the item's last cell (the cut there included), or up to
/// (x1, y1) when the item holds the segment's last cell. Consecutive
/// items share their boundary point, so the points of a segment's items,
/// each item's first point after the first item's dropped, are R25's
/// points of the segment.
///
/// # Panics
///
/// If `cells` is 0 or `first` is not below [`cell_count`] of `s`.
pub fn item_points(s: &Segment, first: u32, cells: u32) -> Vec<(i64, i64)> {
    let mut out = Vec::new();
    walk_item(s, first, cells, |x, y| out.push((x, y)));
    out
}

/// Calls `emit` with (px, py, cover, area) of each piece of the item of
/// `cells` cells starting at cell `first` of `s`, in order of parameter
/// (R26 of consecutive [`item_points`]), walking from [`cell_start`]:
/// at most 2·`cells` pieces, at least 1.
///
/// # Panics
///
/// As [`item_points`].
pub fn item_pieces(s: &Segment, first: u32, cells: u32, mut emit: impl FnMut(i64, i64, i64, i64)) {
    let mut prev: Option<(i64, i64)> = None;
    walk_item(s, first, cells, |x, y| {
        if let Some((xa, ya)) = prev {
            let (px, py, cover, area) = piece(xa, ya, x, y);
            emit(px, py, cover, area);
        }
        prev = Some((x, y));
    });
}

/// The count step of one item: the number of pieces [`item_pieces`]
/// emits for the same arguments.
///
/// # Panics
///
/// As [`item_points`].
pub fn count_item_pieces(s: &Segment, first: u32, cells: u32) -> u32 {
    let mut points = 0u32;
    walk_item(s, first, cells, |_, _| points += 1);
    points - 1
}

// ------------------------------------------------------ anchored walk

/// The anchored walk's divisions have |quotient| < 2^`ANCHOR_QUOTIENT_BITS`
/// for items of at most [`ITEM_CELLS`] cells (see [`anchored_item_points`]).
pub const ANCHOR_QUOTIENT_BITS: u32 = 9;

/// rhu(n, d) (R3) of a numerator measured from an item's anchor: the
/// division the kernel does in 32 bits.
///
/// # Panics
///
/// If d is 0, if |2n + |d|| or 2|d| is not below 2^31, or if the quotient's
/// magnitude is not below 2^`bits`.
fn anchored_rhu(n: i64, d: i64, bits: u32) -> i64 {
    assert!(d != 0, "an anchored cut over 0");
    let (n, d) = if d < 0 { (-n, -d) } else { (n, d) };
    let (a, b) = (2 * n + d, 2 * d);
    assert!(
        a.abs() < 1 << 31 && b < 1 << 31,
        "anchored numerator {a} over {b} exceeds 32 bits"
    );
    let q = floor_div(a, b);
    assert!(
        q.abs() < 1 << bits,
        "anchored quotient {q} exceeds {bits} bits"
    );
    q
}

/// The points of [`item_points`] of the same arguments, every cut point
/// measured from the item's anchor rather than from the segment's start.
///
/// With u the major coordinate, v the other, du = u1 − u0, dv = v1 − v0,
/// d = |du| and s the sign of du, the anchor is a major line U with
/// q and r (0 ≤ r < d) such that the segment passes through
/// (U, q + r / d) exactly: for cell 0, U = u0, q = v0, r = 0; for cell
/// c > 0, U is major line c − 1 and q, r are [`cell_start`]'s quotient
/// and remainder of N / d. The cut of a major line U′ is then
/// v′ = q + rhu(r + s·dv·(U′ − U), d) and the cut of a minor line V′ is
/// u′ = U + rhu(du·(V′ − q) − s·r, dv), each equal to R24's rhu of the
/// full numerator.
///
/// The bound, with B = [`ITEM_CELLS`]: every cut the item walks lies
/// between its first point and its end (the major line ending its last
/// cell, or (x1, y1)), so its exact major coordinate is within
/// 32·cells ≤ 32·B of U (cell 0's first major line is within 32 of u0,
/// and the last cell ends within 32 of its major line). A major cut's
/// numerator is n = r + s·dv·(U′ − U) with 0 ≤ r < d and |dv| ≤ d, so
/// |dv·(U′ − U)| ≤ 32·B·d and |2n + d| < (64·B + 3)·d; a minor cut's
/// exact quotient is u′ − U, within 32·B, so |2n + |dv|| ≤ (64·B + 1)·|dv|.
/// With d ≤ 2^21 under R7 and (64·B + 3)·2^21 < 2^31 (asserted beside
/// [`ITEM_CELLS`]), every numerator 2n + d and divisor 2d fits 32 bits,
/// and the products du·(V′ − q) (which is dv·(u′ − U) + s·r for the
/// exact u′) and dv·(U′ − U), at most (32·B + 1)·2^21, are below 2^30. Every quotient has
/// |rhu| ≤ 32·B + 1, 257 < 2^9 at B = 8. `anchored_rhu()` checks the 32
/// bits and the quotient's bits.
///
/// # Panics
///
/// As [`item_points`], if `cells` exceeds [`ITEM_CELLS`], or if a cut
/// exceeds the bound above.
pub fn anchored_item_points(s: &Segment, first: u32, cells: u32) -> Vec<(i64, i64)> {
    let total = cell_count(s);
    assert!(cells > 0, "an item of no cells");
    assert!(cells <= ITEM_CELLS, "an item of {cells} cells");
    assert!(first < total, "cell {first} of a segment of {total} cells");
    let end = u64::from(first) + u64::from(cells);
    let last = end >= u64::from(total);
    let (x0, y0, x1, y1) = ends(s);
    let (dx, dy) = (x1 - x0, y1 - y0);
    let rows = lines_of(y0, y1);
    let cols = lines_of(x0, x1);
    let (den_r, den_c) = (dy.abs(), dx.abs());
    let st = cell_start(s, first);
    let axis = major_axis(s);
    let (u0, v0, u1, v1) = match axis {
        MajorAxis::Y => (y0, x0, y1, x1),
        MajorAxis::X => (x0, y0, x1, y1),
    };
    let (du, dv) = (u1 - u0, v1 - v0);
    let (d, sign) = (du.abs(), du.signum());
    let (anchor, q, r) = if first == 0 {
        (u0, v0, 0)
    } else {
        let major = lines_of(u0, u1);
        let u = major.first + i64::from(first - 1) * major.step;
        let n = (v0 * (u1 - u) + v1 * (u - u0)) * sign;
        let q = floor_div(n, d);
        (u, q, n - q * d)
    };
    let major_cut =
        |line: i64| q + anchored_rhu(r + sign * dv * (line - anchor), d, ANCHOR_QUOTIENT_BITS);
    let minor_cut =
        |line: i64| anchor + anchored_rhu(du * (line - q) - sign * r, dv, ANCHOR_QUOTIENT_BITS);
    let (mut a, mut b) = match axis {
        MajorAxis::Y => (u64::from(st.major), u64::from(st.minor)),
        MajorAxis::X => (u64::from(st.minor), u64::from(st.major)),
    };
    let mut out = vec![(st.x, st.y)];
    for _ in 0..2 * u64::from(cells) {
        let major = match axis {
            MajorAxis::Y => a,
            MajorAxis::X => b,
        };
        if (!last && major >= end) || (a >= rows.count && b >= cols.count) {
            break;
        }
        let yy = rows.first + a as i64 * rows.step;
        let xx = cols.first + b as i64 * cols.step;
        let order = if b >= cols.count {
            Ordering::Less
        } else if a >= rows.count {
            Ordering::Greater
        } else {
            ((yy - y0).abs() * den_c).cmp(&((xx - x0).abs() * den_r))
        };
        match order {
            Ordering::Less => {
                let x = match axis {
                    MajorAxis::Y => major_cut(yy),
                    MajorAxis::X => minor_cut(yy),
                };
                out.push((x, yy));
                a += 1;
            }
            Ordering::Greater => {
                let y = match axis {
                    MajorAxis::Y => minor_cut(xx),
                    MajorAxis::X => major_cut(xx),
                };
                out.push((xx, y));
                b += 1;
            }
            Ordering::Equal => {
                // The same lattice point, exact in both coordinates.
                out.push((xx, yy));
                a += 1;
                b += 1;
            }
        }
    }
    if last {
        out.push((x1, y1));
    }
    out
}

// --------------------------------------------------------- narrow walk

/// Whether every quantity the walk of `s`'s items computes fits a signed
/// 32-bit integer, so that the kernels may walk it in 32 bits
/// (`walk()` in `rasterize.metal`; research/spinext-gpu-scaling-followup.md,
/// section 7): each coordinate of `s` is at most 2^20 in magnitude (R7's
/// prepared vertex limit) and |x1 − x0|·|y1 − y0| < 2^31, whichever item
/// of `s` is walked. A segment for which this is false keeps the 64-bit
/// walk.
///
/// Why it suffices, with dx = x1 − x0, dy = y1 − y0, u the major
/// coordinate, v the other, d = |u1 − u0| and s the sign of u1 − u0:
/// every grid line a walk visits lies strictly between the end points,
/// so the order test's products |Y − y0|·|dx| and |X − x0|·|dy| are below
/// |dx|·|dy|; a cell's start, written q = v0 + ⌊s·dv·(U − u0) / d⌋ with
/// the same remainder as R24's ⌊N / d⌋ (N = v0·du + dv·(U − u0)), divides
/// |dv·(U − u0)| < |dv|·d; the anchored cuts are 32-bit already (see
/// [`anchored_item_points`]); and coordinates, sums of two coordinates,
/// covers and areas stay below 2^22.
pub fn walk_fits_32(s: &Segment) -> bool {
    const M: i64 = 1 << 20;
    let (x0, y0, x1, y1) = ends(s);
    let in_range = [x0, y0, x1, y1].into_iter().all(|v| (-M..=M).contains(&v));
    in_range && (x1 - x0).abs() * (y1 - y0).abs() < 1 << 31
}

/// Appends the items of `s`, the batch's segment number `segment`, to
/// `out`: as [`segment_items`].
pub(crate) fn push_segment_items(s: &Segment, segment: u32, out: &mut Vec<BatchItem>) {
    let cells = cell_count(s);
    out.extend(
        (0..cells)
            .step_by(ITEM_CELLS as usize)
            .map(|first| BatchItem { segment, first }),
    );
}

/// The items of `s`, the batch's segment number `segment`: ⌈cells / B⌉
/// of them, B being [`spinext_core::layout::ITEM_CELLS`], with `first`
/// 0, B, 2B and so on; none for a horizontal segment.
pub fn segment_items(s: &Segment, segment: u32) -> Vec<BatchItem> {
    let mut out = Vec::new();
    push_segment_items(s, segment, &mut out);
    out
}

/// The piece sort: a stable sort on bits [`PIECE_SORT_LO`] to 63, so a
/// pixel's pieces are adjacent and rows come in order.
pub fn sort_pieces(pieces: &[u64]) -> Vec<u64> {
    let mut sorted = pieces.to_vec();
    spinext_sort::sort_reference(&mut sorted, PIECE_SORT_LO);
    sorted
}

/// A rasterized fill before it enters the pool: its entry list, its row
/// table (relative to its first entry) and its header, whose
/// `entry_base` and `row_base` are 0 until the pool places it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RasterBuffers {
    /// The entries in row-major order.
    pub entries: Vec<Entry>,
    /// `header.rows + 1` row starts.
    pub row_starts: Vec<u32>,
    /// The header.
    pub header: RasterHeader,
}

/// The reduce step: each run of sorted pieces with the same pixel summed
/// into an entry, entries of (0, 0) dropped, `prefix` the running cover
/// sum of the entry's row, then the row table and the header.
///
/// The rows run from the first row with an entry to the last; a raster
/// with no entry has `j0` 0, `rows` 0, `i0` 0 and `i1` −1, and one row
/// start.
pub fn reduce(sorted: &[u64], rule: u32) -> RasterBuffers {
    reduce_runs(
        sorted.len(),
        |n| sorted[n] >> PIECE_SORT_LO,
        |n| unpack_piece(sorted[n]),
        rule,
    )
}

/// [`reduce`] over `len` sorted pieces given by index: `pixel(n)` is
/// equal for the pieces of one pixel and `piece(n)` is piece n's (px, py,
/// cover, area).
pub(crate) fn reduce_runs(
    len: usize,
    pixel: impl Fn(usize) -> u64,
    piece: impl Fn(usize) -> (i32, i32, i32, i32),
    rule: u32,
) -> RasterBuffers {
    let mut entries: Vec<Entry> = Vec::new();
    let mut rows_of: Vec<i32> = Vec::new();
    let mut n = 0;
    while n < len {
        let run = pixel(n);
        let (px, py, _, _) = piece(n);
        let (mut cover, mut area) = (0i32, 0i32);
        while n < len && pixel(n) == run {
            let (_, _, c, a) = piece(n);
            cover += c;
            area += a;
            n += 1;
        }
        if cover == 0 && area == 0 {
            continue;
        }
        let prefix = match (rows_of.last(), entries.last()) {
            (Some(&j), Some(e)) if j == py => e.prefix + cover,
            _ => cover,
        };
        entries.push(Entry {
            i: px,
            cover,
            area,
            prefix,
        });
        rows_of.push(py);
    }
    let mut header = RasterHeader {
        rule,
        i0: 0,
        i1: -1,
        ..RasterHeader::default()
    };
    let mut row_starts = vec![0u32];
    if let (Some(&first), Some(&last)) = (rows_of.first(), rows_of.last()) {
        header.j0 = first;
        header.rows = (last - first + 1) as u32;
        header.i0 = entries.iter().map(|e| e.i).min().unwrap_or(0);
        header.i1 = entries.iter().map(|e| e.i).max().unwrap_or(-1);
        row_starts.clear();
        let mut e = 0;
        for j in first..=last {
            row_starts.push(e as u32);
            let start = e;
            while e < rows_of.len() && rows_of[e] == j {
                e += 1;
            }
            if e > start && entries[e - 1].prefix != 0 {
                header.open = 1;
            }
        }
        row_starts.push(e as u32);
    }
    RasterBuffers {
        entries,
        row_starts,
        header,
    }
}

/// The whole stage: emit, sort, reduce. Returns the raster's buffers and
/// its number of pieces.
pub fn rasterize(segments: &[Segment], rule: u32) -> (RasterBuffers, u64) {
    let pieces = emit_pieces(segments);
    let sorted = sort_pieces(&pieces);
    (reduce(&sorted, rule), pieces.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Example 9.2's sloped segment: R26's pieces in order of parameter,
    /// with their biases.
    ///
    /// Mutation checked: computing `area` from `xa` alone (cover times
    /// 2·la) fails this test.
    #[test]
    fn example_9_2_pieces_in_parameter_order() {
        let pieces = emit_pieces(&[Segment {
            x0: 16,
            y0: 8,
            x1: 147,
            y1: 58,
        }]);
        let got: Vec<_> = pieces.iter().map(|&k| unpack_piece(k)).collect();
        assert_eq!(
            got,
            vec![
                (0, 0, 6, 288),
                (1, 0, 12, 384),
                (2, 0, 6, 90),
                (2, 1, 7, 329),
                (3, 1, 12, 384),
                (4, 1, 7, 133),
            ]
        );
    }

    /// A diagonal through a lattice point has one cut there, not two.
    ///
    /// Mutation checked: emitting both cuts of a tie gives 3 pieces and
    /// fails this test.
    #[test]
    fn pieces_of_a_diagonal_count_a_shared_cut_once() {
        let s = Segment {
            x0: 16,
            y0: 16,
            x1: 48,
            y1: 48,
        };
        assert_eq!(count_pieces(&s), 2);
    }
}
