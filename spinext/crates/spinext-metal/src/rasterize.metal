// Copyright 2026 the Shapeland Authors
// SPDX-License-Identifier: Apache-2.0 OR MIT

// The rasterize kernels (design/006, "Stage 4"). This source follows the
// header that `spinext_metal::msl::header()` generates from
// `spinext_core::layout`; every layout number below comes from it.
//
// A fill's segments become pieces (R24 to R26) and the sorted pieces an
// entry list, a row table and a header:
//
// - `raster_count()` writes each cell run's piece count: a cell run (a
//   `BatchItem`, design/008) is at most ITEM_CELLS consecutive cells of
//   one segment along its major axis, the CPU's table lists them in
//   segment order, and a thread walks at most 2·ITEM_CELLS pieces, in
//   32 bits (`walk_32()`) for a segment `walk_fits_32()` admits and in
//   64 bits (`walk()`) otherwise, the count and the emit alike;
// - the scan (`raster_scan_reduce()`, `raster_scan_sums()`,
//   `raster_scan_blocks()`, a reduce-then-scan over blocks of SCAN_BLOCK
//   words) turns the counts into each cell run's first position and
//   writes the total;
// - `raster_emit()` writes each cell run's pieces at its position, in
//   order of parameter, as PIECE_KEY words, so that each segment's pieces
//   come in order of parameter and segments in order;
// - `spinext-sort` sorts them on bits PIECE_SORT_LO to 63;
// - `raster_heads()` flags the first key of each pixel's run, and the
//   scan numbers the runs; `raster_run_starts()` writes where each run
//   starts; `raster_run_sums()` sums each run's cover and area and flags
//   the runs that do not sum to (0, 0), and the scan numbers those;
//   `raster_compact()` writes them as entries (or, for a fill rasterized
//   in chunks, as partial sums with merge keys); `raster_rows()` writes
//   the row table and each row's running cover sum; `raster_header()`
//   writes the header.
//
// Pieces are counted, scanned and written at their scanned positions,
// and runs and entries numbered by a scan, rather than appended through
// an atomic counter, so that every buffer comes out in the same order on
// every run: a stage's output then compares byte for byte with the
// model's and with a repeated run.
//
// A merge key is a sorted key's pixel bits (PIECE_SORT_LO to 63) with the
// index of a partial sum in the bits below; the same reduce kernels read
// its value from that index when RasterParams::from_values is set.
//
// The counts buffer `rc` holds the stage's sizes, each written by one
// dispatch and read by later ones: its words RC_KEYS to RC_BASE, the
// threads per threadgroup RASTER_THREADS, FILL_WORDS and NO_WORD come
// from the generated header, where `spinext_metal::msl` defines them for
// the Rust that dispatches these kernels too.
//
// A batch (design/007, "Rasterize: deferred, batched, written into the
// pool") runs one chain for all its fills: `batch_init()` resets each
// fill's column bounds; `raster_count()` and the scan as above;
// `batch_emit()` writes every cell run's pieces as batch piece keys (the
// fill's index in the batch, the row and column relative to its bound,
// cover and area, at the widths of BatchParams); `spinext-sort` sorts
// them on bits lo to 63; `batch_heads()`, the scan,
// `raster_run_starts()`, `raster_run_sums()` and the scan number the runs
// and the kept runs; `batch_compact()` writes each kept run as an entry
// at the pool's end with its fill and row; `batch_prefix()` writes the
// running cover sums and folds each row's first and last column into its
// fill's column bounds; `batch_header()` writes each fill's header at its
// slot; `batch_row_words()` writes every row word of the batch's fills;
// `batch_advance()` moves the pool's state past the batch. The pool
// kernels copy a grown buffer (`pool_copy()`), move the held rasters to
// the front of new buffers (`pool_compact()`), and place a raster
// rasterized in chunks at the pool's end (`raster_into_pool()`);
// `raster_link()` carries a count from one counts buffer to another.
//
// No kernel waits on another threadgroup or reads another threadgroup's
// writes of the same dispatch. Every loop's bound is fixed before the loop
// starts, and is either a count the CPU wrote (a cell run's 2·ITEM_CELLS
// cuts, the scan's 8 steps and 4 values per thread, the 32 steps of the
// binary searches in `lower_bound()`, `batch_row_words()` and
// `compact_row()`) or a count an earlier kernel wrote clamped to a bound
// the CPU wrote in the parameters: a scan's length and with it
// `raster_scan_sums()`' chunk count (ScanParams::cap), a run's keys and
// the key, run and entry counts of the reduce (RasterParams::keys_cap, a
// merge key's index below RasterParams::values_cap), an entry's rows
// (RasterParams::rows_cap), and a batch's entries (BatchParams::pieces_cap).
// The clamps also keep in range the indices each clamped loop takes from
// its own counter. A batch's key writes and key count are clamped to its
// piece bound too (BatchParams::pieces_cap: `walk()`'s `cap`, `batch_emit()`
// and `batch_heads()`), since a flat chain's bounds are derived rather than
// walked (design/017); `batch_emit()` sets bit 0 of RC_OVERFLOW when it
// clamps. Indices taken from other words a kernel wrote (the
// pool's `entry_end`, a fill index from `entry_fill` or a key, a scan
// position) are not clamped: a wrong count upstream can make them access
// past a buffer. On valid data each clamp returns the count unchanged.
// The three scan kernels use RASTER_THREADS words (1 KB) of threadgroup
// memory; the others use none.

// Subpixels per pixel (R2).
constant long SUB = 32;

// The bits of a merge key below its pixel: a partial sum's index.
constant ulong INDEX_MASK = (1ul << PIECE_SORT_LO) - 1ul;

// The structs RasterParams, ScanParams, BatchParams, CompactRow,
// CompactParams, IntoPool and LinkParams come from the declarations
// generated from `spinext_metal::msl::KERNEL_STRUCTS`, after the header;
// their Rust declarations document their fields.

// ------------------------------------------------------------- pieces

// ⌊a / b⌋ for b > 0 (R3).
static inline long floor_div(long a, long b) {
    long q = a / b;
    return (a % b != 0 && a < 0) ? q - 1 : q;
}

// R3's rhu(n, d), the integer nearest n / d with ties toward +∞, for
// d > 0 with |2n + d| < 2^31 and 2d < 2^31 (see `walk()`): a 32-bit
// division, ⌊(2n + d) / 2d⌋ whatever the sign of 2n + d.
static inline int anchored_rhu(int n, int d) {
    int a = 2 * n + d;
    int b = 2 * d;
    int q = a / b;
    return q * b > a ? q - 1 : q;
}

// A family of grid lines' cuts measured from a cell run's anchor: the cut
// of line L is base + rhu(n0 + mul·(L − from), den), den > 0.
struct AnchoredCuts {
    long base;
    int n0;
    int mul;
    int from;
    int den;
};

static inline long anchored_cut(thread const AnchoredCuts& c, long line) {
    return c.base + long(anchored_rhu(c.n0 + c.mul * (int(line) - c.from), c.den));
}

// The grid lines (multiples of SUB) strictly between `from` and `to`, in
// order from `from`: the first, the step between them, and how many.
struct Lines {
    long first;
    long step;
    uint count;
};

