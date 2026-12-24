// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rasterize stage (design/006, "Stage 4"): a fill's segments to
//! pieces (R24 to R26) in a fixed order, the piece sort, and the reduction
//! of each pixel's run of pieces to an entry of the entry list, with the
//! row table and the header.
//!
//! A **piece** is one contribution of a band piece to a pixel (R26), its
//! pair (cover, area) not (0, 0): `COUNTERS.md`'s `pieces`, one key each.
//! A segment's pieces come in travel order: its band pieces from
//! (x0, y0) to (x1, y1), and each band piece's columns from the one it is
//! entered in to the one it is left in.
//!
//! Each step is a function from its input buffer to its output buffer:
//! [`emit_pieces`] (count, scan and emit), [`sort_pieces`], [`reduce`].
//! [`rasterize`] runs all three.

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

/// The points that bound a segment's band pieces (R24), in travel order:
/// its start, its cut on each row line it crosses, its end. A segment
/// that goes up has the cuts of its reverse, since rhu is taken of the
/// same rational number.
fn band_points(s: &Segment) -> Vec<(i64, i64)> {
    let (x0, y0, x1, y1) = ends(s);
    let rows = lines_of(y0, y1);
    let mut points = Vec::with_capacity(rows.count as usize + 2);
    points.push((x0, y0));
    points.extend((0..rows.count).map(|k| row_cut(s, &rows, k)));
    points.push((x1, y1));
    points
}

/// The cut of `s` on row line `k` of `rows`, its row lines: R24's rhu of
/// the full numerator, below 2^43 under R7.
fn row_cut(s: &Segment, rows: &Lines, k: u64) -> (i64, i64) {
    let (x0, y0, x1, y1) = ends(s);
    let y = rows.first + k as i64 * rows.step;
    (rhu(x0 * (y1 - y) + x1 * (y - y0), y1 - y0), y)
}

/// A band piece (R24).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Band {
    /// Its pixel row j.
    row: i64,
    /// Its segment's sign s: +1 if it goes down, −1 if it goes up.
    sign: i64,
    /// h, 1 to 32.
    h: i64,
    /// xl, its left end.
    xl: i64,
    /// xr, its right end.
    xr: i64,
}

impl Band {
    /// The band piece between two consecutive points of [`band_points`].
    fn between((xa, ya): (i64, i64), (xb, yb): (i64, i64)) -> Self {
        Self {
            row: floor_div(ya.min(yb), SUB),
            sign: (yb - ya).signum(),
            h: (yb - ya).abs(),
            xl: xa.min(xb),
            xr: xa.max(xb),
        }
    }

    /// R25: K(c).
    fn left_of(&self, c: i64) -> i64 {
        let (h, w) = (self.h, self.xr - self.xl);
        if c <= self.xl {
            0
        } else if c >= self.xr {
            h * w + 2 * h * (c - self.xr)
        } else {
            floor_div(h * (c - self.xl) * (c - self.xl), w)
        }
    }

    /// The first and the last column that may have a pair other than
    /// (0, 0) (R26): p, and r − 1 or, where r = p, p.
    fn columns(&self) -> (i64, i64) {
        let p = floor_div(self.xl, SUB);
        (p, p.max(-floor_div(-self.xr, SUB) - 1))
    }

    /// R26's q, the column of the cover, in closed form, so that every
    /// item the band piece passes through finds the same column by itself.
    ///
    /// T(p) = K(32·p + 32), as K(32·p) = 0, and it is 0 only where the
    /// piece crosses that line and h·d² < w, d = 32·p + 32 − xl being at
    /// most 32. Otherwise the least i > p with
    /// 64·(32·i − xl) + 1024 ≥ ⌈w / h⌉ is the greater of p + 1 and
    /// ⌈(64·xl + ⌈w / h⌉ − 1024) / 2048⌉.
    fn cover_column(&self) -> i64 {
        let (h, w) = (self.h, self.xr - self.xl);
        let p = floor_div(self.xl, SUB);
        let d = SUB * p + SUB - self.xl;
        if self.xl + d < self.xr && h * d * d < w {
            let need = -floor_div(-w, h);
            (p + 1).max(-floor_div(-(64 * self.xl + need - 1024), 2048))
        } else {
            p
        }
    }