static inline Lines grid_lines(long from, long to) {
    Lines l;
    if (to > from) {
        l.first = SUB * (floor_div(from, SUB) + 1);
        l.step = SUB;
        l.count = to > l.first ? uint((to - l.first + SUB - 1) / SUB) : 0u;
    } else {
        l.first = SUB * floor_div(from - 1, SUB);
        l.step = -SUB;
        l.count = l.first > to ? uint((l.first - to + SUB - 1) / SUB) : 0u;
    }
    return l;
}

// R26: the piece (xa, ya) → (xb, yb) as a PIECE_KEY, each field plus its
// bias.
static inline ulong piece_key(long xa, long ya, long xb, long yb) {
    long px = floor_div(xa + xb, 2 * SUB);
    long py = floor_div(ya + yb, 2 * SUB);
    long cover = yb - ya;
    long area = cover * ((xa - SUB * px) + (xb - SUB * px));
    return ((ulong(py + long(PIECE_XY_BIAS)) & PIECE_KEY_PY_MASK) << PIECE_KEY_PY_SHIFT) |
           ((ulong(px + long(PIECE_XY_BIAS)) & PIECE_KEY_PX_MASK) << PIECE_KEY_PX_SHIFT) |
           ((ulong(cover + long(PIECE_COVER_BIAS)) & PIECE_KEY_COVER_MASK)
            << PIECE_KEY_COVER_SHIFT) |
           ((ulong(area + long(PIECE_AREA_BIAS)) & PIECE_KEY_AREA_MASK) << PIECE_KEY_AREA_SHIFT);
}

// A batch key's field of width `bits` at `shift`: 0 when the width is 0.
static inline ulong batch_put(uint v, uint shift, uint bits) {
    return bits == 0u ? 0ul : ulong(v) << shift;
}

// The value of a batch key's field of width `bits` (at most 32) at `shift`.
static inline uint batch_get(ulong key, uint shift, uint bits) {
    return bits == 0u ? 0u : uint((key >> shift) & ((1ul << bits) - 1ul));
}

// How `walk()` packs a piece: as a PIECE_KEY, or (batch) as a batch piece
// key with the fill field given in place and the row and column relative
// to the fill's bound.
struct KeyPack {
    bool batch;
    ulong fill;
    long row0;
    long column0;
    uint row_shift;
    uint row_bits;
    uint column_shift;
    uint column_bits;
};

// R26: the piece (xa, ya) -> (xb, yb) packed as `k` says.
static inline ulong pack_piece(thread const KeyPack& k, long xa, long ya, long xb, long yb) {
    if (!k.batch) {
        return piece_key(xa, ya, xb, yb);
    }
    long px = floor_div(xa + xb, 2 * SUB);
    long py = floor_div(ya + yb, 2 * SUB);
    long cover = yb - ya;
    long area = cover * ((xa - SUB * px) + (xb - SUB * px));
    return k.fill | batch_put(uint(py - k.row0), k.row_shift, k.row_bits) |
           batch_put(uint(px - k.column0), k.column_shift, k.column_bits) |
           ((ulong(cover + long(PIECE_COVER_BIAS)) & PIECE_KEY_COVER_MASK)
            << PIECE_KEY_COVER_SHIFT) |
           ((ulong(area + long(PIECE_AREA_BIAS)) & PIECE_KEY_AREA_MASK) << PIECE_KEY_AREA_SHIFT);
}

// A PIECE_KEY's field, bias removed.
static inline int piece_field(ulong key, uint shift, ulong mask, uint bias) {
    return int((key >> shift) & mask) - int(bias);
}

// The walk's state where a cell run starts (design/008, "The start
// state"): the point, and the row and column cuts consumed.
struct ItemStart {
    long x;
    long y;
    uint a;
    uint b;
    // The anchor (`walk()`'s anchored cuts): a major line `u` through which
    // the segment passes at v = q + r / d exactly, 0 ≤ r < d.
    long u;
    long q;
    long r;
};

// The start of cell `cell` of the segment (x0, y0) -> (x1, y1), whose
// major axis is y when `major_y`, cut by the major lines `major`: for
// cell 0 the start point with nothing consumed; else, with U the major
// line cell − 1, u the major coordinate and v the other,
// N = v0·(u1 − U) + v1·(U − u0) over d = |u1 − u0| (N negated when
// u1 < u0), q = ⌊N / d⌋ and r = N − q·d, the point (U, q + [2r ≥ d])
// (R24's rounding), `cell` major lines consumed, and the minor lines at
// or before the point: ⌊q / 32⌋ − ⌊v0 / 32⌋ when v increases,
// ⌈v0 / 32⌉ − ⌈⌈N / d⌉ / 32⌉ when it decreases. One 64-bit
// division; |N| < 2^43 under R7. The anchor is (U, q, r), or (u0, v0, 0)
// for cell 0.
static inline ItemStart item_start(long x0, long y0, long x1, long y1, bool major_y,
                                   Lines major, uint cell) {
    ItemStart st;
    if (cell == 0u) {
        st.x = x0;
        st.y = y0;
        st.a = 0u;
        st.b = 0u;
        st.u = major_y ? y0 : x0;
        st.q = major_y ? x0 : y0;
        st.r = 0;
        return st;
    }
    long u0 = major_y ? y0 : x0;
    long u1 = major_y ? y1 : x1;
    long v0 = major_y ? x0 : y0;
    long v1 = major_y ? x1 : y1;
    long u = major.first + long(cell - 1u) * major.step;
    long n = v0 * (u1 - u) + v1 * (u - u0);
    long d = u1 - u0;
    if (d < 0) {
        n = -n;
        d = -d;
    }
    long q = floor_div(n, d);
    long r = n - q * d;
    long v = q + (2 * r >= d ? 1 : 0);
    long minor = 0;
    if (v1 > v0) {
        minor = floor_div(q, SUB) - floor_div(v0, SUB);
    } else if (v1 < v0) {
        long ceil_n = q + (r != 0 ? 1 : 0);
        minor = floor_div(v0 + SUB - 1, SUB) - floor_div(ceil_n + SUB - 1, SUB);
    }
    st.x = major_y ? v : u;
    st.y = major_y ? u : v;
    st.a = major_y ? cell : uint(minor);
    st.b = major_y ? uint(minor) : cell;
    st.u = u;
    st.q = q;
    st.r = r;
    return st;
}

// R24, R25: walks the pieces of cell run `item` of segment `s` in order
// of parameter (a row and a column cut at the same parameter counted
// once) and returns how many there are: from the start of the cell run's
// first cell (`item_start()`) until the cut of the major line that ends
// its last cell, or, for the cell run holding the segment's last cell,
// through every cut and then to (x1, y1). With `emit`, writes the n-th
// piece to keys[at + n], packed as `k` says, when at + n is below `cap`
// (the keys the buffer holds; design/017, "When a bound is wrong"), and
// skips the write otherwise. A cell holds at most 2 pieces, so the loop
// takes at most 2·ITEM_CELLS steps.
//
// Each cut is measured from the cell run's anchor (U, q, r), through
// which the segment passes at (U, q + r / d) exactly: with u the major
// coordinate, v the other, du = u1 − u0, dv = v1 − v0, d = |du| and s the
// sign of du, the cut of a major line U′ is
// v′ = q + rhu(r + s·dv·(U′ − U), d) and the cut of a minor line V′ is
// u′ = U + rhu(du·(V′ − q) − s·r, dv), each equal to R24's rhu of the
// full numerator.
//
// The bound, with B = ITEM_CELLS: every cut the cell run walks lies
// between its first point and its end (the major line ending its last
// cell, or (x1, y1)), so its exact major coordinate is within
// 32·cells ≤ 32·B of U (cell 0's first major line is within 32 of u0,
// and the last cell ends within 32 of its major line). A major cut's
// numerator is n = r + s·dv·(U′ − U) with 0 ≤ r < d and |dv| ≤ d, so
// |dv·(U′ − U)| ≤ 32·B·d and |2n + d| < (64·B + 3)·d; a minor cut's
// exact quotient is u′ − U, within 32·B, so |2n + |dv|| ≤ (64·B + 1)·|dv|.
// With d ≤ 2^21 under R7 and (64·B + 3)·2^21 < 2^31 (asserted beside
// `spinext_core::layout::ITEM_CELLS`), every numerator 2n + d and divisor
// 2d fits 32 bits, and the products du·(V′ − q) (which is
// dv·(u′ − U) + s·r for the exact u′) and dv·(U′ − U), at most
// (32·B + 1)·2^21, are below 2^30. All of it is 32-bit.
// `anchored_item_points()` in the model checks these bounds.
static inline uint walk(Segment s, BatchItem item, bool emit, device ulong* keys, uint at,
                        thread const KeyPack& k, uint cap) {
    long x0 = long(s.x0);
    long y0 = long(s.y0);
    long x1 = long(s.x1);
    long y1 = long(s.y1);
    long dx = x1 - x0;
    long dy = y1 - y0;
    if (dy == 0) {
        return 0u;
    }
    Lines rows = grid_lines(y0, y1);
    Lines cols = grid_lines(x0, x1);
    long den_r = abs(dy);
    long den_c = abs(dx);
    bool major_y = den_r >= den_c;
    Lines major = major_y ? rows : cols;
    // The major lines consumed when the cell run ends; the last cell run
    // (whose cells reach the segment's M + 1) runs to the end instead.
    uint end = item.first + ITEM_CELLS;
    bool last = end > major.count;
    ItemStart st = item_start(x0, y0, x1, y1, major_y, major, item.first);
    long xa = st.x;
    long ya = st.y;
    uint a = st.a;
    uint b = st.b;
    long du = major_y ? dy : dx;
    long dv = major_y ? dx : dy;
    int s_u = du > 0 ? 1 : -1;
    int s_v = dv < 0 ? -1 : 1;
    int r = int(st.r);
    // Major lines: q + rhu(r + s·dv·(U′ − U), d). Minor lines, with the
    // sign of dv moved to the numerator: U + rhu(sv·(du·(V′ − q) − s·r), |dv|).
    AnchoredCuts major_cuts = {st.q, r, s_u * int(dv), int(st.u), int(abs(du))};
    AnchoredCuts minor_cuts = {st.u, -s_v * s_u * r, s_v * int(du), int(st.q), int(abs(dv))};
    AnchoredCuts row_cuts = major_y ? major_cuts : minor_cuts;
    AnchoredCuts col_cuts = major_y ? minor_cuts : major_cuts;
    uint n = 0u;
    for (uint step = 0u; step < 2u * ITEM_CELLS; ++step) {
        if (!last && (major_y ? a : b) >= end) {
            break;
        }
        if (a >= rows.count && b >= cols.count) {
            break;
        }
        long yy = rows.first + long(a) * rows.step;
        long xx = cols.first + long(b) * cols.step;
        // -1: the row cut comes first, 1: the column cut, 0: both.
        int order;
        if (b >= cols.count) {
            order = -1;
        } else if (a >= rows.count) {
            order = 1;
        } else {
            long row_t = abs(yy - y0) * den_c;
            long col_t = abs(xx - x0) * den_r;
            order = row_t < col_t ? -1 : (row_t > col_t ? 1 : 0);
        }
        long xb;
        long yb;
        if (order < 0) {
            xb = anchored_cut(row_cuts, yy);
            yb = yy;
            a += 1u;
        } else if (order > 0) {
            xb = xx;
            yb = anchored_cut(col_cuts, xx);
            b += 1u;
        } else {
            // The same lattice point, exact in both coordinates.
            xb = xx;
            yb = yy;
            a += 1u;
            b += 1u;
        }
        if (emit && at + n < cap) {
            keys[at + n] = pack_piece(k, xa, ya, xb, yb);
        }
        n += 1u;
        xa = xb;
        ya = yb;
    }
    if (last) {
        if (emit && at + n < cap) {
            keys[at + n] = pack_piece(k, xa, ya, x1, y1);
        }
        n += 1u;
    }
    return n;
}

// ------------------------------------------------------- narrow walk

// The 32-bit twins of the helpers above, for segments `walk_fits_32()`
// admits; each computes the same value as its 64-bit form there.

// R7's largest prepared vertex coordinate in magnitude.
constant uint NARROW_COORD = 1u << 20;

// Whether every quantity `walk_32()` computes for `s` fits a signed 32-bit
// integer: each coordinate at most 2^20 in magnitude and
// |x1 − x0|·|y1 − y0| < 2^31 (`walk_fits_32()` in the model states the
// proof). The range test is on uint(v) + 2^20, which wraps for every v
// outside [−2^20, 2^20] to a value above 2^21; the differences are then at
// most 2^21 and their product is taken in 64 bits.
static inline bool walk_fits_32(Segment s) {
    bool in_range = uint(s.x0) + NARROW_COORD <= 2u * NARROW_COORD &&
                    uint(s.y0) + NARROW_COORD <= 2u * NARROW_COORD &&
                    uint(s.x1) + NARROW_COORD <= 2u * NARROW_COORD &&
                    uint(s.y1) + NARROW_COORD <= 2u * NARROW_COORD;
    if (!in_range) {
        return false;
    }
    ulong adx = ulong(abs(s.x1 - s.x0));
    ulong ady = ulong(abs(s.y1 - s.y0));
    return adx * ady < (1ul << 31);
}

constant int SUB32 = 32;

static inline int floor_div_32(int a, int b) {
    int q = a / b;
    return (a % b != 0 && a < 0) ? q - 1 : q;
}

struct AnchoredCuts32 {
    int base;
    int n0;
    int mul;
    int from;
    int den;
};

static inline int anchored_cut_32(thread const AnchoredCuts32& c, int line) {
    return c.base + anchored_rhu(c.n0 + c.mul * (line - c.from), c.den);
}

struct Lines32 {
    int first;
    int step;
    uint count;
};

static inline Lines32 grid_lines_32(int from, int to) {
    Lines32 l;
    if (to > from) {
        l.first = SUB32 * (floor_div_32(from, SUB32) + 1);
        l.step = SUB32;
        l.count = to > l.first ? uint((to - l.first + SUB32 - 1) / SUB32) : 0u;
    } else {
        l.first = SUB32 * floor_div_32(from - 1, SUB32);
        l.step = -SUB32;
        l.count = l.first > to ? uint((l.first - to + SUB32 - 1) / SUB32) : 0u;
    }
    return l;
}