    /// R26: calls `emit` with (i, j, cover, area) for each pair other than
    /// (0, 0) in the columns `from` to `to`, both included, from `from` on
    /// when `right` and from `to` on otherwise. `from` and `to` lie within
    /// [`Band::columns`]; nothing is emitted when `from` is past `to`.
    fn pieces(&self, from: i64, to: i64, right: bool, emit: &mut impl FnMut(i64, i64, i64, i64)) {
        let q = self.cover_column();
        for k in 0..=to - from {
            let i = if right { from + k } else { to - k };
            let t = self.left_of(SUB * i + SUB) - self.left_of(SUB * i);
            let cover = if i == q { self.sign * self.h } else { 0 };
            let area = if i < q {
                -self.sign * t
            } else {
                self.sign * (2 * SUB * self.h - t)
            };
            if cover != 0 || area != 0 {
                emit(i, self.row, cover, area);
            }
        }
    }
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

/// The count step: the number of pieces of one segment, 0 for a
/// horizontal segment (R23).
pub fn count_pieces(s: &Segment) -> u32 {
    let mut n = 0;
    segment_pieces(s, |_, _, _, _| n += 1);
    n
}

/// Count, scan and emit: every piece of every segment, segments in
/// order and each segment's pieces in travel order, at the position the
/// exclusive scan of the counts gives its segment. The buffer holds
/// `COUNTERS.md`'s `pieces`: no pair (0, 0).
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

/// Calls `emit` with (px, py, cover, area) of each piece of `s` in travel
/// order (R24 to R26); never for a horizontal segment (R23).
///
/// A segment has at most 1 + (the row lines it crosses) + (the column
/// lines it crosses) of them, a line being crossed when it lies strictly
/// between the end points: a band piece has at most 1 + (the column lines
/// strictly between xl and xr) columns ([`Band::columns`]), the band
/// pieces number 1 + the row lines crossed, and since the cuts never move
/// back along the segment, no column line lies strictly within two band
/// pieces. This is the bound the piece buffers are sized by
/// (`raster::piece_bound()`). Every piece lies in a column and a row
/// between those of the end points (⌊x / 32⌋ and ⌊y / 32⌋), as xl and xr
/// lie between x0 and x1.
pub(crate) fn segment_pieces(s: &Segment, mut emit: impl FnMut(i64, i64, i64, i64)) {
    if s.y0 == s.y1 {
        return;
    }
    for w in band_points(s).windows(2) {
        let band = Band::between(w[0], w[1]);
        let (from, to) = band.columns();
        band.pieces(from, to, s.x1 >= s.x0, &mut emit);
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

/// Where a segment stands on the major line that starts a cell
/// (design/008, "The start state").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CellStart {
    /// The point on the major line, its other coordinate rounded by rhu
    /// (the start point for cell 0). On a row line this is R24's cut.
    pub x: i64,
    /// As `x`.
    pub y: i64,
    /// The major lines consumed: the cell's index.
    pub major: u32,
    /// The minor lines consumed: those whose parameter is at most the
    /// point's, a minor line through the same lattice point included.
    pub minor: u32,
}

/// The state at the start of cell `cell` of `s`, in closed form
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

/// The columns of the item of `cells` cells from cell `first` of `s`, the
/// first and the last in travel order, when `s`'s major axis is x: its
/// cells are pixel columns. `None` when the axis is y, where an item holds
/// whole band pieces. The last may lie past the segment's end.
fn item_columns(s: &Segment, first: u32, cells: u32) -> Option<(i64, i64)> {
    if major_axis(s) == MajorAxis::Y {
        return None;
    }
    let (x0, _, x1, _) = ends(s);
    let (c0, step) = if x1 > x0 {
        (floor_div(x0, SUB), 1)
    } else {
        (floor_div(x0 - 1, SUB), -1)
    };
    let from = c0 + step * i64::from(first);
    Some((from, from + step * i64::from(cells - 1)))
}

/// The points that bound the band pieces the item of `cells` cells from
/// cell `first` of `s` walks, in travel order, each cut on a row line
/// given by `cut`(k), k counting the segment's row lines from its start.
///
/// With the major axis y the item's band pieces are its cells: `cells` of
/// them, or up to (x1, y1). With the major axis x the first is the one the
/// exact segment is in where the item's first cell starts, on or past its
/// major line, and the last the first whose far end reaches the column
/// line that ends the item's last cell, or the segment's last.
///
/// At most `cells` + 1 band pieces, which `visit`ing one point more than
/// that would break (it panics). For the axis x: the exact segment passes
/// w ≥ h, so the cuts of consecutive row lines are at least 32 apart; the
/// cuts strictly inside the item's 32·`cells` subpixels are then at most
/// `cells`. The first band piece's far cut may be the item's first line
/// itself, by rounding, and no more than `cells` − 1 cuts follow it inside.
fn walk_item(
    s: &Segment,
    first: u32,
    cells: u32,
    cut: impl Fn(u64) -> (i64, i64),
    mut visit: impl FnMut(i64, i64),
) {
    let total = cell_count(s);
    assert!(cells > 0, "an item of no cells");
    assert!(first < total, "cell {first} of a segment of {total} cells");
    let (x0, y0, x1, y1) = ends(s);
    let rows = lines_of(y0, y1);
    let st = cell_start(s, first);
    let columns = item_columns(s, first, cells);
    // The row lines behind the item's first band piece.
    let mut a = u64::from(if columns.is_none() {
        st.major
    } else {
        st.minor
    });
    let (x, y) = if a == 0 { (x0, y0) } else { cut(a - 1) };
    visit(x, y);
    let end = u64::from(first) + u64::from(cells);
    for _ in 0..=cells {
        if a >= rows.count {
            visit(x1, y1);
            return;
        }
        let (x, y) = cut(a);
        visit(x, y);
        a += 1;
        let done = match columns {
            None => a >= end,
            Some((_, last)) if x1 > x0 => x >= SUB * last + SUB,
            Some((_, last)) => x <= SUB * last,
        };
        if done {
            return;
        }
    }
    panic!("{s:?}: an item of {cells} cells with more band pieces");
}

/// The points that bound the band pieces of the item of `cells` cells
/// from cell `first` of `s`, in travel order: two consecutive points bound
/// one band piece, and all but the segment's end points are R24's cuts of
/// row lines. With the major axis x the first and the last band piece may
/// reach out of the item's columns, which [`item_pieces`] keeps to, and
/// the first may lie wholly before them.
///
/// # Panics
///
/// If `cells` is 0 or `first` is not below [`cell_count`] of `s`.
pub fn item_points(s: &Segment, first: u32, cells: u32) -> Vec<(i64, i64)> {
    let (_, y0, _, y1) = ends(s);
    let rows = lines_of(y0, y1);
    let mut out = Vec::new();
    walk_item(
        s,
        first,
        cells,
        |k| row_cut(s, &rows, k),
        |x, y| out.push((x, y)),
    );
    out
}

/// Calls `emit` with (px, py, cover, area) of each piece of the item of
/// `cells` cells starting at cell `first` of `s`, in travel order: those
/// of its band pieces ([`item_points`]) or, with the major axis x, those
/// in its columns. A segment's items, in order, emit its
/// [`segment_pieces`].
///
/// At most 2·`cells` pieces; an item may emit none (its pairs may all be
/// (0, 0), where a band piece is very flat). With the major axis y a band
/// piece has w ≤ 32, so at most one column line strictly inside and two
/// columns. With the major axis x each of the item's columns counts once,
/// and once more for each cut strictly inside it; the cuts strictly inside
/// the item are at most `cells` ([`walk_item`]). The kernels' loop takes a
/// step for each pair and one for a first band piece that lies before the
/// item, and then the cuts inside are at most `cells` − 1: 2·`cells` steps
/// at most.
///
/// # Panics
///
/// As [`item_points`].
pub fn item_pieces(s: &Segment, first: u32, cells: u32, mut emit: impl FnMut(i64, i64, i64, i64)) {
    let points = item_points(s, first, cells);
    let columns = item_columns(s, first, cells);
    for w in points.windows(2) {
        let band = Band::between(w[0], w[1]);
        let (mut from, mut to) = band.columns();
        if let Some((a, b)) = columns {
            (from, to) = (from.max(a.min(b)), to.min(a.max(b)));
        }
        band.pieces(from, to, s.x1 >= s.x0, &mut emit);
    }
}

/// The count step of one item: the number of pieces [`item_pieces`]
/// emits for the same arguments.
///
/// # Panics
///
/// As [`item_points`].
pub fn count_item_pieces(s: &Segment, first: u32, cells: u32) -> u32 {
    let mut n = 0;
    item_pieces(s, first, cells, |_, _, _, _| n += 1);
    n
}

// ------------------------------------------------------ anchored cuts

/// rhu(n, d) (R3) of a numerator measured from an item's anchor: the
/// division the kernel does in 32 bits.
///
/// # Panics
///
/// If d is 0, or if |n|, |2n + |d|| or 2|d| is not below 2^31.
fn anchored_rhu(n: i64, d: i64) -> i64 {
    assert!(d != 0, "an anchored cut over 0");
    let (n, d) = if d < 0 { (-n, -d) } else { (n, d) };
    let (a, b) = (2 * n + d, 2 * d);
    assert!(
        a.abs() < 1 << 31 && b < 1 << 31,
        "anchored numerator {a} over {b} exceeds 32 bits"
    );
    floor_div(a, b)
}

/// The points of [`item_points`] of the same arguments, every cut
/// measured from the item's anchor rather than from the segment's start.
///
/// With u the major coordinate, v the other, du = u1 − u0, dv = v1 − v0,
/// d = |du| and s the sign of du, the anchor is a major line U with
/// q and r (0 ≤ r < d) such that the segment passes through
/// (U, q + r / d) exactly: for cell 0, U = u0, q = v0, r = 0; for cell
/// c > 0, U is major line c − 1 and q, r are [`cell_start`]'s quotient
/// and remainder of N / d. The cut of a row line Y is then, where the
/// major axis is y, x = q + rhu(r + s·dv·(Y − U), d), and where it is x,
/// x = U + rhu(du·(Y − q) − s·r, dv), each equal to R24's rhu of the full
/// numerator.
///
/// The bound, with B = [`ITEM_CELLS`]. Major axis y: the row lines are the
/// item's own, so |Y − U| ≤ 32·B; with 0 ≤ r < d and |dv| ≤ d the
/// numerator n = r + s·dv·(Y − U) has |2n + d| < (64·B + 3)·d. Major axis
/// x: the lines lie outside the item by up to one row. n is exactly
/// dv·(x′ − U), x′ being where the exact segment meets the line. The line
/// behind the first band piece is within 32 of the segment's y at U, so
/// |n| ≤ 32·d. A line ahead that is not the last walked has its cut short
/// of the item's end, so |x′ − U| < 32·B and |n| < 32·B·|dv|; the last is
/// at most 32 farther in y than that one, or than U's point, so
/// |n| ≤ 32·B·|dv| + 32·d, and |2n + |dv|| ≤ (64·B + 65)·d. With d ≤ 2^21
/// under R7 and (64·B + 65)·2^21 < 2^31 (asserted beside [`ITEM_CELLS`])
/// every numerator 2n + d and divisor 2d fits 32 bits, and so do n and the
/// products du·(Y − q) = n + s·r and dv·(Y − U), below 2^30.
/// `anchored_rhu()` checks the 32 bits.
///
/// # Panics
///
/// As [`item_points`], if `cells` exceeds [`ITEM_CELLS`], or if a cut
/// exceeds the bound above.
pub fn anchored_item_points(s: &Segment, first: u32, cells: u32) -> Vec<(i64, i64)> {
    assert!(cells <= ITEM_CELLS, "an item of {cells} cells");
    let total = cell_count(s);
    assert!(first < total, "cell {first} of a segment of {total} cells");
    let (x0, y0, x1, y1) = ends(s);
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
    let rows = lines_of(y0, y1);
    let cut = |k: u64| {
        let y = rows.first + k as i64 * rows.step;
        let x = match axis {
            MajorAxis::Y => q + anchored_rhu(r + sign * dv * (y - anchor), d),
            MajorAxis::X => anchor + anchored_rhu(du * (y - q) - sign * r, dv),
        };
        (x, y)
    };
    let mut out = Vec::new();
    walk_item(s, first, cells, cut, |x, y| out.push((x, y)));
    out
}

// --------------------------------------------------------- narrow walk

/// A band piece narrower than this takes one 32-bit division a column
/// line (R25): h·d² ≤ 32·(2^13 − 2)² < 2^31 for d < w.
const NARROW_WIDTH: i64 = 1 << 13;

/// The most columns a row a narrow segment longer than [`NARROW_WIDTH`]
/// may cross.
const NARROW_SLOPE: i64 = 255;

/// Whether every quantity the walk of `s`'s items computes fits a signed
/// 32-bit integer, so that the kernels may walk it in 32 bits throughout
/// (`walk()` in `rasterize.metal`): each coordinate of `s` is at most 2^20
/// in magnitude (R7's prepared vertex limit), |x1 − x0|·|y1 − y0| < 2^31,
/// and every band piece is narrower than 2^13: |x1 − x0| < 2^13, or
/// |x1 − x0| ≤ 255·|y1 − y0|. A segment for which this is false takes the
/// same walk with two operations in 64 bits: the division that finds an
/// item's start and R25's.
///
/// Why it suffices, with dx = x1 − x0, dy = y1 − y0, u the major
/// coordinate, v the other, d = |u1 − u0| and s the sign of u1 − u0:
///
/// - an item's start, written q = v0 + ⌊s·dv·(U − u0) / d⌋ with the same
///   remainder as R24's ⌊N / d⌋ (N = v0·du + dv·(U − u0)), divides
///   |dv·(U − u0)| < |dv|·d;
/// - a band piece's exact width is at most 32·|dx| / |dy| ≤ 8160 and the
///   rounding of its two ends adds less than 1, so w ≤ 8160; or w ≤ |dx|.
///   So K(c) divides h·(c − xl)² < 2^31.
///
/// The rest is 32-bit for every segment within R7: the anchored cuts (see
/// [`anchored_item_points`]); K(c) ≤ 2^26 + 2^12 for the c used (R8);
/// 64·xl + ⌈w / h⌉ + 1023 < 2^27 in [`Band::cover_column`]; and h·d² there,
/// with d ≤ 32. Coordinates, covers and areas stay below 2^22.
pub fn walk_fits_32(s: &Segment) -> bool {
    const M: i64 = 1 << 20;
    let (x0, y0, x1, y1) = ends(s);
    let in_range = [x0, y0, x1, y1].into_iter().all(|v| (-M..=M).contains(&v));
    let (dx, dy) = ((x1 - x0).abs(), (y1 - y0).abs());
    in_range && dx * dy < 1 << 31 && (dx < NARROW_WIDTH || dx <= NARROW_SLOPE * dy)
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
mod walk_tests;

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