// `pack_piece()` with the fields computed in 32 bits. Every field is
// masked to fewer than 32 bits, so a field's low 32 bits, which uint()
// keeps, are all the key takes; the batch's relative row and column are
// the same differences modulo 2^32.
static inline ulong pack_piece_32(thread const KeyPack& k, int xa, int ya, int xb, int yb) {
    int px = floor_div_32(xa + xb, 2 * SUB32);
    int py = floor_div_32(ya + yb, 2 * SUB32);
    int cover = yb - ya;
    int area = cover * ((xa - SUB32 * px) + (xb - SUB32 * px));
    ulong value = ((ulong(uint(cover + int(PIECE_COVER_BIAS))) & PIECE_KEY_COVER_MASK)
                   << PIECE_KEY_COVER_SHIFT) |
                  ((ulong(uint(area + int(PIECE_AREA_BIAS))) & PIECE_KEY_AREA_MASK)
                   << PIECE_KEY_AREA_SHIFT);
    if (!k.batch) {
        return ((ulong(uint(py + int(PIECE_XY_BIAS))) & PIECE_KEY_PY_MASK) << PIECE_KEY_PY_SHIFT) |
               ((ulong(uint(px + int(PIECE_XY_BIAS))) & PIECE_KEY_PX_MASK) << PIECE_KEY_PX_SHIFT) |
               value;
    }
    return k.fill | batch_put(uint(py) - uint(k.row0), k.row_shift, k.row_bits) |
           batch_put(uint(px) - uint(k.column0), k.column_shift, k.column_bits) | value;
}

// `walk()` in 32 bits, for a segment `walk_fits_32()` admits: the same
// pieces in the same order, the same count, and the same writes under the
// same `at + n < cap` test. The differences: the cell run's start is
// q = v0 + ⌊s·dv·(U − u0) / d⌋ with remainder r, which equal R24's
// ⌊N / d⌋ and its remainder since s·N = v0·d + s·dv·(U − u0), and whose
// numerator is below |dv|·d = |dx|·|dy| < 2^31 because U lies strictly
// between u0 and u1; the order test's products |Y − y0|·|dx| and
// |X − x0|·|dy| are taken only for lines strictly between the end points,
// so each is below |dx|·|dy|; the anchored cuts are `walk()`'s; and every
// coordinate, sum of two coordinates, cover and area is below 2^22. The
// loop bound is `walk()`'s constant 2·ITEM_CELLS, and no index depends on
// anything but `at`, the counter n and `cap`.
static inline uint walk_32(Segment s, BatchItem item, bool emit, device ulong* keys, uint at,
                           thread const KeyPack& k, uint cap) {
    int x0 = s.x0;
    int y0 = s.y0;
    int x1 = s.x1;
    int y1 = s.y1;
    int dx = x1 - x0;
    int dy = y1 - y0;
    if (dy == 0) {
        return 0u;
    }
    Lines32 rows = grid_lines_32(y0, y1);
    Lines32 cols = grid_lines_32(x0, x1);
    int den_r = abs(dy);
    int den_c = abs(dx);
    bool major_y = den_r >= den_c;
    Lines32 major = major_y ? rows : cols;
    uint end = item.first + ITEM_CELLS;
    bool last = end > major.count;
    int u0 = major_y ? y0 : x0;
    int v0 = major_y ? x0 : y0;
    int du = major_y ? dy : dx;
    int dv = major_y ? dx : dy;
    int d = abs(du);
    int s_u = du > 0 ? 1 : -1;
    int s_v = dv < 0 ? -1 : 1;
    // The start (`item_start()`): the point, the cuts consumed, the anchor.
    int xa;
    int ya;
    uint a;
    uint b;
    int anchor_u;
    int q;
    int r;
    if (item.first == 0u) {
        xa = x0;
        ya = y0;
        a = 0u;
        b = 0u;
        anchor_u = u0;
        q = v0;
        r = 0;
    } else {
        int u = major.first + int(item.first - 1u) * major.step;
        int t = s_u * dv * (u - u0);
        int qq = floor_div_32(t, d);
        r = t - qq * d;
        q = v0 + qq;
        int v = q + (2 * r >= d ? 1 : 0);
        int minor = 0;
        if (dv > 0) {
            minor = floor_div_32(q, SUB32) - floor_div_32(v0, SUB32);
        } else if (dv < 0) {
            int ceil_n = q + (r != 0 ? 1 : 0);
            minor = floor_div_32(v0 + SUB32 - 1, SUB32) - floor_div_32(ceil_n + SUB32 - 1, SUB32);
        }
        xa = major_y ? v : u;
        ya = major_y ? u : v;
        a = major_y ? item.first : uint(minor);
        b = major_y ? uint(minor) : item.first;
        anchor_u = u;
    }
    AnchoredCuts32 major_cuts = {q, r, s_u * dv, anchor_u, d};
    AnchoredCuts32 minor_cuts = {anchor_u, -s_v * s_u * r, s_v * du, q, abs(dv)};
    AnchoredCuts32 row_cuts = major_y ? major_cuts : minor_cuts;
    AnchoredCuts32 col_cuts = major_y ? minor_cuts : major_cuts;
    uint n = 0u;
    for (uint step = 0u; step < 2u * ITEM_CELLS; ++step) {
        if (!last && (major_y ? a : b) >= end) {
            break;
        }
        if (a >= rows.count && b >= cols.count) {
            break;
        }
        int yy = rows.first + int(a) * rows.step;
        int xx = cols.first + int(b) * cols.step;
        // -1: the row cut comes first, 1: the column cut, 0: both.
        int order;
        if (b >= cols.count) {
            order = -1;
        } else if (a >= rows.count) {
            order = 1;
        } else {
            int row_t = abs(yy - y0) * den_c;
            int col_t = abs(xx - x0) * den_r;
            order = row_t < col_t ? -1 : (row_t > col_t ? 1 : 0);
        }
        int xb;
        int yb;
        if (order < 0) {
            xb = anchored_cut_32(row_cuts, yy);
            yb = yy;
            a += 1u;
        } else if (order > 0) {
            xb = xx;
            yb = anchored_cut_32(col_cuts, xx);
            b += 1u;
        } else {
            // The same lattice point, exact in both coordinates.
            xb = xx;
            yb = yy;
            a += 1u;
            b += 1u;
        }
        if (emit && at + n < cap) {
            keys[at + n] = pack_piece_32(k, xa, ya, xb, yb);
        }
        n += 1u;
        xa = xb;
        ya = yb;
    }
    if (last) {
        if (emit && at + n < cap) {
            keys[at + n] = pack_piece_32(k, xa, ya, x1, y1);
        }
        n += 1u;
    }
    return n;
}

// The walk of cell run `item` of `s`: `walk_32()` when `walk_fits_32()`
// admits `s`, else `walk()`. Count and emit take the same one.
static inline uint walk_any(Segment s, BatchItem item, bool emit, device ulong* keys, uint at,
                            thread const KeyPack& k, uint cap) {
    if (walk_fits_32(s)) {
        return walk_32(s, item, emit, keys, at, k, cap);
    }
    return walk(s, item, emit, keys, at, k, cap);
}

// The packing of design/006's per-fill pieces.
constant KeyPack PLAIN = {false, 0ul, 0, 0, 0u, 0u, 0u, 0u};

// `walk()`'s cap for the per-fill kernels, whose keys their own bound
// sizes: no key write skipped below 2^32 - 1.
constant uint NO_CAP = 0xffffffffu;

// Count: one thread per cell run writes its number of pieces.
kernel void raster_count(device const Segment* segments [[buffer(0)]],
                         device const BatchItem* items [[buffer(1)]],
                         device const uint* rc [[buffer(2)]],
                         device uint* counts [[buffer(3)]],
                         uint gid [[thread_position_in_grid]]) {
    if (gid >= rc[RC_ITEMS]) {
        return;
    }
    KeyPack k = PLAIN;
    BatchItem item = items[gid];
    counts[gid] = walk_any(segments[item.segment], item, false, nullptr, 0u, k, NO_CAP);
}

// Emit: one thread per cell run writes its pieces from its position.
kernel void raster_emit(device const Segment* segments [[buffer(0)]],
                        device const BatchItem* items [[buffer(1)]],
                        device const uint* rc [[buffer(2)]],
                        device const uint* positions [[buffer(3)]],
                        device ulong* keys [[buffer(4)]],
                        uint gid [[thread_position_in_grid]]) {
    if (gid >= rc[RC_ITEMS]) {
        return;
    }
    KeyPack k = PLAIN;
    BatchItem item = items[gid];
    walk_any(segments[item.segment], item, true, keys, positions[gid], k, NO_CAP);
}

// ---------------------------------------------------------------- scan

// The scan's three kernels read the length from word `len_word` of the
// counts buffer, clamped to the CPU's bound `cap`, for which `sums` and
// the dispatch are sized, and call `scan.metal`'s functions; a block past
// the length writes nothing.

// Reduce: one threadgroup per scan block writes the sum of its values to
// `sums` (`scan_reduce()`).
kernel void raster_scan_reduce(device const uint* values [[buffer(0)]],
                               constant ScanParams& sp [[buffer(1)]],
                               device const uint* rc [[buffer(2)]],
                               device uint* sums [[buffer(3)]],
                               uint group [[threadgroup_position_in_grid]],
                               uint lid [[thread_position_in_threadgroup]]) {
    uint len = min(rc[sp.len_word], sp.cap);
    if (group * SCAN_BLOCK >= len) {
        return;
    }
    threadgroup uint tmp[SCAN_THREADS];
    uint total = scan_reduce(values, len, group, lid, tmp);
    if (lid == 0u) {
        sums[group] = total;
    }
}

// Scan of the reductions: one threadgroup turns the blocks' sums, in
// place, into each block's exclusive start (`scan_sums()`), and writes the
// total to word `total_word` of the counts buffer.
kernel void raster_scan_sums(device uint* sums [[buffer(0)]],
                             constant ScanParams& sp [[buffer(1)]],
                             device uint* rc [[buffer(2)]],
                             uint lid [[thread_position_in_threadgroup]]) {
    threadgroup uint tmp[SCAN_THREADS];
    uint len = min(rc[sp.len_word], sp.cap);
    uint blocks = (len + SCAN_BLOCK - 1u) / SCAN_BLOCK;
    uint total = scan_sums(sums, blocks, lid, tmp);
    if (lid == 0u) {
        rc[sp.total_word] = total;
    }
}

// Scan within blocks: one threadgroup per scan block writes each value's
// exclusive position, its block's start plus the values before it in the
// block (`scan_blocks()`).
kernel void raster_scan_blocks(device const uint* values [[buffer(0)]],
                               constant ScanParams& sp [[buffer(1)]],
                               device const uint* rc [[buffer(2)]],
                               device const uint* starts [[buffer(3)]],
                               device uint* positions [[buffer(4)]],
                               uint group [[threadgroup_position_in_grid]],
                               uint lid [[thread_position_in_threadgroup]]) {
    uint len = min(rc[sp.len_word], sp.cap);
    if (group * SCAN_BLOCK >= len) {
        return;
    }
    threadgroup uint tmp[SCAN_THREADS];
    scan_blocks(values, len, starts, positions, group, lid, tmp);
}

// -------------------------------------------------------------- reduce

// Heads: one thread per sorted key writes 1 if it starts a run of equal
// pixel, else 0.
kernel void raster_heads(device const ulong* keys [[buffer(0)]],
                         device const uint* rc [[buffer(1)]],
                         device uint* flags [[buffer(2)]],
                         uint gid [[thread_position_in_grid]]) {
    if (gid >= rc[RC_KEYS]) {
        return;
    }
    bool head = gid == 0u || (keys[gid] >> PIECE_SORT_LO) != (keys[gid - 1u] >> PIECE_SORT_LO);
    flags[gid] = head ? 1u : 0u;
}

// Run starts: each run's first key writes its index at the run's number.
kernel void raster_run_starts(device const uint* flags [[buffer(0)]],
                              device const uint* positions [[buffer(1)]],
                              device const uint* rc [[buffer(2)]],
                              device uint* run_start [[buffer(3)]],
                              uint gid [[thread_position_in_grid]]) {
    if (gid >= rc[RC_KEYS] || flags[gid] == 0u) {
        return;
    }
    run_start[positions[gid]] = gid;
}

// Run sums: one thread per run sums its keys' cover and area (from the
// piece key's fields, or from the partial sums a merge key indexes) and
// writes 1 to `keep` unless the sum is (0, 0). The key and run counts and
// each run's end are clamped to `keys_cap`, and a merge key's index below
// `values_cap`; a run whose start is past its end sums no key, by the
// loop's condition.
kernel void raster_run_sums(device const ulong* keys [[buffer(0)]],
                            device const uint* run_start [[buffer(1)]],
                            device const uint* rc [[buffer(2)]],
                            constant RasterParams& p [[buffer(3)]],
                            device const int2* values [[buffer(4)]],
                            device int2* run_sums [[buffer(5)]],
                            device uint* keep [[buffer(6)]],
                            uint gid [[thread_position_in_grid]]) {
    uint key_count = min(rc[RC_KEYS], p.keys_cap);
    uint runs = min(rc[RC_RUNS], p.keys_cap);
    if (gid >= runs) {
        return;
    }
    uint end = min(gid + 1u < runs ? run_start[gid + 1u] : key_count, key_count);
    uint start = min(run_start[gid], end);
    int cover = 0;
    int area = 0;
    for (uint e = start; e < end; ++e) {
        ulong key = keys[e];
        if (p.from_values != 0u) {
            int2 v = values[min(uint(key & INDEX_MASK), p.values_cap - 1u)];
            cover += v.x;
            area += v.y;
        } else {
            cover += piece_field(key, PIECE_KEY_COVER_SHIFT, PIECE_KEY_COVER_MASK,
                                 PIECE_COVER_BIAS);
            area += piece_field(key, PIECE_KEY_AREA_SHIFT, PIECE_KEY_AREA_MASK, PIECE_AREA_BIAS);
        }
    }
    run_sums[gid] = int2(cover, area);
    keep[gid] = (cover != 0 || area != 0) ? 1u : 0u;
}

// Compact: one thread per kept run writes it at its number among the kept
// runs: as an entry (prefix 0 until `raster_rows()`) with its row, folding its
// column into the counts buffer's least and greatest; or, with
// to_partials, as a merge key and partial sum at slot base + number.
kernel void raster_compact(device const ulong* keys [[buffer(0)]],
                           device const uint* run_start [[buffer(1)]],
                           device const int2* run_sums [[buffer(2)]],
                           device const uint* keep [[buffer(3)]],
                           device const uint* numbers [[buffer(4)]],
                           device atomic_int* rc [[buffer(5)]],
                           constant RasterParams& p [[buffer(6)]],
                           device Entry* entries [[buffer(7)]],
                           device int* entry_rows [[buffer(8)]],
                           device ulong* out_keys [[buffer(9)]],
                           device int2* out_values [[buffer(10)]],
                           uint gid [[thread_position_in_grid]]) {
    uint runs = uint(atomic_load_explicit(&rc[RC_RUNS], memory_order_relaxed));
    if (gid >= runs || keep[gid] == 0u) {
        return;
    }
    ulong key = keys[run_start[gid]];
    int2 s = run_sums[gid];
    uint at = numbers[gid];
    if (p.to_partials != 0u) {
        uint slot = uint(atomic_load_explicit(&rc[RC_BASE], memory_order_relaxed)) + at;
        out_keys[slot] = (key & ~INDEX_MASK) | ulong(slot);
        out_values[slot] = s;
        return;
    }
    int px = piece_field(key, PIECE_KEY_PX_SHIFT, PIECE_KEY_PX_MASK, PIECE_XY_BIAS);
    int py = piece_field(key, PIECE_KEY_PY_SHIFT, PIECE_KEY_PY_MASK, PIECE_XY_BIAS);
    Entry e;
    e.i = px;
    e.cover = s.x;
    e.area = s.y;
    e.prefix = 0;
    entries[at] = e;
    entry_rows[at] = py;
    atomic_fetch_min_explicit(&rc[RC_MIN_I], px, memory_order_relaxed);
    atomic_fetch_max_explicit(&rc[RC_MAX_I], px, memory_order_relaxed);
}

// Rows: one thread per entry that starts its row writes the row starts of
// its row and of the empty rows just above it, then walks its row writing
// each entry's running cover sum, and marks the raster open if the row's
// covers do not sum to zero. The entry count is clamped to `keys_cap`, and
// the row starts written to those below `rows_cap`.
kernel void raster_rows(device const int* entry_rows [[buffer(0)]],
                        device atomic_uint* rc [[buffer(1)]],
                        constant RasterParams& p [[buffer(2)]],
                        device Entry* entries [[buffer(3)]],
                        device uint* row_starts [[buffer(4)]],
                        uint gid [[thread_position_in_grid]]) {
    uint n = min(atomic_load_explicit(&rc[RC_ENTRIES], memory_order_relaxed), p.keys_cap);
    if (gid >= n) {
        return;
    }
    int row = entry_rows[gid];
    if (gid > 0u && entry_rows[gid - 1u] == row) {
        return;
    }
    int j0 = entry_rows[0];
    int above = gid == 0u ? row - 1 : entry_rows[gid - 1u];
    uint first = uint(above + 1 - j0);
    uint count = min(uint(row - above), p.rows_cap - min(first, p.rows_cap));
    for (uint q = 0u; q < count; ++q) {
        if (first + q < p.rows_cap) {
            row_starts[first + q] = gid;
        }
    }
    int prefix = 0;
    uint left = n - gid;
    for (uint q = 0u; q < left; ++q) {
        uint e = gid + q;
        if (entry_rows[e] != row) {
            break;
        }
        prefix += entries[e].cover;
        entries[e].prefix = prefix;
    }
    if (prefix != 0) {
        atomic_fetch_or_explicit(&rc[RC_OPEN], 1u, memory_order_relaxed);
    }
}

// Header: one thread writes the header (`entry_base` and `row_base` 0) and
// the row table's last start; a raster with no entry has j0 0, rows 0, i0
// 0, i1 -1 and the one row start 0.
kernel void raster_header(device const int* entry_rows [[buffer(0)]],
                          device const uint* rc [[buffer(1)]],
                          constant RasterParams& p [[buffer(2)]],
                          device RasterHeader* header [[buffer(3)]],
                          device uint* row_starts [[buffer(4)]],
                          uint gid [[thread_position_in_grid]]) {
    if (gid != 0u) {
        return;
    }
    uint n = rc[RC_ENTRIES];
    RasterHeader h;
    h.entry_base = 0u;
    h.row_base = 0u;
    h.rule = p.rule;
    if (n == 0u) {
        h.j0 = 0;
        h.rows = 0u;
        h.i0 = 0;
        h.i1 = -1;
        h.open = 0u;
        row_starts[0] = 0u;
    } else {
        h.j0 = entry_rows[0];
        h.rows = uint(entry_rows[n - 1u] - h.j0 + 1);
        h.i0 = as_type<int>(rc[RC_MIN_I]);
        h.i1 = as_type<int>(rc[RC_MAX_I]);
        h.open = rc[RC_OPEN] != 0u ? 1u : 0u;
        if (h.rows < p.rows_cap) {
            row_starts[h.rows] = n;
        }
    }
    header[0] = h;
}

// ------------------------------------------------------------- batches

// The least index in [lo, hi) whose value is at least v, or hi, over
// values that do not decrease: a binary search of at most 32 steps.
static inline uint lower_bound(device const uint* values, uint lo, uint hi, uint v) {
    for (uint step = 0u; step < 32u && lo < hi; ++step) {
        uint mid = lo + (hi - lo) / 2u;
        if (values[mid] < v) {
            lo = mid + 1u;
        } else {
            hi = mid;
        }
    }
    return lo;
}

// Init: one thread per fill resets its scratch words.
kernel void batch_init(constant BatchParams& p [[buffer(0)]],
                       device atomic_int* scratch [[buffer(1)]],
                       uint gid [[thread_position_in_grid]]) {
    if (gid >= p.fills) {
        return;
    }
    atomic_store_explicit(&scratch[FILL_WORDS * gid], 2147483647, memory_order_relaxed);
    atomic_store_explicit(&scratch[FILL_WORDS * gid + 1u], -2147483647 - 1, memory_order_relaxed);
    atomic_store_explicit(&scratch[FILL_WORDS * gid + 2u], 0, memory_order_relaxed);
}

// Emit: one thread per cell run writes its pieces from its position, as
// batch piece keys of its segment's fill, each key at or past the chain's
// piece bound `pieces_cap` (the keys reserved) skipped. Thread 0 clamps
// the key count RC_KEYS to `pieces_cap`, which no thread of this dispatch
// reads, and sets bit 0 of RC_OVERFLOW when it clamps (design/017, "When a
// bound is wrong"); on a count within the bound it writes nothing.
kernel void batch_emit(device const Segment* segments [[buffer(0)]],
                       device const BatchItem* items [[buffer(1)]],
                       device uint* rc [[buffer(2)]],
                       device const uint* positions [[buffer(3)]],
                       device const uint* fill_of [[buffer(4)]],
                       device const BatchFill* fills [[buffer(5)]],
                       constant BatchParams& p [[buffer(6)]],
                       device ulong* keys [[buffer(7)]],
                       uint gid [[thread_position_in_grid]]) {
    if (gid == 0u && rc[RC_KEYS] > p.pieces_cap) {
        rc[RC_KEYS] = p.pieces_cap;
        rc[RC_OVERFLOW] |= 1u;
    }
    if (gid >= rc[RC_ITEMS]) {
        return;
    }
    BatchItem item = items[gid];
    uint f = fill_of[item.segment];
    BatchFill b = fills[f];
    KeyPack k;
    k.batch = true;
    k.fill = batch_put(f, p.fill_shift, p.fill_bits);
    k.row0 = long(b.row0);
    k.column0 = long(b.column0);
    k.row_shift = p.row_shift;
    k.row_bits = p.row_bits;
    k.column_shift = p.column_shift;
    k.column_bits = p.column_bits;
    walk_any(segments[item.segment], item, true, keys, positions[gid], k, p.pieces_cap);
}

// Heads: one thread per sorted key writes 1 if it starts a run of equal
// (fill, row, column), else 0; the key count clamped to `pieces_cap`.
kernel void batch_heads(device const ulong* keys [[buffer(0)]],
                        device const uint* rc [[buffer(1)]],
                        constant BatchParams& p [[buffer(2)]],
                        device uint* flags [[buffer(3)]],
                        uint gid [[thread_position_in_grid]]) {
    if (gid >= min(rc[RC_KEYS], p.pieces_cap)) {
        return;
    }
    bool head = gid == 0u || (p.lo < 64u && (keys[gid] >> p.lo) != (keys[gid - 1u] >> p.lo));
    flags[gid] = head ? 1u : 0u;
}

// Compact: one thread per kept run writes it as an entry (prefix 0 until
// `batch_prefix()`) at the pool's end plus its number among the kept runs,
// with its fill and row (relative to the fill's bound). The runs come in
// the sort's order of (fill, row, column) and the scan numbers the kept
// ones in that order, so a row's entries are consecutive and in ascending
// column order.
kernel void batch_compact(device const ulong* keys [[buffer(0)]],
                          device const uint* run_start [[buffer(1)]],
                          device const int2* run_sums [[buffer(2)]],
                          device const uint* keep [[buffer(3)]],
                          device const uint* numbers [[buffer(4)]],
                          device const uint* rc [[buffer(5)]],
                          constant BatchParams& p [[buffer(6)]],
                          device const BatchFill* fills [[buffer(7)]],
                          device const PoolState* state [[buffer(8)]],
                          device Entry* entries [[buffer(9)]],
                          device uint* entry_fill [[buffer(10)]],
                          device uint* entry_row [[buffer(11)]],
                          uint gid [[thread_position_in_grid]]) {
    if (gid >= rc[RC_RUNS] || keep[gid] == 0u) {
        return;
    }
    ulong key = keys[run_start[gid]];
    int2 s = run_sums[gid];
    uint at = numbers[gid];
    uint f = batch_get(key, p.fill_shift, p.fill_bits);
    uint row = batch_get(key, p.row_shift, p.row_bits);
    uint column = batch_get(key, p.column_shift, p.column_bits);
    Entry e;
    e.i = fills[f].column0 + int(column);
    e.cover = s.x;
    e.area = s.y;
    e.prefix = 0;
    entries[state->entry_end + at] = e;
    entry_fill[at] = f;
    entry_row[at] = row;
}

// Prefix: one thread per entry that starts its fill's row walks the row,
// writing each entry's running cover sum, folds the row's first entry's
// column into its fill's least (scratch word 0) and its last entry's into
// its fill's greatest (word 1), the row's least and greatest columns since
// `batch_compact()` numbers a row's entries in ascending column order, and
// marks the fill open if the row's covers do not sum to zero. Several
// rows of one fill fold into the same words, so the folds are atomic. The
// entry count is clamped to `pieces_cap`, the length of `entry_fill` and
// `entry_row`. `entries` is indexed from the pool's `entry_end` and
// `scratch` from the entry's fill, neither clamped.
kernel void batch_prefix(device const uint* entry_fill [[buffer(0)]],
                         device const uint* entry_row [[buffer(1)]],
                         device const uint* rc [[buffer(2)]],
                         device const PoolState* state [[buffer(3)]],
                         device Entry* entries [[buffer(4)]],
                         device atomic_int* scratch [[buffer(5)]],
                         constant BatchParams& p [[buffer(6)]],
                         uint gid [[thread_position_in_grid]]) {
    uint n = min(rc[RC_ENTRIES], p.pieces_cap);
    if (gid >= n) {
        return;
    }
    uint f = entry_fill[gid];
    uint row = entry_row[gid];
    if (gid > 0u && entry_fill[gid - 1u] == f && entry_row[gid - 1u] == row) {
        return;
    }
    uint base = state->entry_end;
    int prefix = 0;
    uint left = n - gid;
    uint last = gid;
    for (uint q = 0u; q < left; ++q) {
        uint e = gid + q;
        if (entry_fill[e] != f || entry_row[e] != row) {
            break;
        }
        prefix += entries[base + e].cover;
        entries[base + e].prefix = prefix;
        last = e;
    }
    // `gid` and `last` are entries the walk visited, below `n`.
    atomic_fetch_min_explicit(&scratch[FILL_WORDS * f], entries[base + gid].i,
                              memory_order_relaxed);
    atomic_fetch_max_explicit(&scratch[FILL_WORDS * f + 1u], entries[base + last].i,
                              memory_order_relaxed);
    if (prefix != 0) {
        atomic_fetch_or_explicit(&scratch[FILL_WORDS * f + 2u], 1, memory_order_relaxed);
    }
}

// Header: one thread per fill writes its raster's header at its slot, and
// its entries' range [first, end) to its scratch words 3 and 4 for
// `batch_row_words()`, which the chain dispatches after this kernel. A
// fill with no entry has j0 0, rows 0, i0 0 and i1 -1, its entry_base
// where its entries would start.
kernel void batch_header(device const BatchFill* fills [[buffer(0)]],
                         constant BatchParams& p [[buffer(1)]],
                         device const uint* rc [[buffer(2)]],
                         device const PoolState* state [[buffer(3)]],
                         device const uint* entry_fill [[buffer(4)]],
                         device const uint* entry_row [[buffer(5)]],
                         device atomic_int* scratch [[buffer(6)]],
                         device RasterHeader* headers [[buffer(7)]],
                         uint gid [[thread_position_in_grid]]) {
    if (gid >= p.fills) {
        return;
    }
    uint n = rc[RC_ENTRIES];
    uint first = lower_bound(entry_fill, 0u, n, gid);
    uint end = lower_bound(entry_fill, first, n, gid + 1u);
    atomic_store_explicit(&scratch[FILL_WORDS * gid + 3u], int(first), memory_order_relaxed);
    atomic_store_explicit(&scratch[FILL_WORDS * gid + 4u], int(end), memory_order_relaxed);
    BatchFill b = fills[gid];
    RasterHeader h;
    h.entry_base = state->entry_end + first;
    h.row_base = state->row_end + b.row_base;
    h.rule = b.rule;
    if (first == end) {
        h.j0 = 0;
        h.rows = 0u;
        h.i0 = 0;
        h.i1 = -1;
        h.open = 0u;
    } else {
        h.j0 = b.row0 + int(entry_row[first]);
        h.rows = entry_row[end - 1u] - entry_row[first] + 1u;
        h.i0 = atomic_load_explicit(&scratch[FILL_WORDS * gid], memory_order_relaxed);
        h.i1 = atomic_load_explicit(&scratch[FILL_WORDS * gid + 1u], memory_order_relaxed);
        h.open =
            atomic_load_explicit(&scratch[FILL_WORDS * gid + 2u], memory_order_relaxed) != 0 ? 1u
                                                                                             : 0u;
    }
    headers[b.header] = h;
}

// Row words: one thread per row word of the batch. Word r of a fill's
// rows + 1 holds the number of its entries in rows above its raster's
// row r: the row table, then, past the raster's last row, its entry
// count. A fill's entries are the range [first, end) that `batch_header()`
// stored in its scratch words 3 and 4: the chain dispatches it before this
// kernel.
kernel void batch_row_words(device const BatchFill* fills [[buffer(0)]],
                            constant BatchParams& p [[buffer(1)]],
                            device const uint* rc [[buffer(2)]],
                            device const PoolState* state [[buffer(3)]],
                            device const uint* scratch [[buffer(4)]],
                            device const uint* entry_row [[buffer(5)]],
                            device uint* row_words [[buffer(6)]],
                            uint gid [[thread_position_in_grid]]) {
    if (gid >= p.row_words || p.fills == 0u) {
        return;
    }
    // The fill: the last whose row_base is at most gid.
    uint lo = 0u;
    uint hi = p.fills;
    for (uint step = 0u; step < 32u && hi - lo > 1u; ++step) {
        uint mid = lo + (hi - lo) / 2u;
        if (fills[mid].row_base <= gid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    uint r = gid - fills[lo].row_base;
    uint first = scratch[FILL_WORDS * lo + 3u];
    uint end = scratch[FILL_WORDS * lo + 4u];
    uint value = 0u;
    if (first < end) {
        value = lower_bound(entry_row, first, end, entry_row[first] + r) - first;
    }
    row_words[state->row_end + gid] = value;
}

// Advance: one thread moves the pool's state past the batch's entries
// (the counts buffer's RC_ENTRIES) and row words.
kernel void batch_advance(device const uint* rc [[buffer(0)]],
                          constant BatchParams& p [[buffer(1)]],
                          device PoolState* state [[buffer(2)]],
                          uint gid [[thread_position_in_grid]]) {
    if (gid != 0u) {
        return;
    }
    state->entry_end += rc[RC_ENTRIES];
    state->row_end += p.row_words;
}

// ---------------------------------------------------------------- pool

// Copy: one thread per word copies the first `words` words of `src`.
kernel void pool_copy(device const uint* src [[buffer(0)]],
                      device uint* dst [[buffer(1)]],
                      constant uint& words [[buffer(2)]],
                      uint gid [[thread_position_in_grid]]) {
    if (gid < words) {
        dst[gid] = src[gid];
    }
}

// The last row of `table` whose destination (entries, or row words) is at
// most g: a binary search of at most 32 steps.
static inline uint compact_row(device const CompactRow* table, uint rasters, uint g, bool entries) {
    uint lo = 0u;
    uint hi = rasters;
    for (uint step = 0u; step < 32u && hi - lo > 1u; ++step) {
        uint mid = lo + (hi - lo) / 2u;
        uint at = entries ? table[mid].dst_entry : table[mid].dst_row;
        if (at <= g) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    return lo;
}

// Compact: one thread per entry, row word and raster held copies it from
// the old arrays to its place in the new ones, a raster's header with its
// new bases; thread 0 sets the state to the held sizes.
kernel void pool_compact(device const CompactRow* table [[buffer(0)]],
                         constant CompactParams& p [[buffer(1)]],
                         device const Entry* old_entries [[buffer(2)]],
                         device const uint* old_rows [[buffer(3)]],
                         device const RasterHeader* old_headers [[buffer(4)]],
                         device Entry* entries [[buffer(5)]],
                         device uint* rows [[buffer(6)]],
                         device RasterHeader* headers [[buffer(7)]],
                         device PoolState* state [[buffer(8)]],
                         uint gid [[thread_position_in_grid]]) {
    if (gid == 0u) {
        state->entry_end = p.entries;
        state->row_end = p.row_words;
    }
    if (gid < p.entries) {
        CompactRow t = table[compact_row(table, p.rasters, gid, true)];
        entries[gid] = old_entries[t.src_entry + (gid - t.dst_entry)];
        return;
    }
    uint g = gid - p.entries;
    if (g < p.row_words) {
        CompactRow t = table[compact_row(table, p.rasters, g, false)];
        rows[g] = old_rows[t.src_row + (g - t.dst_row)];
        return;
    }
    g -= p.row_words;
    if (g < p.rasters) {
        CompactRow t = table[g];
        RasterHeader h = old_headers[t.slot];
        h.entry_base = t.dst_entry;
        h.row_base = t.dst_row;
        headers[t.slot] = h;
    }
}

// Into the pool: one thread per entry and row word places a raster made
// by the per-fill kernels (its header, entries and row table, the counts
// buffer's RC_ENTRIES entries) at the pool's end: entries, then the row
// table followed by words holding its entry count, and the header with
// its bases at its slot.
kernel void raster_into_pool(device const RasterHeader* header [[buffer(0)]],
                             device const Entry* raster_entries [[buffer(1)]],
                             device const uint* raster_rows [[buffer(2)]],
                             device const uint* rc [[buffer(3)]],
                             constant IntoPool& p [[buffer(4)]],
                             device const PoolState* state [[buffer(5)]],
                             device Entry* entries [[buffer(6)]],
                             device uint* rows [[buffer(7)]],
                             device RasterHeader* headers [[buffer(8)]],
                             uint gid [[thread_position_in_grid]]) {
    uint n = rc[RC_ENTRIES];
    RasterHeader h = header[0];
    if (gid < n) {
        entries[state->entry_end + gid] = raster_entries[gid];
    }
    if (gid < p.row_words) {
        rows[state->row_end + gid] = gid <= h.rows ? raster_rows[gid] : n;
    }
    if (gid == 0u) {
        h.entry_base = state->entry_end;
        h.row_base = state->row_end;
        headers[p.slot] = h;
    }
}

// Link: one thread writes word `a` of `src`, plus word `b` unless it is
// NO_WORD, to word `dst` of `dst`.
kernel void raster_link(device const uint* src [[buffer(0)]],
                        constant LinkParams& p [[buffer(1)]],
                        device uint* dst [[buffer(2)]],
                        uint gid [[thread_position_in_grid]]) {
    if (gid != 0u) {
        return;
    }
    dst[p.dst] = src[p.a] + (p.b == NO_WORD ? 0u : src[p.b]);
}
